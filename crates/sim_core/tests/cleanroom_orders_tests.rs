//! Orders under the clean-room pipeline that WP-C6 adds (plan `2026-12-20-cleanroom-movement`
//! §8.3, Amendments 11 (b) item 5, (c) and 13): Follow, and Patrol as alternating group moves.
//!
//! # Responsibility
//! Pins, through the public world API under `MovementPipeline::Cleanroom`, the rules of the Rust
//! follow order (plan `2026-11-26-follow-order` D-3 to D-5) as the clean-room tick applies them:
//! a follower walks to its target, rests on touch, stays at rest while the target stands within
//! the slop of where it stood, walks again once the target moves on, rests behind a follower
//! already resting on the same target, ends when the target is gone, and ends at rest when an
//! order waits behind it. Patrol, which the simulation has no order for, is the prototype's
//! alternating group move orders, played through the harness's `p2_patrol` cases.
//!
//! # How it fits
//! The harness families (`p23` set) measure the same scenes against the bars of Amendment 13;
//! this file checks the rules one by one. Test code names no unit: archetypes are chosen from the
//! loaded catalog by their data (charter §3.3).
//!
//! # Invariants
//! - Orders go through `PlayerCommand` only.

use sim_core::catalog::{ContactRules, MovementPipeline};
use sim_core::movement::cleanroom::CleanroomError;
use sim_core::movement::MovementInvariant;
use sim_core::{SimWorld, SimulationDiagnostic, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FollowKind, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

/// The ground archetype with instant acceleration that walks at least 0.1 per tick, with the
/// smallest collision radius (lowest identity on a tie).
fn walker(world: &SimWorld) -> TestResult<UnitArchetype> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed >= SimScalar::from_num(0.1)
                && a.default_locomotion.acceleration >= a.default_locomotion.max_speed
        })
        .min_by_key(|a| (a.collision_radius, a.unit_type_id))
        .cloned()
        .ok_or("a mobile ground archetype")?)
}

/// A flat 48 × 48 world under `Cleanroom` with a lead and `followers` walkers of player 0.
fn world(followers: usize) -> TestResult<(SimWorld, EntityId, Vec<EntityId>)> {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0xC1EA_2016);
    let rules = world.catalog.movement_rules();
    world
        .catalog
        .set_movement_rules(rules.with_contact(ContactRules {
            pipeline: MovementPipeline::Cleanroom,
            ..rules.contact()
        })?);
    let kind = walker(&world)?.unit_type_id;
    let lead = world.spawn_unit(kind, PlayerId(0), at(24, 24))?;
    let mut ids = Vec::new();
    for i in 0..followers {
        let row = i32::try_from(i)?;
        ids.push(world.spawn_unit(kind, PlayerId(0), at(8, 20 + 2 * row))?);
    }
    Ok((world, lead, ids))
}

fn step(world: &mut SimWorld, tick: u32, commands: Vec<PlayerCommand>) -> TestResult {
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
    let errors: Vec<CleanroomError> = world
        .diagnostics()
        .iter()
        .filter_map(|d| match d {
            SimulationDiagnostic::MovementInvariant {
                source: MovementInvariant::Cleanroom(error),
                ..
            } => Some(error.clone()),
            _ => None,
        })
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("tick {tick}: {errors:?}").into())
    }
}

fn order(ids: &[EntityId], order: UnitOrder, queue: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: ids.to_vec(),
        order,
        queue,
    }
}

fn follow(target: EntityId) -> UnitOrder {
    UnitOrder::Follow {
        target,
        kind: FollowKind::Move,
    }
}

fn resting(world: &SimWorld, id: EntityId) -> bool {
    world.entities.get(&id).is_some_and(|e| {
        matches!(e.order_queue.front(), Some(UnitOrder::Follow { .. }))
            && e.movement.follow_rest.is_some()
    })
}

