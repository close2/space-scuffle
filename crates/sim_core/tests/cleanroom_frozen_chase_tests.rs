//! # Integration Test: B-400's frozen leashed chase re-measured under `Cleanroom` (WP-C8c)
//!
//! # Responsibility
//! Plan `2026-12-20-cleanroom-movement` Amendment 24 (c), "Superseded rows", for `DESIGN.md`
//! §4 B-400: under `Horizon` an automatic chase whose target's ring lies beyond the 21-unit
//! acquire leash stands holding its attack order, neither walked on to the leash nor given up
//! (21 walkers in 9 of 200 idle `enemy-press` scenes, 55–460 ticks). This file plays the row's
//! own reproduction, the first 200 development scenes of the movement harness's `enemy-press`
//! family in the idle stance, under `Horizon` (the control, which must still show the defect)
//! and under `Cleanroom`, and counts the frozen chases. It is a measurement (about 18 minutes in
//! release, run by WP-C8c's queued run), not a gate test: its meter has no open-ring condition,
//! so it reads more than the row's classifier did (evidence §C8c.4).
//!
//! # How it fits
//! The harness's scenes and world builder (`sim_fixtures::harness`), stepped tick by tick
//! through `SimWorld::step` with the scene's opening commands, as the harness plays them.
//!
//! # Invariants
//! - A frozen chase is a unit whose front order is an acquired `AttackTarget` that it does not
//!   fire on (no weapon target), whose target or itself is beyond the 21-unit leash from where
//!   the chase began, which stands more than [`RING_DEPTH`] from its target (not packed in the
//!   ring round it), and which does not move for at least [`FROZEN_TICKS`] consecutive ticks:
//!   the row's mechanism and shortest episode.
//! - Development seeds only, the first 200 idle scenes (the row's set).

use std::collections::BTreeMap;

use sim_core::catalog::MovementPipeline;
use sim_core::SimWorld;
use sim_fixtures::harness::corpus::generate;
use sim_fixtures::harness::{build_world, opening_commands, Family, RunOptions};
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The shortest frozen episode the row records, ticks.
const FROZEN_TICKS: u32 = 55;

/// Centre distance to its target, world units, beyond which a standing chaser is not one of the
/// attackers packed round that target (traced: under `Cleanroom` in scene 114 the standing
/// chasers touch friends 0.8 to 3.0 from their target, a full ring three rows deep).
const RING_DEPTH: i32 = 3;

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

/// The target of `id`'s acquired chase, if its front order is one and it does not fire.
fn unfired_chase(world: &SimWorld, id: EntityId) -> Option<EntityId> {
    let entity = world.entities.get(&id)?;
    match entity.order_queue.front()? {
        UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Acquired,
        } if entity.weapon_target.is_none() => Some(*target),
        _ => None,
    }
}

/// One scene's frozen chases: (units, longest episode in ticks).
fn scene_frozen(
    seed: u64,
    options: &RunOptions,
) -> Result<Option<(u32, u32)>, Box<dyn std::error::Error>> {
    let scene = generate(Family::EnemyPress, seed, false);
    if !scene.params.contains("stance=idle") {
        return Ok(None);
    }
    let leash = options.rules.acquire_leash_radius();
    let (mut world, ids) = build_world(&scene, options)?;
    let mut commands = opening_commands(&scene, &ids);
    let mut last: BTreeMap<EntityId, SimVec2> = BTreeMap::new();
    let mut chase: BTreeMap<EntityId, (EntityId, SimVec2)> = BTreeMap::new();
    let mut run: BTreeMap<EntityId, u32> = BTreeMap::new();
    let mut best: BTreeMap<EntityId, u32> = BTreeMap::new();
    for _ in 0..scene.ticks {
        step(&mut world, std::mem::take(&mut commands));
        for &id in &ids {
            let Some(position) = world.entities.get(&id).map(|e| e.position) else {
                continue;
            };
            let still = last.insert(id, position) == Some(position);
            let target = unfired_chase(&world, id);
            // The chase's origin: where the unit stood when this acquired target became its
            // order (the leash is measured from there).
            let origin = if let Some(t) = target {
                let entry = chase.entry(id).or_insert((t, position));
                if entry.0 != t {
                    *entry = (t, position);
                }
                Some(entry.1)
            } else {
                chase.remove(&id);
                None
            };
            let beyond = match (target, origin) {
                (Some(t), Some(origin)) => world.entities.get(&t).is_some_and(|e| {
                    let apart = (e.position - position).length();
                    apart > SimScalar::from_i32(RING_DEPTH)
                        && ((e.position - origin).length() > leash
                            || (position - origin).length() > leash)
                }),
                _ => false,
            };
            let count = run.entry(id).or_insert(0);
            *count = if still && beyond { *count + 1 } else { 0 };
            let top = best.entry(id).or_insert(0);
            *top = (*top).max(*count);
        }
    }
    let frozen: Vec<u32> = best
        .values()
        .copied()
        .filter(|&t| t >= FROZEN_TICKS)
        .collect();
    Ok(Some((
        u32::try_from(frozen.len())?,
        frozen.iter().copied().max().unwrap_or(0),
    )))
}

/// One measurement: (idle scenes, the seeds of scenes with a frozen chase, frozen units,
/// longest episode in ticks).
type Measured = (u32, Vec<u64>, u32, u32);

/// Plays `seeds` (idle scenes only) under `pipeline`. Returns (idle scenes, scenes with a
/// frozen chase and their seeds, frozen units, longest episode in ticks).
fn frozen_chases(
    pipeline: MovementPipeline,
    seeds: impl IntoIterator<Item = u64>,
    idle_wanted: u32,
) -> Result<Measured, Box<dyn std::error::Error>> {
    let options = RunOptions::with_pipeline(pipeline)?;
    let (mut idle, mut scenes, mut units, mut longest) = (0, Vec::new(), 0, 0);
    for seed in seeds {
        if idle == idle_wanted {
            break;
        }
        let Some((frozen, top)) = scene_frozen(seed, &options)? else {
            continue;
        };
        idle += 1;
        if frozen > 0 {
            scenes.push(seed);
            units += frozen;
            longest = longest.max(top);
        }
    }
    Ok((idle, scenes, units, longest))
}

/// B-400's reproduction, measured once for the evidence (plan Amendment 24, WP-C8c): the first
/// 200 idle `enemy-press` development scenes (the row's set) under `Horizon` and `Cleanroom`.
/// About ten minutes in release, so it is run by WP-C8c's measurement, not by the gate.
#[test]
#[ignore = "WP-C8c measurement (about ten minutes in release); the gate runs the scenes test below"]
fn frozen_chases_in_the_first_200_idle_enemy_press_scenes() -> TestResult {
    for pipeline in [MovementPipeline::Horizon, MovementPipeline::Cleanroom] {
        let (idle, scenes, units, longest) = frozen_chases(pipeline, 1..=2000, 200)?;
        eprintln!(
            "{pipeline:?}: {idle} idle scenes, {units} frozen chases in {} scenes {scenes:?}, \
             longest {longest} ticks",
            scenes.len()
        );
    }
    Ok(())
}
