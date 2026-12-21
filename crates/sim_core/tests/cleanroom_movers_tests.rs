//! Air and cliff-crossing movers under `Cleanroom` (plan `2026-12-20-cleanroom-movement`
//! WP-C6b, Amendment 18 (e) and (f)).
//!
//! # Responsibility
//! Plays each scene of the `movers` set (`sim_fixtures::harness::cleanroom::movers`) under the
//! clean-room pipeline and asserts its firm rules:
//! - `m_air_wall`: every flyer arrives across a full-height wall and a two-level cliff band, on
//!   a path at most 1.02 times its straight distance, and never touches a wall (it has none);
//! - `m_air_headon`, `m_air_anchor`: flyers pass through each other (owner answer Q0267: a
//!   moving flyer has no contact rules, so the surround family's overlap caps no longer apply to
//!   the air layer), every head-on flyer arrives, and no anchored attacker is pushed out of range;
//! - `m_air_over_crowd`: every ground unit's trajectory is bit for bit the one it has with the
//!   flyers removed (the layers are independent, S-C8);
//! - `m_strafe`: strafing flyers keep flying passes through their target and never stand (they
//!   overlap freely while they fly, Q0267);
//! - `m_walk_cliff`: walkers climb the one-level cliff straight, ground units take the ramp,
//!   nobody changes level by two at once, and no body enters its own step class's walls by
//!   more than 0.025;
//! - `m_jump_canyon`: every jumper arrives (the first along row 26, past a convex corner whose
//!   straight landing is refused: B-426), its landings keep the landing rules, and it jumps as
//!   often as under `Horizon`;
//! - every stance of the shipped catalog stands under `Cleanroom` with no clean-room error (no
//!   mover is refused any more).
//!
//! # Invariants
//! - Development scenes with their default spawn seeds only; the pre-registered test seed
//!   9,700,300 is run once by the movement harness, never here.

use sim_core::catalog::{ContactRules, MovementPipeline};
use sim_core::movement::MovementInvariant;
use sim_core::{SimWorld, SimulationDiagnostic};
use sim_fixtures::harness::cleanroom::movers::{AIR_PATH_RATIO, WALK_PATH_RATIO, WALK_WALL_PEN};
use sim_fixtures::harness::cleanroom::run::{run_scene, SceneResult};
use sim_fixtures::harness::cleanroom::scenes::{build, Params};
use sim_fixtures::harness::cleanroom::types::TypeTable;
use sim_fixtures::harness::RunOptions;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{PlayerId, SimScalar, SimVec2, Tick, TickBundle};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// Plays the `movers` scene `name` with `params` under `pipeline`.
fn play(
    name: &str,
    params: &Params,
    pipeline: MovementPipeline,
) -> Result<SceneResult, Box<dyn Error>> {
    let types = TypeTable::load()?;
    let scene = build(name, params, &types)?;
    Ok(run_scene(&scene, &RunOptions::with_pipeline(pipeline)?)?)
}

fn cleanroom(name: &str) -> Result<SceneResult, Box<dyn Error>> {
    play(name, &Params::none(), MovementPipeline::Cleanroom)
}

/// Whether the `a/b` column `key` has `a == b`.
fn all(result: &SceneResult, key: &str) -> bool {
    result
        .text(key)
        .and_then(|t| t.split_once('/'))
        .is_some_and(|(a, b)| a == b)
}

/// The firm rules of every scene (S-C6, M-7): no anchored attacker pushed out of range, no
/// holder moved.
fn assert_firm(result: &SceneResult) {
    assert_eq!(result.row.pushed_out, 0, "{}", result.line());
    assert!(result.row.still_hold == 0.0, "{}", result.line());
}

#[test]
fn m1_flyers_ignore_walls_and_cliffs() -> TestResult {
    let r = cleanroom("m_air_wall")?;
    assert!(!r.timed_out && all(&r, "arrived"), "{}", r.line());
    assert!(
        r.check("pathMax").is_some_and(|p| p <= AIR_PATH_RATIO),
        "{}",
        r.line()
    );
    assert!(r.row.wall_pen <= 0.0, "{}", r.line());
    assert_firm(&r);
    Ok(())
}

#[test]
fn m2_flyers_pass_through_each_other_and_keep_the_firm_rules() -> TestResult {
    // Owner answer Q0267 replaced the air layer's overlap caps (plan Amendment 18, M-2): moving
    // flyers overlap freely, so `max_ov` and `enemy_ov` are no bar here; the contact unit and
    // property tests pin the spread of idle flyers.
    let headon = cleanroom("m_air_headon")?;
    assert!(
        !headon.timed_out && all(&headon, "arrived"),
        "{}",
        headon.line()
    );
    assert_firm(&headon);
    let anchor = cleanroom("m_air_anchor")?;
    assert!(!anchor.timed_out, "{}", anchor.line());
    assert_firm(&anchor);
    Ok(())
}

