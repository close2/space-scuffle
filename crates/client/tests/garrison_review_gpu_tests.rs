//! Review captures of a garrisoned Bunker firing (plan `docs/plans/2026-12-09-bunker-garrison.md`
//! §11 WP5, D-11, Q0202 (a)): pictures for the owner, not a test of the gate.
//!
//! # Responsibility
//! When `SPACE_SCUFFLE_GARRISON_REVIEW_OUT` names a directory, the ignored parent
//! [`garrison_review`] runs one offscreen GPU child through `support/gpu_run.rs` (charter §7)
//! that boots the production client on the shipped battle (`support/gpu_battle.rs`), kills the
//! mobile units, builds the local player a completed Bunker analogue with four Marine analogues
//! aboard and an enemy (the sturdiest ground unit with media) holding position in their reach,
//! and captures, into
//! `<directory>/<driver>/`, the frames `fire-0` to `fire-7`, one tick apart from the first tick the
//! enemy is struck. The passengers' own tracers leave the dome's rim (D-11); the Bunker keeps its
//! Idle clip and gets no attack clip (Q0202 (a), S-B5).
//!
//! Without the variable the parent does nothing, and both tests are ignored, so the gate runs
//! nothing here. The simulation's claims about the same shots are `garrison_tests.rs`
//! (`a_garrison_shot_leaves_the_domes_rim`).

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_battle.rs"]
mod gpu_battle;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/unit_cycling.rs"]
mod unit_cycling;

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::runtime_battle::DEFAULT_BATTLE_SCENARIO;
use sim_core::UnitArchetype;
use sim_types::{EntityId, PlayerId, UnitOrder, UnitTypeId};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the review captures go to; the review parent does
/// nothing without it.
const REVIEW_VAR: &str = "SPACE_SCUFFLE_GARRISON_REVIEW_OUT";

/// Environment variable carrying the review child's output directory.
const REVIEW_CHILD_VAR: &str = "SPACE_SCUFFLE_GARRISON_REVIEW_CHILD_OUT";

/// The review child.
const REVIEW_CHILD: &str = "garrison_review_child";

/// Review capture size.
const REVIEW_SIZE: UVec2 = UVec2::new(1280, 720);

/// Camera distance of the review captures, world units: the Bunker and its target in one view.
const REVIEW_DISTANCE: f32 = 14.0;

/// Frames between a staged change and its capture (the camera's look height eases).
const REVIEW_SETTLE_FRAMES: usize = 40;

/// The enemy's player.
const ENEMY: PlayerId = PlayerId(1);

/// Passengers staged aboard: the Bunker analogue's four slots.
const PASSENGERS: usize = 4;

/// Centre distance from the Bunker to the enemy it fires at, world units: inside the Marine
/// analogue's reach from the Bunker (5 + 1 + the Bunker's and the target's radii).
const TARGET_DISTANCE: f32 = 6.0;

/// Ticks the child waits for the first strike.
const STRIKE_TICKS: u32 = 250;

/// Frames captured from the first strike on, one tick apart.
const SHOTS: u32 = 8;

/// The archetype whose `sc2_analogue` starts with `name` and a parenthesis.
fn analogue(harness: &Harness, name: &str) -> UnitTypeId {
    harness
        .world()
        .catalog
        .archetypes()
        .find(|archetype: &&UnitArchetype| {
            archetype
                .sc2_analogue()
                .and_then(|analogue| analogue.split(" (").next())
                == Some(name)
        })
        .unwrap_or_else(|| panic!("an archetype with the analogue {name}"))
        .unit_type_id
}

/// The ground unit with media and the most life: a target that lives through several volleys.
fn sturdiest_presentable_walker(harness: &Harness) -> UnitTypeId {
    let assets = battle_harness::assets();
    harness
        .world()
        .catalog
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && archetype.default_locomotion.max_speed > sim_types::SimScalar::ZERO
                && matches!(archetype.shape, sim_types::ShapeKind::UnitSphere)
                && battle_harness::presentable(&assets, &archetype.slug)
        })
        .max_by_key(|archetype| (archetype.max_hp, archetype.unit_type_id))
        .expect("a ground unit with media")
        .unit_type_id
}

