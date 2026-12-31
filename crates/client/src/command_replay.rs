//! Runs a recorded match again without a window and says where it parts from the record.
//!
//! # Responsibility
//! [`replay`] builds the starting world a [`MatchRecord`] describes from the files beneath an
//! assets root, steps it with the recorded commands and compares every tick's checksum. If the
//! record holds the parts of the recording machine's world, it names those that differ. The
//! `replay_log` example is its command line. Nothing is shown: this is no replay player.
//!
//! # Invariants
//! - The record's commands are everything the world is given, so no opponent script is run.
//! - A difference of build, rules or map does not stop the run. It is reported, because it is the
//!   first thing that explains a different checksum.

use std::path::Path;

use lockstep::Label;
use sim_core::catalog::{CatalogLoadError, RuntimeCatalogs};
use sim_core::scenario::{
    apply_initial_orders, build_world_with_catalogs, PlayerSetup, ScenarioError,
    StartLoadoutCatalog,
};
use sim_core::SimWorld;
use sim_map::{MapDocument, MapFile, MapFormatError};
use sim_types::{RenderSnapshot, Tick, TickBundle};

use crate::command_log::{world_parts, MatchRecord};
use crate::content_identity::{build_label, map_digest, map_file, rules_digest, ContentError};
use crate::skirmish::content::LOADOUTS_FILE;

/// Why a record cannot be run again.
#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    /// The files cannot be digested, or the map is missing.
    #[error(transparent)]
    Content(#[from] ContentError),
    /// The catalogs cannot be loaded.
    #[error(transparent)]
    Catalog(#[from] CatalogLoadError),
    /// The map cannot be read.
    #[error(transparent)]
    Map(#[from] MapFormatError),
    /// The starting world cannot be built.
    #[error(transparent)]
    World(#[from] ScenarioError),
}

/// Where a run of a record ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every checksum equals the recorded one.
    Matches {
        /// Ticks run.
        ticks: u32,
    },
    /// The first checksum that differs.
    Differs {
        /// The differing world's tick; 0 is the starting world.
        tick: Tick,
        /// The checksum in the record, of the machine that wrote it.
        recorded: u64,
        /// The checksum of this run.
        replayed: u64,
    },
}

/// What running a record again showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replay {
    /// Whether the run equals the record.
    pub outcome: Outcome,
    /// The parts of the world that differ from the recording machine's after the record's last
    /// tick, or `None` if the record does not hold them.
    pub parts: Option<Vec<Label>>,
    /// What differs between this machine and the recording one, and the first failure the
    /// simulation reported, one line each.
    pub notes: Vec<String>,
}

/// Runs `record` again with the files beneath `assets_root`.
///
/// # Errors
/// [`ReplayError`] when the files do not allow building the record's starting world.
pub fn replay(record: &MatchRecord, assets_root: &Path) -> Result<Replay, ReplayError> {
    let mut notes = differences(record, assets_root)?;
    let mut world = starting_world(record, assets_root)?;
    let outcome = run(record, &mut world, &mut notes);
    Ok(Replay {
        outcome,
        parts: differing_parts(record, &world),
        notes,
    })
}

/// How this machine's build and files differ from the recording one's.
fn differences(record: &MatchRecord, assets_root: &Path) -> Result<Vec<String>, ReplayError> {
    let header = &record.header;
    let mut notes = Vec::new();
    let build = build_label();
    if build != header.build {
        notes.push(format!(
            "this build is {build}, the recording one was {}",
            header.build
        ));
    }
    if rules_digest(assets_root)? != header.rules {
        notes.push("the rule files differ from the recording machine's".to_owned());
    }
    let map = &header.setup.map;
    if map_digest(assets_root, map)? != header.setup.map_digest {
        notes.push(format!("the map {map} differs from the agreed one"));
    }
    if !record.complete {
        notes.push("the record ends before the match did: it was full".to_owned());
    }
    Ok(notes)
}

/// The world a network match of the record's setup starts from.
fn starting_world(record: &MatchRecord, assets_root: &Path) -> Result<SimWorld, ReplayError> {
    let setup = &record.header.setup;
    let catalogs = RuntimeCatalogs::load_from_directory(assets_root.join("catalog"))?;
    let loadouts = StartLoadoutCatalog::load(assets_root.join(LOADOUTS_FILE))?;
    let document: MapDocument = MapFile::load(&assets_root.join(map_file(&setup.map)))?.decode()?;
    let players = [&setup.host, &setup.guest].map(|seat| PlayerSetup {
        player_slot: seat.slot.id().0,
        loadout_slug: seat.loadout.as_str().to_owned(),
    });
    let mut world = build_world_with_catalogs(
        &document,
        &loadouts,
        &players,
        setup.seed,
        catalogs.units,
        catalogs.upgrades,
    )?;
    // As the client does for a scenario without initial orders; it also computes the checksum.
    apply_initial_orders(&mut world, &document, &players, &[])?;
    Ok(world)
}

/// The parts in which `world`, run to the record's end, differs from the recording machine's.
fn differing_parts(record: &MatchRecord, world: &SimWorld) -> Option<Vec<Label>> {
    if record.parts.is_empty() {
        return None;
    }
    let here = world_parts(world);
    let differing = record.parts.iter().filter(|part| !here.contains(part));
    Some(differing.map(|part| part.name.clone()).collect())
}

/// Steps `world` through the record's ticks until a checksum differs, and on to the last one if the
/// record holds the parts of the world there.
fn run(record: &MatchRecord, world: &mut SimWorld, notes: &mut Vec<String>) -> Outcome {
    let start = record.header.start_checksum;
    let mut difference = (world.last_checksum() != start).then(|| Outcome::Differs {
        tick: Tick::ZERO,
        recorded: start,
        replayed: world.last_checksum(),
    });
    let mut snapshot = RenderSnapshot::default();
    let mut bundle = TickBundle {
        tick: Tick::ZERO,
        commands: Vec::new(),
        state_checksum: None,
    };
    let mut ticks = 0;
    let mut reported = false;
    for recorded in &record.ticks {
        if difference.is_some() && record.parts.is_empty() {
            break;
        }
        bundle.tick = Tick(world.current_tick);
        bundle.commands.clone_from(&recorded.commands);
        world.step_into(&bundle, &mut snapshot);
        ticks += 1;
        // Beyond a difference the commands may not suit this world.
        if difference.is_some() {
            continue;
        }
        if let Some(diagnostic) = world.diagnostics().first().filter(|_| !reported) {
            notes.push(format!("tick {ticks}: {diagnostic}"));
            reported = true;
        }
        if world.last_checksum() != recorded.checksum {
            difference = Some(Outcome::Differs {
                tick: Tick(ticks),
                recorded: recorded.checksum,
                replayed: world.last_checksum(),
            });
        }
    }
    difference.unwrap_or(Outcome::Matches { ticks })
}