#[test]
fn m4_ground_trajectories_do_not_see_the_flyers() -> TestResult {
    let with = cleanroom("m_air_over_crowd")?;
    let without = play(
        "m_air_over_crowd",
        &Params::none().flag("flyers", false),
        MovementPipeline::Cleanroom,
    )?;
    let digest = with.text("groundDigest");
    assert!(digest.is_some());
    assert_eq!(digest, without.text("groundDigest"));
    assert!(all(&with, "arrived"), "{}", with.line());
    assert_firm(&with);
    Ok(())
}

#[test]
fn strafing_flyers_keep_making_passes() -> TestResult {
    let r = cleanroom("m_strafe")?;
    assert!(!r.timed_out, "{}", r.line());
    assert!(
        r.check("passesMin").is_some_and(|p| p >= 3.0),
        "{}",
        r.line()
    );
    assert_firm(&r);
    Ok(())
}

#[test]
fn m5_walkers_climb_and_ground_units_take_the_ramp() -> TestResult {
    let r = cleanroom("m_walk_cliff")?;
    assert!(!r.timed_out && all(&r, "arrived"), "{}", r.line());
    assert!(
        r.check("pathMax").is_some_and(|p| p <= WALK_PATH_RATIO),
        "{}",
        r.line()
    );
    assert!(all(&r, "rampTaken"), "{}", r.line());
    assert_eq!(r.check("bigSteps"), Some(0.0), "{}", r.line());
    assert!(r.row.wall_pen <= WALK_WALL_PEN, "{}", r.line());
    assert_firm(&r);
    Ok(())
}

#[test]
fn m6_jumpers_cross_the_canyon_as_horizon_does() -> TestResult {
    let r = cleanroom("m_jump_canyon")?;
    let horizon = play("m_jump_canyon", &Params::none(), MovementPipeline::Horizon)?;
    assert!(!r.timed_out && all(&r, "arrived"), "{}", r.line());
    assert_eq!(r.check("badLandings"), Some(0.0), "{}", r.line());
    assert!(r.check("jumps").is_some_and(|j| j > 0.0), "{}", r.line());
    assert_eq!(
        r.check("jumps"),
        horizon.check("jumps"),
        "{}",
        horizon.line()
    );
    assert_firm(&r);
    Ok(())
}

/// Every clean-room error a world reported since the last drain.
fn cleanroom_errors(world: &mut SimWorld) -> Vec<String> {
    world
        .drain_diagnostics()
        .filter_map(|d| match d {
            SimulationDiagnostic::MovementInvariant {
                source: MovementInvariant::Cleanroom(error),
                ..
            } => Some(error.to_string()),
            _ => None,
        })
        .collect()
}

/// Plan Amendment 18 (e): every stance of the shipped catalog, flyers and cliff movers included,
/// stands under `Cleanroom` without a clean-room error (no `Unsupported` mover is left). The
/// stances are set directly, without orders, so only the mover is exercised.
#[test]
fn every_shipped_stance_resolves_under_cleanroom() -> TestResult {
    let map = GameMap::new(96, 96, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0xC6B0);
    let rules = world.catalog.movement_rules();
    world
        .catalog
        .set_movement_rules(rules.with_contact(ContactRules {
            pipeline: MovementPipeline::Cleanroom,
            ..rules.contact()
        })?);
    let stances: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|a| a.default_locomotion.max_speed > SimScalar::ZERO)
        .flat_map(|a| {
            std::iter::once((a.unit_type_id, None)).chain(
                a.modes
                    .iter()
                    .map(move |m| (a.unit_type_id, Some(m.mode_name.clone()))),
            )
        })
        .collect();
    assert!(stances.len() > 10);
    for (index, (kind, mode)) in stances.into_iter().enumerate() {
        let i = i32::try_from(index)?;
        let at = SimVec2::new(
            SimScalar::from_i32(4 + 4 * (i % 22)),
            SimScalar::from_i32(4 + 4 * (i / 22)),
        );
        let id = world.spawn_unit(kind, PlayerId(0), at)?;
        if let Some(entity) = world.entities.get_mut(&id) {
            entity.active_mode = mode;
        }
    }
    for tick in 0..3 {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        assert_eq!(
            cleanroom_errors(&mut world),
            Vec::<String>::new(),
            "tick {tick}"
        );
    }
    Ok(())
}
