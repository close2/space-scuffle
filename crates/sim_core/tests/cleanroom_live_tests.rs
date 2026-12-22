//! World-level property tests of the clean-room pipeline with every layer live (plan
//! `2026-12-20-cleanroom-movement` §4.2 item 5 and §8.2; deferred to WP-C5b by Amendment 10,
//! A10-10).
//!
//! # Responsibility
//! - **T-F5 live**: a unit started at every 1/64 offset of a quarter-unit square in front of a
//!   concave corner (where the wall-distance gradient vanishes) is driven into the corner by its
//!   own order and by four friends ordered there behind it. Steering, contact and the clamp all
//!   run; at no tick does any unit penetrate terrain by more than 1/64 world unit, and no scene
//!   ends in a clean-room diagnostic. `sim_map`'s `fields_tests.rs` checks the clamp's
//!   projection alone on 16,641 positions; this is the same corner with the whole tick.
//! - **Processing-order rotation**: a choke scene of the development set played with the
//!   world's movement order rotated ([`sim_core::SimWorld::set_movement_order_rotation`]) plays
//!   identically. The clean-room pipeline visits units in id order and its contact pairs in a
//!   fixed order, so this holds trivially today; the test guards against a future parallel or
//!   rotated visit (§8.2's pair-order permutation at world level; the contact layer's own
//!   permutation test is in `cleanroom_property_tests.rs`).
//! - **Walls follow what stands on the map** (B-446): a building placed in a walking unit's way
//!   holds its body off its outline, and once it is destroyed the unit walks straight over the
//!   ground it stood on.
//! - **A swing is seen**: every shipped unit that strikes an enemy from where it stands shows its
//!   `Attack` clip while its weapon winds up or swings back.
//!
//! # Invariants
//! - No harness seed is played other than the development set's (and the scene seeds of the
//!   generated corner scenes, which draw nothing).

use sim_core::catalog::MovementPipeline;
use sim_core::entity::WeaponPhase;
use sim_core::SimWorld;
use sim_fixtures::harness::cleanroom::run::run_scene;
use sim_fixtures::harness::cleanroom::run_set;
use sim_fixtures::harness::cleanroom::scenes::{
    Command, Params, QuarterRect, Scene, SceneOrder, SceneUnit, Watch, DEFAULT_SIGHT,
};
use sim_fixtures::harness::cleanroom::sets::dev;
use sim_fixtures::harness::RunOptions;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AnimState, EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// Scene positions are in 1/4096 world units.
const Q: i64 = 4096;

/// 1/64 world unit in scene units.
const SIXTY_FOURTH: i64 = Q / 64;

/// The runner's radius (the type fixture's `runner`, 0.375 world units) in scene units.
const RUNNER_RADIUS: i64 = 3 * Q / 8;

/// The concave corner's inner point, world units: walls fill x ≥ 8 (y from 2 to 10) and
/// y ≥ 9 (x from 2 to 9).
const CORNER: (i64, i64) = (8, 9);

/// The corner scene with the cornered unit offset by `(dx, dy)` sixty-fourths from the point a
/// quarter unit outside its touching position on both axes.
fn corner_scene(dx: i64, dy: i64) -> Scene {
    let quarter = |v: i64| v * 4;
    let walls = vec![
        QuarterRect {
            x0: quarter(8),
            y0: quarter(2),
            x1: quarter(9),
            y1: quarter(10),
        },
        QuarterRect {
            x0: quarter(2),
            y0: quarter(9),
            x1: quarter(9),
            y1: quarter(10),
        },
    ];
    let radius = RUNNER_RADIUS;
    let start = |c: i64, d: i64| c * Q - radius - Q / 4 + d * SIXTY_FOURTH;
    let mut units = vec![SceneUnit {
        kind: "runner".to_owned(),
        player: 0,
        at: (start(CORNER.0, dx), start(CORNER.1, dy)),
        life: None,
    }];
    for (x, y) in [(4, 6), (5, 6), (4, 7), (5, 5)] {
        units.push(SceneUnit {
            kind: "runner".to_owned(),
            player: 0,
            at: (x * Q, y * Q),
            life: None,
        });
    }
    let goal = (CORNER.0 * Q, CORNER.1 * Q);
    Scene {
        name: "corner".to_owned(),
        params: Params::none()
            .num("dx", f64::from(i32::try_from(dx).unwrap_or(i32::MAX)))
            .num("dy", f64::from(i32::try_from(dy).unwrap_or(i32::MAX))),
        size: (12, 12),
        walls,
        rocks: Vec::new(),
        structures: Vec::new(),
        sight: DEFAULT_SIGHT,
        units,
        orders: vec![
            SceneOrder {
                after_tick: 0,
                units: vec![0],
                command: Command::Move { to: goal },
            },
            SceneOrder {
                after_tick: 0,
                units: vec![1, 2, 3, 4],
                command: Command::Move { to: goal },
            },
        ],
        max_ticks: 150,
        movers: (0..5).collect(),
        watch: Watch::Arrive {
            units: (0..5).collect(),
            idle_after: 0,
            cross: None,
        },
        wall_face: None,
        levels: Vec::new(),
        ramps: Vec::new(),
        map_file: None,
    }
}

#[test]
fn t_f5_units_pushed_into_a_concave_corner_never_penetrate_terrain() -> TestResult {
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let mut worst: f64 = 0.0;
    for dy in 0..16 {
        for dx in 0..16 {
            let result = run_scene(&corner_scene(dx, dy), &options)?;
            worst = worst.max(result.row.wall_pen);
            assert!(
                result.row.wall_pen <= 1.0 / 64.0 + 1e-9,
                "offset ({dx}, {dy})/64: penetration {}",
                result.row.wall_pen
            );
        }
    }
    println!("T-F5 live: deepest penetration over 256 offsets {worst}");
    Ok(())
}

