//! Creep presentation through the production client, without a GPU (plan `2026-12-02-creep`
//! §4, §5, WP8; the GPU half of CR-13 is `creep_gpu_tests.rs`).
//!
//! # Responsibility
//! Proves what the terrain is handed to draw creep from:
//! - every battle's terrain, in both profiles, carries the creep flag and the shipped look in its
//!   material, and the coverage covers the map;
//! - a battle presented to a player draws the creep the viewer **knows**: the coverage's targets
//!   are exactly the view's creep bits, so creep the viewer has not seen (the enemy's base, in
//!   fog) never reaches the coverage, while the viewer's own base's creep does;
//! - the sandbox, which shows the truth, draws the world's creep cell for cell;
//! - a faction that spreads creep with no resolvable look, or naming a look the file lacks, ends
//!   start-up with its typed error (plan `2026-12-16-per-faction-creep` P-1);
//! - a cell whose faction changes cross-fades between two look layers on a running clock (P-11).
//!
//! # How it fits
//! It boots the client with `support/battle_harness.rs`, which has no renderer. No shipped row
//! of the creep faction has media to present yet, so creep is grown by giving the start
//! structures' row the creep source a shipped row names, in memory (a data change, creep plan
//! D-2): from the next tick both start bases take their birth mask and grow. That row's faction
//! names no creep look, so the harness draws it in the shipped look, as a `factions.ron` row
//! naming that look would (per-faction plan D-2).

#![allow(
    clippy::expect_used,
    clippy::cast_possible_truncation,
    reason = "a failed test is a panic; map cell indices fit u32"
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::battle_pipeline::creep_coverage::FactionBits;
use client::battle_pipeline::creep_coverage::{CreepCoverage, FULL_COVERAGE};
use client::battle_pipeline::fog::BattleFog;
use client::creep::look::CreepLooks;
use client::creep::CREEP_LOOKS_BUFFER;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::terrain::{
    TerrainMaterial, TerrainMaterialHandle, TerrainParamsState, OVERLAY_FLAG_CREEP,
};
use client::ClientMode;
use sim_types::FactionId;

/// Ticks the start creep grows before a claim is checked.
const GROW_TICKS: u32 = 40;

/// Runs `ticks` simulation ticks, then pauses.
fn run_ticks(harness: &mut Harness, ticks: u32) {
    let goal = harness.world().current_tick + ticks;
    harness.resume();
    let mut frames = 0;
    while harness.world().current_tick < goal {
        harness.step(1);
        frames += 1;
        assert!(frames < 10_000, "the battle stopped ticking");
    }
    harness.pause();
    // One more frame, so the presentation reads the last tick.
    harness.step(1);
}

/// Gives the start structures' row the creep source a shipped row names, in memory.
fn grow_start_creep(harness: &mut Harness) {
    let world = harness.world_mut();
    let source = world
        .catalog
        .archetypes()
        .find_map(|archetype| archetype.capabilities.creep_source.clone())
        .expect("a shipped row names a creep source");
    let hall = world
        .map
        .structures()
        .keys()
        .find_map(|id| {
            let unit = world.entities.get(id)?;
            (unit.owner == LOCAL_PLAYER).then_some(unit.unit_type_id)
        })
        .expect("the local player starts with a structure");
    world
        .catalog
        .get_mut(hall)
        .expect("the structure's row")
        .capabilities
        .creep_source = Some(source);
    harness.draw_unlooked_creep_in_the_shipped_look();
}

/// Whether row-major cell `index` is set in `words`.
fn bit(words: &[u64], index: usize) -> bool {
    words
        .get(index / 64)
        .is_some_and(|word| word & (1 << (index % 64)) != 0)
}

/// The battle terrain's flags and the creep looks' buffer in its material.
fn terrain_creep(harness: &Harness) -> (u32, Handle<bevy::render::storage::ShaderStorageBuffer>) {
    let world = harness.app.world();
    let flags = world.resource::<TerrainParamsState>().overlay_flags;
    let handle = world.resource::<TerrainMaterialHandle>();
    let material = world
        .resource::<Assets<TerrainMaterial>>()
        .get(&handle.0)
        .expect("the battle's terrain material exists");
    assert_eq!(material.extension.params.overlay_flags, flags);
    (flags, material.extension.creep_looks.clone())
}