/// Places a completed Bunker analogue for the local player on the first free site east of its
/// base, scanning outwards; returns it.
fn place_bunker(harness: &mut Harness) -> EntityId {
    let kind = analogue(harness, "Bunker");
    let base = harness.local_structure();
    let position = harness.world().entities[&base].position;
    let (bx, by) = harness
        .world()
        .map
        .world_to_cell(position)
        .expect("the base stands on the map");
    for distance in 8..40_u32 {
        for dy in [0_i32, -4, 4, -8, 8] {
            let x = bx + distance;
            let Some(y) = by.checked_add_signed(dy) else {
                continue;
            };
            if let Ok(id) = harness
                .world_mut()
                .spawn_structure(kind, LOCAL_PLAYER, x, y)
            {
                return id;
            }
        }
    }
    panic!("no free site for the Bunker east of the base");
}

/// The review child: a Bunker with four Marine analogues aboard firing at an enemy holding
/// position, captured on the ticks from the first strike on.
fn run_review_child() {
    let Some(directory) = std::env::var_os(REVIEW_CHILD_VAR).map(std::path::PathBuf::from) else {
        println!("{REVIEW_CHILD_VAR} is not set: this child runs only under its parent");
        return;
    };
    let mut harness = gpu_battle::boot_on_gpu(DEFAULT_BATTLE_SCENARIO, REVIEW_SIZE);
    gpu_battle::ready(&mut harness);
    unit_cycling::kill_mobile_units(harness.world_mut());
    gpu_battle::run_ticks(&mut harness, 2);
    let bunker = place_bunker(&mut harness);
    let centre = harness.simulated_position(bunker);
    let marine = analogue(&harness, "Marine");
    for slot in 0..PASSENGERS {
        let at = centre + Vec2::new(slot as f32 - 1.5, -3.0);
        let world = harness.world_mut();
        let id = world
            .spawn_unit(marine, LOCAL_PLAYER, battle_harness::sim_position(at))
            .expect("a Marine analogue beside the Bunker");
        world
            .try_load_unit_into_transport(id, bunker)
            .expect("the Marine analogue boards the Bunker");
    }
    let target_at = centre + Vec2::new(TARGET_DISTANCE, 0.0);
    let target_kind = sturdiest_presentable_walker(&harness);
    let enemy = {
        let world = harness.world_mut();
        let id = world
            .spawn_unit(target_kind, ENEMY, battle_harness::sim_position(target_at))
            .expect("the enemy beside the Bunker");
        world
            .entities
            .get_mut(&id)
            .expect("the enemy")
            .issue_order(UnitOrder::HoldPosition, false)
            .expect("hold position");
        id
    };
    {
        let world = harness.app.world_mut();
        let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
        camera.target = (centre + target_at) * 0.5;
        camera.distance = REVIEW_DISTANCE;
    }
    harness.step(REVIEW_SETTLE_FRAMES);
    let full = harness.world().entities[&enemy].hp;
    let mut waited = 0;
    while harness.world().entities[&enemy].hp >= full {
        assert!(waited < STRIKE_TICKS, "the enemy was never struck");
        gpu_battle::run_ticks(&mut harness, 1);
        waited += 1;
    }
    for shot in 0..SHOTS {
        gpu_battle::capture(&mut harness, &directory, &format!("fire-{shot}"));
        gpu_battle::run_ticks(&mut harness, 1);
    }
}

#[test]
#[ignore = "a GPU child of garrison_review"]
fn garrison_review_child() {
    run_review_child();
}

/// The WP5 review captures (plan §11): set [`REVIEW_VAR`] to a directory and run this ignored
/// test; the captures land in `<directory>/<driver>/`.
#[test]
#[ignore = "review captures only: run with SPACE_SCUFFLE_GARRISON_REVIEW_OUT set"]
fn garrison_review() -> TestResult {
    let Some(out) = std::env::var_os(REVIEW_VAR).map(std::path::PathBuf::from) else {
        println!("{REVIEW_VAR} is not set: nothing to capture");
        return Ok(());
    };
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", REVIEW_CHILD]);
    let driver = command.driver().map_or("unknown", gpu_run::GpuDriver::name);
    let directory = out.join(driver);
    std::fs::create_dir_all(&directory)?;
    command.env(REVIEW_CHILD_VAR, &directory);
    command.assert_passes_validation(REVIEW_CHILD);
    Ok(())
}