#[test]
fn a_rotated_processing_order_plays_a_choke_identically() -> TestResult {
    let cases: Vec<_> = dev()
        .into_iter()
        .filter(|(name, _)| *name == "choke")
        .take(1)
        .collect();
    let shipped = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let rotated = RunOptions {
        order_rotation: 7,
        ..shipped
    };
    assert_eq!(run_set(&cases, 1, &shipped)?, run_set(&cases, 1, &rotated)?);
    Ok(())
}

/// Steps `world` until `unit` has no order, at most 400 ticks, calling `seen` with its position
/// after each tick.
fn walk(
    world: &mut SimWorld,
    unit: EntityId,
    target: SimVec2,
    mut seen: impl FnMut(&mut SimWorld, SimVec2) -> TestResult,
) -> TestResult {
    let order = PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: UnitOrder::Move { target },
        queue: false,
    };
    let mut commands = vec![order];
    for _ in 0..400 {
        let tick = Tick(world.current_tick);
        world.step(&TickBundle {
            tick,
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        assert_eq!(world.diagnostics(), []);
        let at = world.entities.get(&unit).ok_or("alive")?.position;
        seen(world, at)?;
        if world.entities[&unit].order_queue.is_empty() {
            assert!(
                (at - target).length() < SimScalar::HALF,
                "it ended at {at:?}"
            );
            return Ok(());
        }
    }
    Err("the walk never ended".into())
}

/// B-446 (module documentation).
#[test]
fn walls_follow_what_is_built_and_destroyed() -> TestResult {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0xB446);
    let walker = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .map(|a| (a.unit_type_id, a.default_locomotion.terrain_radius))
        .ok_or("a walker")?;
    let building = world
        .catalog
        .archetypes()
        .find(|a| a.shape.footprint() == Some((3, 3)))
        .map(|a| a.unit_type_id)
        .ok_or("a 3x3 building")?;
    let (west, east) = (SimVec2::from_i32(6, 16), SimVec2::from_i32(26, 16));
    let unit = world.spawn_unit(walker.0, PlayerId(0), west)?;
    let mut placed = None;
    // The clamp samples a field stored in 1/64 units, blended between lattice points.
    let least = walker.1 - SimScalar::from_raw(1 << 27);
    walk(&mut world, unit, east, |world, at| {
        if placed.is_none() && at.x > SimScalar::from_i32(8) {
            placed = Some(world.spawn_structure(building, PlayerId(0), 14, 14)?);
        }
        if let Some(shape) = placed.and_then(|id| world.map.structures().get(&id)) {
            assert!(
                !shape.capsule_meets(at, at, least),
                "it walked into the building at {at:?}"
            );
        }
        Ok(())
    })?;
    let placed = placed.ok_or("the building was placed")?;
    world.entities.get_mut(&placed).ok_or("it stands")?.hp = SimScalar::ZERO;
    // Out of its sight the player still remembers the building, so the way may start with a bend;
    // it leads over the ground the building stood on all the same.
    let mut crossed = false;
    walk(&mut world, unit, west, |_, at| {
        let on = |v: SimScalar| v > SimScalar::from_i32(14) && v < SimScalar::from_i32(17);
        crossed |= on(at.x) && on(at.y);
        Ok(())
    })?;
    assert!(crossed, "it went round a building that is gone");
    Ok(())
}

/// A swing is seen (module documentation).
#[test]
fn every_unit_shows_its_attack_clip_while_its_weapon_swings() -> TestResult {
    let mut struck = 0;
    let catalogs = sim_fixtures::shipped_catalogs();
    let mobile = |a: &&sim_core::UnitArchetype| {
        a.shape.footprint().is_none() && a.default_locomotion.max_speed > SimScalar::ZERO
    };
    let foe = catalogs
        .units
        .archetypes()
        .filter(mobile)
        .filter(|a| a.default_locomotion.mover_type == MoverType::Ground)
        .max_by_key(|a| a.max_hp)
        .map(|a| a.unit_type_id)
        .ok_or("a ground unit")?;
    for row in catalogs.units.archetypes().filter(mobile) {
        let map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = sim_fixtures::world(map, 0xC11F);
        let unit = world.spawn_unit(row.unit_type_id, PlayerId(0), SimVec2::from_i32(9, 12))?;
        let target = world.spawn_unit(foe, PlayerId(1), SimVec2::from_i32(13, 12))?;
        let held = world.entities.get_mut(&target).ok_or("the target")?;
        held.issue_order(UnitOrder::HoldPosition, false)?;
        let mut swinging = false;
        for _ in 0..60 {
            let tick = Tick(world.current_tick);
            world.step(&TickBundle {
                tick,
                commands: Vec::new(),
                state_checksum: None,
            });
            let Some(entity) = world.entities.get(&unit) else {
                break;
            };
            // The movement phase reads the phase the weapon ended the last tick in.
            if swinging && entity.own_velocity == SimVec2::ZERO {
                assert_eq!(entity.current_anim, AnimState::Attack, "{}", row.slug);
                struck += 1;
            }
            swinging = matches!(
                entity.weapon_phase,
                WeaponPhase::Windup { .. } | WeaponPhase::Backswing { .. }
            );
        }
    }
    assert!(struck > 100, "the units fought: {struck} swinging ticks");
    Ok(())
}
