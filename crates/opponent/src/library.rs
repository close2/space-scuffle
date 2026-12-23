//! The opponent scripts on disk, and which player slots they control.
//!
//! # Responsibility
//! Reads the scripts among `assets/opponents/*.ron`, which are all but the levels file: one script by path for a scenario's [`OpponentSlot`]s
//! ([`load_opponents`]), or all of them for a screen that offers a choice ([`ScriptLibrary`]).
//!
//! # How it fits
//! A scenario file lists its [`OpponentSlot`]s in the optional field `opponents`. The client loads
//! them with the scenario, so a script that is missing or wrong fails before a match starts.
//!
//! # Invariants
//! - Paths in data are relative to the assets root.
//! - The library is sorted by path, so every host lists the same order.

use crate::brain::Opponent;
use crate::error::OpponentError;
use crate::level::{LevelSet, LEVELS_FILE};
use crate::script::{OpponentScript, Strategy};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::scenario::PlayerSetup;
use sim_map::MapDocument;
use sim_types::{PlayerId, SimScalar, SimVec2};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The scripts directory, relative to the assets root.
pub const SCRIPTS_DIRECTORY: &str = "opponents";

/// A player slot the computer controls, and the script it plays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpponentSlot {
    /// Zero-based slot of one of the scenario's players.
    pub player_slot: u8,
    /// Script path relative to the assets root, for example `opponents/name.ron`.
    pub script: PathBuf,
    /// Slug of the strength level it plays at; the levels file's default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
}

/// One script of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptEntry {
    /// Path relative to the assets root, as an [`OpponentSlot`] names it.
    pub path: PathBuf,
    /// The authored script.
    pub script: OpponentScript,
}

/// Every script of an assets directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptLibrary {
    scripts: Vec<ScriptEntry>,
}

impl ScriptLibrary {
    /// Reads every script, `*.ron` but the levels file, of `opponents/` beneath `assets_root`.
    ///
    /// # Errors
    /// [`OpponentError::Io`] or [`OpponentError::Ron`] for the first file that fails.
    pub fn load(assets_root: &Path) -> Result<Self, OpponentError> {
        let directory = assets_root.join(SCRIPTS_DIRECTORY);
        let io = |source| OpponentError::Io {
            path: directory.clone(),
            source,
        };
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&directory).map_err(io)? {
            let name = PathBuf::from(entry.map_err(io)?.file_name());
            let is_ron = name.extension().is_some_and(|extension| extension == "ron");
            if is_ron && Path::new(SCRIPTS_DIRECTORY).join(&name) != Path::new(LEVELS_FILE) {
                names.push(name);
            }
        }
        names.sort();
        let scripts = names
            .into_iter()
            .map(|name| {
                let path = Path::new(SCRIPTS_DIRECTORY).join(name);
                read_ron(assets_root, &path).map(|script| ScriptEntry { path, script })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { scripts })
    }

    /// Every script, sorted by path.
    #[must_use]
    pub fn scripts(&self) -> &[ScriptEntry] {
        &self.scripts
    }

    /// The scripts that play the start loadout `loadout`, sorted by path.
    pub fn for_loadout<'a>(&'a self, loadout: &'a str) -> impl Iterator<Item = &'a ScriptEntry> {
        self.scripts
            .iter()
            .filter(move |entry| entry.script.loadout == loadout)
    }
}

/// A computer-controlled slot, ready to start any number of matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedOpponent {
    /// The player it plays.
    pub player: PlayerId,
    /// The script's name, for a player to read.
    pub display_name: String,
    /// The name of its strength level, for a player to read.
    pub level_name: String,
    /// Its resolved script, slowed down to its level.
    pub strategy: Strategy,
}

impl LoadedOpponent {
    /// The opponent at the start of a match on `map` seeded with `seed`.
    ///
    /// Start locations are public knowledge, as on any map's preview.
    #[must_use]
    pub fn start(&self, map: &MapDocument, seed: u64) -> Opponent {
        let mut home = None;
        let mut others = Vec::new();
        for start in &map.start_locations {
            let half = |cells: u8| SimScalar::from_num(cells) / SimScalar::from_i32(2);
            let centre = SimVec2::new(
                SimScalar::from_num(start.cell.0) + half(start.footprint.0),
                SimScalar::from_num(start.cell.1) + half(start.footprint.1),
            );
            if PlayerId(start.player_slot) == self.player {
                home = Some(centre);
            } else {
                others.push(centre);
            }
        }
        Opponent::new(
            self.player,
            self.strategy.clone(),
            home.unwrap_or_default(),
            others,
            seed,
        )
    }
}

/// Reads and resolves the scripts of `slots` at their levels, in their order.
///
/// # Errors
/// [`OpponentError::Slot`] when a slot is no player of `players` or is listed twice,
/// [`OpponentError::Loadout`] when a script is written for another loadout than its player's,
/// [`OpponentError::UnknownLevel`] when the levels file lacks a slot's level, and
/// every read and validation error of the scripts themselves.
pub fn load_opponents(
    assets_root: &Path,
    slots: &[OpponentSlot],
    players: &[PlayerSetup],
    catalogs: &RuntimeCatalogs,
) -> Result<Vec<LoadedOpponent>, OpponentError> {
    if slots.is_empty() {
        return Ok(Vec::new());
    }
    let levels = LevelSet::load(assets_root)?;
    let mut taken = BTreeSet::new();
    slots
        .iter()
        .map(|slot| {
            let player = players
                .iter()
                .find(|player| player.player_slot == slot.player_slot)
                .filter(|_| taken.insert(slot.player_slot))
                .ok_or(OpponentError::Slot(slot.player_slot))?;
            let script: OpponentScript = read_ron(assets_root, &slot.script)?;
            if script.loadout != player.loadout_slug {
                return Err(OpponentError::Loadout {
                    path: slot.script.clone(),
                    slot: slot.player_slot,
                    script: script.loadout,
                    player: player.loadout_slug.clone(),
                });
            }
            let level = levels.get(slot.level.as_deref())?;
            Ok(LoadedOpponent {
                player: PlayerId(slot.player_slot),
                strategy: level.adjust(&script.loadout, script.resolve(catalogs)?),
                level_name: level.display_name.clone(),
                display_name: script.display_name,
            })
        })
        .collect()
}

/// Reads the RON file at `path`, relative to `assets_root`.
pub(crate) fn read_ron<T: DeserializeOwned>(
    assets_root: &Path,
    path: &Path,
) -> Result<T, OpponentError> {
    let source = assets_root.join(path);
    let text = std::fs::read_to_string(&source).map_err(|error| OpponentError::Io {
        path: source.clone(),
        source: error,
    })?;
    ron::from_str(&text).map_err(|error| OpponentError::Ron {
        path: source,
        source: Box::new(error),
    })
}
