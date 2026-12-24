//! Headless matches between scripted opponents, from the shipped files at their runtime paths.
//!
//! # Responsibility
//! Builds a match of any two start loadouts on the shipped skirmish map, steps it with the
//! opponents' commands in the bundle, and keeps checksums and refused commands for the tests.
//!
//! # How it fits
//! Shared by the crate's integration tests and its `spar` example through `#[path]`; each uses a
//! part of it, hence the allowance for dead code.
//!
//! # Invariants
//! - The world changes only through the tick's commands, exactly as in the client.
//! - Nothing is embedded: scenario, map, catalogs and scripts are read from `assets/`.

#![allow(dead_code)]

use opponent::{load_opponents, Opponent, OpponentSlot, ScriptLibrary};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::scenario::{
    build_world_with_catalogs, PlayerSetup, ScenarioManifest, StartLoadoutCatalog,
};
use sim_core::{SimWorld, SimulationDiagnostic};
use sim_map::{MapDocument, MapFile};
use sim_types::{
    MatchResult, PlayerCommand, PlayerId, RenderSnapshot, Tick, TickBundle, UnitOrder,
};
use std::error::Error;
use std::path::PathBuf;

pub type AnyError = Box<dyn Error + Send + Sync>;

/// The scenario whose map every match here is played on.
const SCENARIO: &str = "scenarios/skirmish.ron";

/// Ticks between two recorded checksums.
const CHECKSUM_PERIOD: u32 = 500;

pub fn assets_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Every start loadout with a script, sorted.
pub fn loadouts() -> Result<Vec<String>, AnyError> {
    let library = ScriptLibrary::load(&assets_root())?;
    Ok(library
        .scripts()
        .iter()
        .map(|entry| entry.script.loadout.clone())
        .collect())
}

/// The map of [`SCENARIO`]: one resource field for each player.
pub fn shipped_map() -> Result<MapDocument, AnyError> {
    let root = assets_root();
    let manifest = ScenarioManifest::from_ron_str(&std::fs::read_to_string(root.join(SCENARIO))?)?;
    Ok(MapFile::load(&root.join(&manifest.map))?.decode()?)
}

/// The shipped map `assets/maps/<stem>.scmap.ron`.
pub fn map_named(stem: &str) -> Result<MapDocument, AnyError> {
    let path = assets_root().join(format!("maps/{stem}.scmap.ron"));
    Ok(MapFile::load(&path)?.decode()?)
}

/// The shipped two-player map with fields beyond the starts', the same for both sides.
pub fn map_with_free_fields() -> Result<MapDocument, AnyError> {
    map_named("sunken_quarry")
}

/// `map` with slot 0 and slot 1 in each other's places.
pub fn with_starts_swapped(mut map: MapDocument) -> MapDocument {
    for start in &mut map.start_locations {
        start.player_slot = 1 - start.player_slot.min(1);
    }
    map
}

/// A player that is no opponent: appends its commands for the tick the world is about to run.
pub type Guest = Box<dyn FnMut(&SimWorld, &mut Vec<PlayerCommand>) + Send>;

/// One running match.
pub struct Arena {
    pub world: SimWorld,
    pub opponents: Vec<Opponent>,
    /// Those who play the other slots, if anyone does.
    pub guests: Vec<Guest>,
    pub checksums: Vec<u64>,
    /// Refused commands as `tick player reason`.
    pub refusals: Vec<String>,
    pub commands: u64,
    /// The start loadouts of slot 0 and slot 1.
    pub loadouts: [String; 2],
    bundle: TickBundle,
    snapshot: RenderSnapshot,
}

impl Arena {
    /// A match of `loadouts` (slot 0 and slot 1) on the shipped map, where the slots in `played`
    /// are played by their loadout's first script at full strength and the others stand idle.
    pub fn new(loadouts: [&str; 2], played: &[u8], seed: u64) -> Result<Self, AnyError> {
        Self::on(&shipped_map()?, loadouts, played, seed)
    }

    /// [`Self::new`] on `map`.
    pub fn on(
        map: &MapDocument,
        loadouts: [&str; 2],
        played: &[u8],
        seed: u64,
    ) -> Result<Self, AnyError> {
        Self::at_levels(map, loadouts, played, ["hard", "hard"], seed)
    }

    /// [`Self::on`] with slot 0 and slot 1 at `levels`.
    pub fn at_levels(
        map: &MapDocument,
        loadouts: [&str; 2],
        played: &[u8],
        levels: [&str; 2],
        seed: u64,
    ) -> Result<Self, AnyError> {
        let root = assets_root();
        let starts = StartLoadoutCatalog::load(root.join("catalog/start_loadouts.ron"))?;
        let catalogs = RuntimeCatalogs::load_from_directory(root.join("catalog"))?;
        let players: Vec<PlayerSetup> = (0_u8..)
            .zip(loadouts)
            .map(|(player_slot, loadout)| PlayerSetup {
                player_slot,
                loadout_slug: loadout.to_owned(),
            })
            .collect();
        let library = ScriptLibrary::load(&root)?;
        let slots = played
            .iter()
            .map(|&player_slot| {
                let loadout = loadouts[usize::from(player_slot)];
                let entry = library
                    .for_loadout(loadout)
                    .next()
                    .ok_or_else(|| format!("no script plays {loadout}"))?;
                Ok(OpponentSlot {
                    player_slot,
                    script: entry.path.clone(),
                    level: Some(levels[usize::from(player_slot)].to_owned()),
                })
            })
            .collect::<Result<Vec<_>, AnyError>>()?;
        let opponents = load_opponents(&root, &slots, &players, &catalogs)?
            .iter()
            .map(|loaded| loaded.start(map, seed))
            .collect();
        let world = build_world_with_catalogs(
            map,
            &starts,
            &players,
            seed,
            catalogs.units,
            catalogs.upgrades,
        )?;
        Ok(Self {
            world,
            opponents,
            guests: Vec::new(),
            checksums: Vec::new(),
            refusals: Vec::new(),
            commands: 0,
            loadouts: loadouts.map(str::to_owned),
            bundle: TickBundle {
                tick: Tick(0),
                commands: Vec::new(),
                state_checksum: None,
            },
            snapshot: RenderSnapshot::default(),
        })
    }