/// Every battle's terrain draws creep with the shipped looks, in both profiles, and the coverage
/// covers the map with one layer per look.
#[test]
fn every_battle_terrain_draws_creep_with_the_shipped_looks() {
    for mode in [ClientMode::Skirmish, ClientMode::LiveBattle] {
        let mut harness = Harness::boot_scenario(mode, SKIRMISH_SCENARIO);
        run_ticks(&mut harness, 2);
        let looks = harness
            .app
            .world()
            .get_resource::<CreepLooks>()
            .expect("the client loads the creep looks")
            .clone();
        let (flags, buffer) = terrain_creep(&harness);
        assert_ne!(
            flags & OVERLAY_FLAG_CREEP,
            0,
            "{mode:?}: the terrain draws creep"
        );
        assert_eq!(
            buffer.id(),
            CREEP_LOOKS_BUFFER.id(),
            "{mode:?}: the material binds the looks' buffer"
        );
        let held = harness
            .app
            .world()
            .resource::<Assets<bevy::render::storage::ShaderStorageBuffer>>()
            .get(CREEP_LOOKS_BUFFER.id())
            .and_then(|buffer| buffer.data.clone());
        let expected = bevy::render::storage::ShaderStorageBuffer::from(looks.params()).data;
        assert_eq!(
            held, expected,
            "{mode:?}: the buffer holds the shipped looks"
        );
        let named: std::collections::BTreeSet<&str> = looks
            .layers()
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        assert!(
            named.len() == looks.layers().len() && !named.is_empty(),
            "{mode:?}: one layer per distinct shipped look"
        );
        let coverage = harness.app.world().resource::<CreepCoverage>();
        assert_eq!(
            coverage.layers(),
            looks.layers().len(),
            "{mode:?}: one coverage layer per look layer"
        );
        let map = &harness.world().map;
        assert_eq!(
            coverage.levels().len(),
            map.width() as usize * map.height() as usize * coverage.layers(),
            "{mode:?}: the coverage covers the map in every layer"
        );
        assert!(
            coverage.levels().iter().all(|level| *level == 0),
            "{mode:?}: no shipped start has creep"
        );
    }
}

/// A battle presented to a player draws the creep its viewer knows and nothing else: the
/// coverage's targets are the view's creep bits, the viewer's own base's creep is among them, and
/// the enemy's base's creep, in fog, is not (creep plan D-12, §4).
#[test]
fn the_players_coverage_is_the_creep_it_knows_never_the_truth() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    run_ticks(&mut harness, 2);
    grow_start_creep(&mut harness);
    run_ticks(&mut harness, GROW_TICKS);
    let world = harness.app.world();
    let fog = world.resource::<BattleFog>();
    let coverage = world.resource::<CreepCoverage>();
    let truth = harness.world().creep().field();
    let cells = coverage.targets().len();
    let known: Vec<bool> = (0..cells).map(|index| bit(fog.creep(), index)).collect();
    for (index, target) in coverage.targets().iter().enumerate() {
        assert_eq!(
            *target == FULL_COVERAGE,
            known[index],
            "cell {index}: the coverage is the view's knowledge"
        );
    }
    let seen = known.iter().filter(|known| **known).count();
    let hidden = (0..cells)
        .filter(|index| truth.has_creep_index(*index as u32) && !known[*index])
        .count();
    assert!(seen > 0, "the viewer sees its own base's creep");
    assert!(
        hidden > 0,
        "premise: creep the viewer has not seen exists (the enemy's base)"
    );
}

/// A match opens on its start creep: the first picture draws it in full, with nothing blending
/// in, and the first ticks blend only what grows from there.
#[test]
fn a_match_opens_with_its_start_creep_drawn_in_full() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, "scenarios/swarm_skirmish.ron");
    assert_eq!(harness.world().current_tick, 0, "premise: no tick ran");
    let coverage = harness.app.world().resource::<CreepCoverage>();
    let opening = coverage.levels().to_vec();
    assert!(opening.contains(&FULL_COVERAGE), "the hall stands on creep");
    assert_eq!(opening, coverage.targets(), "nothing is left to blend");
    assert_eq!(coverage.blend_steps(), 0, "and nothing was blended");
    run_ticks(&mut harness, 1);
    let coverage = harness.app.world().resource::<CreepCoverage>();
    let grown = coverage.targets().iter().zip(&opening);
    let (new, held) = grown.fold((0, 0), |(new, held), (now, then)| {
        let creep = usize::from(*now == FULL_COVERAGE);
        let before = usize::from(*then == FULL_COVERAGE);
        (new + creep * (1 - before), held + creep * before)
    });
    assert!(
        new * 10 < held,
        "the first tick adds a rim at most: {new} new cells, {held} held"
    );
}