/// Rest on touch, rest behind a resting follower, keep the rest while the target stands, walk
/// again once it moves on, and rest by it again.
#[test]
fn followers_rest_by_their_target_and_walk_again_when_it_moves_on() -> TestResult {
    let (mut world, lead, followers) = world(4)?;
    let mut t = 0;
    step(&mut world, t, vec![order(&followers, follow(lead), false)])?;
    while !followers.iter().all(|&f| resting(&world, f)) {
        t += 1;
        assert!(t < 400, "every follower comes to rest");
        step(&mut world, t, Vec::new())?;
    }
    // At least one rests by another follower rather than by the lead itself.
    let touch = |id: EntityId| -> TestResult<bool> {
        let entity = world.entities.get(&id).ok_or("alive")?;
        let target = world.entities.get(&lead).ok_or("alive")?;
        let radius = world.catalog.get(entity.unit_type_id)?.collision_radius;
        Ok((entity.position - target.position).length()
            <= radius + radius + SimScalar::from_num(0.2))
    };
    let mut by_lead = 0;
    for &f in &followers {
        if touch(f)? {
            by_lead += 1;
        }
    }
    assert!(by_lead >= 1 && by_lead < followers.len(), "{by_lead}");
    // The lead stands: the rest holds.
    let rested: Vec<SimVec2> = followers
        .iter()
        .map(|f| world.entities.get(f).map_or(SimVec2::ZERO, |e| e.position))
        .collect();
    for _ in 0..20 {
        t += 1;
        step(&mut world, t, Vec::new())?;
    }
    for (f, before) in followers.iter().zip(&rested) {
        assert!(resting(&world, *f));
        // Contact still settles its last rounding.
        let moved = (world.entities.get(f).ok_or("alive")?.position - *before).length();
        assert!(moved < SimScalar::from_num(0.001), "{f:?} moved {moved:?}");
    }
    // The lead walks on: every follower walks again and rests by it at its new place.
    t += 1;
    step(
        &mut world,
        t,
        vec![order(
            &[lead],
            UnitOrder::Move { target: at(38, 34) },
            false,
        )],
    )?;
    let mut resumed = false;
    for _ in 0..600 {
        t += 1;
        step(&mut world, t, Vec::new())?;
        resumed |= followers.iter().all(|&f| !resting(&world, f));
        let lead_stands = world
            .entities
            .get(&lead)
            .is_some_and(|e| e.order_queue.is_empty());
        if resumed && lead_stands && followers.iter().all(|&f| resting(&world, f)) {
            break;
        }
    }
    assert!(resumed, "every follower walked again");
    for &f in &followers {
        assert!(resting(&world, f), "{f:?} rests again");
        let entity = world.entities.get(&f).ok_or("alive")?;
        assert!((entity.position - at(38, 34)).length() < SimScalar::from_i32(4));
    }
    Ok(())
}

/// D-5: a follow ends when its target is gone, and ends at rest when an order waits behind it.
#[test]
fn a_follow_ends_with_its_target_or_at_rest_before_a_queued_order() -> TestResult {
    let (mut world, lead, followers) = world(2)?;
    let (queued, plain) = (followers[0], followers[1]);
    step(
        &mut world,
        0,
        vec![
            order(&[queued], follow(lead), false),
            order(&[queued], UnitOrder::Move { target: at(8, 40) }, true),
            order(&[plain], follow(lead), false),
        ],
    )?;
    let mut t = 0;
    loop {
        t += 1;
        assert!(t < 400, "the queued follower reaches the lead");
        step(&mut world, t, Vec::new())?;
        let front = world
            .entities
            .get(&queued)
            .and_then(|e| e.order_queue.front().cloned());
        if matches!(front, Some(UnitOrder::Move { .. })) {
            break;
        }
    }
    assert!(
        resting(&world, plain)
            || !world
                .entities
                .get(&plain)
                .is_some_and(|e| e.order_queue.is_empty())
    );
    world.entities.remove(&lead);
    for _ in 0..3 {
        t += 1;
        step(&mut world, t, Vec::new())?;
    }
    let entity = world.entities.get(&plain).ok_or("alive")?;
    assert!(
        entity.order_queue.is_empty(),
        "the follow ended with its target"
    );
    assert_eq!(entity.movement.follow_rest, None);
    Ok(())
}

/// W-7 (Amendment 13 (a)): the prototype's Follow and Patrol cases complete under `Cleanroom`.
#[test]
fn the_prototype_follow_and_patrol_cases_complete() -> TestResult {
    use sim_fixtures::harness::cleanroom::{run, run_set, sets};
    let options = sim_fixtures::harness::RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let cases: Vec<_> = sets::p23()
        .into_iter()
        .filter(|(name, p)| {
            (*name == "p2_follow" || *name == "p2_patrol") && !p.to_json().contains("worker")
        })
        .collect();
    assert_eq!(cases.len(), 6);
    for result in run_set(&cases, 2, &options)? {
        assert!(run::complete(&result), "{} {}", result.name, result.line());
    }
    Ok(())
}