    /// Lets every opponent and guest decide for the coming tick.
    pub fn decide(&mut self) {
        self.bundle.tick = Tick(self.world.current_tick);
        self.bundle.commands.clear();
        for opponent in &mut self.opponents {
            opponent.decide(&self.world, &mut self.bundle.commands);
        }
        for guest in &mut self.guests {
            guest(&self.world, &mut self.bundle.commands);
        }
        self.commands += self.bundle.commands.len() as u64;
    }

    /// Adds `commands` behind those decided for the coming tick.
    pub fn add(&mut self, commands: impl IntoIterator<Item = PlayerCommand>) {
        self.bundle.commands.extend(commands);
    }

    /// Takes the surrenders out of the commands decided for the coming tick, and says whose they
    /// were.
    pub fn withdraw_surrenders(&mut self) -> Vec<PlayerId> {
        let mut quitters = Vec::new();
        self.bundle.commands.retain(|command| {
            let gives_up = command.order == UnitOrder::Surrender;
            if gives_up {
                quitters.push(command.player_id);
            }
            !gives_up
        });
        quitters
    }

    /// The commands decided for the coming tick.
    pub fn ordered(&self) -> &[PlayerCommand] {
        &self.bundle.commands
    }

    /// Runs the tick decided for.
    pub fn step(&mut self) -> Result<(), AnyError> {
        self.world.step_into(&self.bundle, &mut self.snapshot);
        let tick = self.world.current_tick;
        // A hall rebuilt on its own cells before its brood hatches leaves the brood no room: the
        // simulation rightly skips it, so that report is no fault of the match.
        let mut faults = self.world.diagnostics().iter().filter(|diagnostic| {
            !matches!(diagnostic, SimulationDiagnostic::DeathSpawnBlocked { .. })
        });
        if let Some(diagnostic) = faults.next() {
            return Err(format!("tick {tick}: {diagnostic}").into());
        }
        let refused = &mut self.refusals;
        let mut note = |index: usize, player: PlayerId, reason: String| {
            let order = self
                .bundle
                .commands
                .get(index)
                .map(|command| &command.order);
            refused.push(format!("{tick} {player:?} {order:?}: {reason}"));
        };
        for outcome in self.world.game_command_outcomes() {
            if let Err(error) = &outcome.result {
                note(outcome.command_index, outcome.player, error.to_string());
            }
        }
        for outcome in self.world.production_outcomes() {
            if let Err(error) = &outcome.result {
                note(outcome.command_index, outcome.player, error.to_string());
            }
        }
        for outcome in self.world.movement_outcomes() {
            if let Err(error) = &outcome.result {
                note(outcome.command_index, outcome.player, error.to_string());
            }
        }
        if tick.is_multiple_of(CHECKSUM_PERIOD) {
            self.checksums.push(self.world.last_checksum());
        }
        Ok(())
    }

    /// Plays until the match ends, `limit` ticks have run, or `done` holds.
    pub fn play_until(
        &mut self,
        limit: u32,
        mut done: impl FnMut(&Self) -> bool,
    ) -> Result<(), AnyError> {
        while !self.is_over() && self.world.current_tick < limit && !done(self) {
            self.decide();
            self.step()?;
        }
        Ok(())
    }

    pub fn is_over(&self) -> bool {
        self.world.match_state.result.is_over()
    }

    pub fn winner(&self) -> Option<PlayerId> {
        match self.world.match_state.result {
            MatchResult::Victory { winner, .. } => Some(winner),
            _ => None,
        }
    }

    /// What `player` has, by catalog slug, unfinished ones after a `+`; for reports.
    pub fn census(&self, player: PlayerId) -> String {
        let mut counts = std::collections::BTreeMap::<&str, (u32, u32)>::new();
        for entity in self.world.entities.values() {
            if entity.owner == player && entity.is_alive() {
                if let Ok(archetype) = self.world.catalog.get(entity.unit_type_id) {
                    let count = counts.entry(&archetype.slug).or_default();
                    if entity.is_completed {
                        count.0 += 1;
                    } else {
                        count.1 += 1;
                    }
                }
            }
        }
        let bank = player
            .slot()
            .map(|slot| &self.world.player_resources[slot])
            .map(|bank| {
                format!(
                    "{}m {}g {:?}/{:?}",
                    bank.minerals, bank.gas, bank.supply_used, bank.supply_max
                )
            });
        let list: Vec<String> = counts
            .iter()
            .map(|(slug, (done, open))| match open {
                0 => format!("{slug} {done}"),
                _ => format!("{slug} {done}+{open}"),
            })
            .collect();
        format!("{} | {}", bank.unwrap_or_default(), list.join(", "))
    }
}