/// The sandbox shows the truth: its coverage's targets are the world's creep, cell for cell.
#[test]
fn the_sandbox_coverage_is_the_true_creep() {
    let mut harness = Harness::boot_scenario(ClientMode::LiveBattle, SKIRMISH_SCENARIO);
    run_ticks(&mut harness, 2);
    grow_start_creep(&mut harness);
    run_ticks(&mut harness, GROW_TICKS);
    assert!(
        harness.app.world().get_resource::<BattleFog>().is_none(),
        "premise: the sandbox has no fog"
    );
    let coverage = harness.app.world().resource::<CreepCoverage>();
    let truth = harness.world().creep().field();
    assert!(truth.count() > 0, "premise: the start bases grew creep");
    for (index, target) in coverage.targets().iter().enumerate() {
        assert_eq!(
            *target == FULL_COVERAGE,
            truth.has_creep_index(index as u32),
            "cell {index}: the sandbox's coverage is the truth"
        );
    }
}

/// Runs the production start-up system that loads the creep looks against the catalog loaded
/// from `root`, and returns whether the app was told to end with an error and whether the looks
/// were installed.
fn start_up_creep(root: &std::path::Path) -> (bool, bool) {
    let assets = client::ResolvedAssetsRoot::from_directory(root).expect("assets root");
    let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(root.join("catalog"))
        .expect("the edited catalog loads");
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_event::<AppExit>()
        .insert_resource(assets)
        .insert_resource(client::CatalogResource(catalogs.units))
        .add_systems(Startup, client::creep::load_creep_looks);
    app.update();
    let failed = app
        .world()
        .resource::<Events<AppExit>>()
        .iter_current_update_events()
        .any(|exit| *exit != AppExit::Success);
    (failed, app.world().get_resource::<CreepLooks>().is_some())
}

/// P-1 (plan `2026-12-16-per-faction-creep` D-2): a faction that spreads creep and resolves no
/// look, or names a look `creep_look.ron` lacks, ends start-up with its error and installs no
/// looks; nothing is substituted. The shipped data starts.
#[test]
fn an_unresolved_creep_look_is_refused() {
    let shipped = battle_harness::assets();
    assert_eq!(
        start_up_creep(&shipped),
        (false, true),
        "the shipped data starts"
    );
    let factions =
        std::fs::read_to_string(shipped.join("catalog/factions.ron")).expect("shipped factions");
    let named: Vec<&str> = factions
        .lines()
        .filter(|line| line.trim_start().starts_with("creep_look:"))
        .collect();
    assert!(!named.is_empty(), "premise: a faction names its look");
    let mut none = factions.clone();
    for line in &named {
        none = none.replace(&format!("{line}\n"), "");
    }
    let root = battle_harness::root_with_catalog_files(&[("factions.ron", none)]);
    assert_eq!(
        start_up_creep(root.path()),
        (true, false),
        "no look resolves"
    );
    let missing = factions.replacen(named[0].trim(), "creep_look: Some(\"no_such_look\"),", 1);
    let root = battle_harness::root_with_catalog_files(&[("factions.ron", missing)]);
    assert_eq!(
        start_up_creep(root.path()),
        (true, false),
        "the look is missing"
    );
}

/// P-11 (plan `2026-12-16-per-faction-creep` D-5): a cell whose faction changes eases down in
/// its old look's layer while it eases up in the new one, so its shown bytes in the two layers
/// sum to full coverage throughout the blend on a running clock, and it ends fully in the new
/// layer.
#[test]
fn a_repainted_cell_cross_fades() {
    use client::battle_pipeline::commands::SessionGeneration;
    let (a, b) = (FactionId(2), FactionId(3));
    let layer_of = |faction: FactionId| Some(usize::from(faction == b));
    let size = Some(UVec2::new(8, 8));
    let session = Some(SessionGeneration::FIRST);
    let mut coverage = CreepCoverage::default();
    let cell = 19;
    let start = [1_u64 << cell, 0];
    coverage.refresh(
        session,
        size,
        1,
        (
            2,
            &FactionBits::concatenated(&[a, b], &[start[0], 0], layer_of),
        ),
    );
    assert_eq!(coverage.layer_levels(0)[cell], FULL_COVERAGE);
    assert_eq!(coverage.layer_levels(1)[cell], 0);
    coverage.refresh(
        session,
        size,
        2,
        (
            2,
            &FactionBits::concatenated(&[a, b], &[0, start[0]], layer_of),
        ),
    );
    let mut frames = 0;
    while coverage.ease(0.1, 1.0) {
        let (old, new) = (
            coverage.layer_levels(0)[cell],
            coverage.layer_levels(1)[cell],
        );
        assert_eq!(
            u16::from(old) + u16::from(new),
            u16::from(FULL_COVERAGE),
            "frame {frames}: the cell cross-fades"
        );
        assert_eq!(coverage.dirty_layers(), [true, true]);
        frames += 1;
    }
    assert_eq!(frames, 10, "one second at 0.1 s a frame");
    assert_eq!(coverage.layer_levels(0)[cell], 0);
    assert_eq!(coverage.layer_levels(1)[cell], FULL_COVERAGE);
}
