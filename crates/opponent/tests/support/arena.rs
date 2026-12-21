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
use sim_core::SimWorld;
use sim_map::{MapDocument, MapEntityId, MapFile, MapResource, ResourceKind};
use sim_types::{MatchResult, PlayerCommand, PlayerId, RenderSnapshot, Tick, TickBundle};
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

/// Cells of the free field below slot 0's ramp, a hall's place at `(36, 12)` between them.
const FREE_FIELD: [(ResourceKind, (u32, u32)); 10] = [
    (ResourceKind::Mineral, (42, 7)),
    (ResourceKind::Mineral, (43, 8)),
    (ResourceKind::Mineral, (42, 9)),
    (ResourceKind::Mineral, (43, 11)),
    (ResourceKind::Mineral, (43, 13)),
    (ResourceKind::Mineral, (42, 15)),
    (ResourceKind::Mineral, (43, 16)),
    (ResourceKind::Mineral, (42, 17)),
    (ResourceKind::Gas, (36, 5)),
    (ResourceKind::Gas, (36, 19)),
];

/// The shipped map with one more field outside each player's ramp, the second one the first
/// turned by half a turn. No shipped map has a field beyond the starts'.
pub fn map_with_free_fields() -> Result<MapDocument, AnyError> {
    let mut map = shipped_map()?;
    let turned = FREE_FIELD.map(|(kind, (x, y))| {
        // A mineral node is two cells wide and named by the western one.
        let east = u32::from(kind == ResourceKind::Mineral);
        (kind, (map.width - 1 - x - east, map.height - 1 - y))
    });
    for (id, (kind, cell)) in (1_000..).zip(FREE_FIELD.into_iter().chain(turned)) {
        map.resources.push(MapResource {
            id: MapEntityId(id),
            kind,
            cell,
            amount: match kind {
                ResourceKind::Mineral => 1_500,
                ResourceKind::Gas => 2_500,
            },
        });
    }
    Ok(map)
}

/// One running match.
pub struct Arena {
    pub world: SimWorld,
    pub opponents: Vec<Opponent>,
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

    /// Lets every opponent decide for the coming tick.
    pub fn decide(&mut self) {
        self.bundle.tick = Tick(self.world.current_tick);
        self.bundle.commands.clear();
        for opponent in &mut self.opponents {
            opponent.decide(&self.world, &mut self.bundle.commands);
        }
        self.commands += self.bundle.commands.len() as u64;
    }

    /// The commands decided for the coming tick.
    pub fn ordered(&self) -> &[PlayerCommand] {
        &self.bundle.commands
    }

    /// Runs the tick decided for.
    pub fn step(&mut self) -> Result<(), AnyError> {
        self.world.step_into(&self.bundle, &mut self.snapshot);
        let tick = self.world.current_tick;
        if let Some(diagnostic) = self.world.diagnostics().first() {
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
