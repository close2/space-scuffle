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
//! - the sandbox, which shows the truth, draws the world's creep cell for cell.
//!
//! # How it fits
//! It boots the client with `support/battle_harness.rs`, which has no renderer. No shipped row
//! of the creep faction has media to present yet, so creep is grown by giving the start
//! structures' row the creep source a shipped row names, in memory (a data change, creep plan
//! D-2): from the next tick both start bases take their birth mask and grow.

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
use client::battle_pipeline::creep_coverage::{CreepCoverage, FULL_COVERAGE};
use client::battle_pipeline::fog::BattleFog;
use client::creep::look::CreepLook;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::terrain::{
    TerrainMaterial, TerrainMaterialHandle, TerrainParamsState, OVERLAY_FLAG_CREEP,
};
use client::ClientMode;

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
}

/// Whether row-major cell `index` is set in `words`.
fn bit(words: &[u64], index: usize) -> bool {
    words
        .get(index / 64)
        .is_some_and(|word| word & (1 << (index % 64)) != 0)
}

/// The battle terrain's flags and creep look in its material.
fn terrain_creep(harness: &Harness) -> (u32, client::terrain::CreepLookParams) {
    let world = harness.app.world();
    let flags = world.resource::<TerrainParamsState>().overlay_flags;
    let handle = world.resource::<TerrainMaterialHandle>();
    let material = world
        .resource::<Assets<TerrainMaterial>>()
        .get(&handle.0)
        .expect("the battle's terrain material exists");
    assert_eq!(material.extension.params.overlay_flags, flags);
    (flags, material.extension.creep)
}

/// Every battle's terrain draws creep with the shipped look, in both profiles, and the coverage
/// covers the map.
#[test]
fn every_battle_terrain_draws_creep_with_the_shipped_look() {
    for mode in [ClientMode::Skirmish, ClientMode::LiveBattle] {
        let mut harness = Harness::boot_scenario(mode, SKIRMISH_SCENARIO);
        run_ticks(&mut harness, 2);
        let look = harness
            .app
            .world()
            .get_resource::<CreepLook>()
            .expect("the client loads the creep look")
            .params();
        let (flags, params) = terrain_creep(&harness);
        assert_ne!(
            flags & OVERLAY_FLAG_CREEP,
            0,
            "{mode:?}: the terrain draws creep"
        );
        assert_eq!(
            params, look,
            "{mode:?}: the material holds the shipped look"
        );
        let coverage = harness.app.world().resource::<CreepCoverage>();
        let map = &harness.world().map;
        assert_eq!(
            coverage.levels().len(),
            map.width() as usize * map.height() as usize,
            "{mode:?}: the coverage covers the map"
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
