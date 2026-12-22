//! # Integration Test: Columns Round Open Corners With a Wider Margin (Rule `D-H8`, B-300)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 20 (§24), rule `D-H8`: under
//! the `Horizon` pipeline a route rounds each corner with open space on its far side at
//! `r + m`, `m` up to the catalog's `open_corner_margin_permille` of the body's radius, instead of
//! `r + CORNER_SAFETY_MARGIN` (about 0.05). §24.9 tests 10 to 12 live here:
//!
//! - **Test 10 (S-H7):** under `Solver` the field changes nothing: a scene with an open corner
//!   plays bit for bit as with the field at 0.
//! - **Test 11, restated in `WP57`:** a column of eight attack-movers rounds a plateau corner in
//!   open ground; every waypoint a walking member's route holds within two cells of the corner
//!   lies at least `t + t / 2` from it (`t` the terrain radius: `D-H8`'s full margin), and no
//!   body touches the cliff. On the uniform margin the waypoints lie `t + CORNER_SAFETY_MARGIN`
//!   off. §24.9 registered a body clause instead (no body nearer the cliff than
//!   `CORNER_SAFETY_MARGIN`), which the build found the rule cannot give: each body advances past
//!   the arc's first waypoint and steps along the chord to the next, cutting the widened arc to
//!   0.0003–0.05 of the cliff on both arms (the own-step corner chord, §24.12's out-of-scope
//!   cause, left to its own amendment).
//! - **Test 12 (N1):** the same column through a one-file gap (`c < 4r + 0.1`) plays bit for bit
//!   as with the field at 0: the rule leaves passages too narrow for two files alone.
//!
//! # Invariants
//! - No unit is named: the walker is the armed mobile ground archetype of the shipped catalog
//!   with the smallest terrain radius (lowest identity on a tie), found by its properties (C5).
//! - The shipped `movement_rules.ron` is the one under test (it sets the rule); the uniform arm
//!   is the same catalog with `open_corner_margin_permille` set to 0.
//! - Fixed-point throughout; clearances are compared as `SimScalar`.

use sim_core::catalog::{ContactRules, MovementPipeline};
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, PathRequestWithVision};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The column's owner.
const BLUE: PlayerId = PlayerId(0);

/// Bodies in the column.
const COLUMN: u32 = 8;

/// Ticks each scene is played: long enough for the whole column to pass its corner or gap.
const TICKS: u32 = 400;

/// The contact rule's rounding allowance (`WALL_CONTACT_TOLERANCE`, 2⁻²⁰ world units): a body
/// nearer a wall than its terrain radius plus this touches it.
const TOUCH: SimScalar = SimScalar::from_raw(1 << 12);

/// A point in world units.
fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

/// A 48 × 48 map at cliff level 0 whose cells with both coordinates at or above 24 stand one
/// level up, with no ramp: the plateau's corner `(24, 24)` faces open low ground on two sides.
fn plateau_corner_map() -> Result<GameMap, sim_map::MapError> {
    let mut map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    for y in 24..48 {
        for x in 24..48 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    Ok(map)
}

/// A 48 × 48 flat map split by a one-cell wall along `y = 24` with a one-cell gap at `x = 24`:
/// each jamb sees the other one cell across, `c = 1 < 4r + 0.1` for every shipped ground body.
fn one_file_gap_map() -> Result<GameMap, sim_map::MapError> {
    let mut map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    for x in (0..48).filter(|&x| x != 24) {
        map.cell_mut(x, 24)?.flags = CellFlags::empty();
    }
    Ok(map)
}

/// The armed mobile ground archetype with the smallest terrain radius (lowest identity on a tie).
fn walker(world: &SimWorld) -> TestResult<UnitArchetype> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.weapon_against(MoverType::Ground, None).is_some()
        })
        .min_by_key(|a| (a.default_locomotion.terrain_radius, a.unit_type_id))
        .cloned()
        .ok_or("an armed mobile ground archetype")?)
}

/// The world on `map` with the shipped catalogs, its contact rules changed by `adjust`.
fn world_with(
    map: GameMap,
    adjust: impl FnOnce(ContactRules) -> ContactRules,
) -> TestResult<SimWorld> {
    let mut world = sim_fixtures::horizon_world(map, 0xD_0008);
    let rules = world.catalog.movement_rules();
    let contact = adjust(rules.contact());
    world
        .catalog
        .set_movement_rules(rules.with_contact(contact)?);
    Ok(world)
}

/// Spawns the column in a row along `y = row`, one cell apart from `x = first` towards larger
/// `x`, and orders it to attack-move to `goal`. Returns the column's members.
fn column(
    world: &mut SimWorld,
    (first, row): (i32, i32),
    goal: SimVec2,
) -> TestResult<Vec<EntityId>> {
    let kind = walker(world)?.unit_type_id;
    let mut members = Vec::new();
    for i in 0..COLUMN {
        let x = SimScalar::from_i32(first) + SimScalar::from_i32(i32::try_from(i)?);
        let position = SimVec2::new(x, SimScalar::from_i32(row) + SimScalar::HALF);
        members.push(world.spawn_unit(kind, BLUE, position)?);
    }
    world.step(&TickBundle {
        tick: Tick(0),
        commands: vec![PlayerCommand {
            player_id: BLUE,
            entities: members.clone(),
            order: UnitOrder::AttackMove { target: goal },
            queue: false,
        }],
        state_checksum: None,
    });
    Ok(members)
}

/// Plays `ticks` more ticks with no commands, giving `watch` the world after each.
fn play(
    world: &mut SimWorld,
    ticks: u32,
    mut watch: impl FnMut(&mut SimWorld) -> TestResult,
) -> TestResult {
    for tick in 1..=ticks {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        watch(world)?;
    }
    Ok(())
}

/// The members' positions, in order.
fn positions(world: &SimWorld, members: &[EntityId]) -> TestResult<Vec<SimVec2>> {
    members
        .iter()
        .map(|id| {
            world
                .entities
                .get(id)
                .map(|e| e.position)
                .ok_or_else(|| format!("{id:?} is gone").into())
        })
        .collect()
}

/// The positions of the column after every tick of a scene on `map` from `start` to `goal`,
/// under the contact rules `adjust` makes of the shipped ones, and the world's final checksum.
fn trajectory(
    map: GameMap,
    (start, goal): ((i32, i32), SimVec2),
    adjust: impl FnOnce(ContactRules) -> ContactRules,
) -> TestResult<(Vec<Vec<SimVec2>>, u64)> {
    let mut world = world_with(map, adjust)?;
    let members = column(&mut world, start, goal)?;
    let mut ticks = Vec::new();
    play(&mut world, TICKS, |world| {
        ticks.push(positions(world, &members)?);
        Ok(())
    })?;
    Ok((ticks, world.last_checksum()))
}

/// The contact rules with the open-corner margin at 0: the uniform corner margin.
fn uniform(contact: ContactRules) -> ContactRules {
    ContactRules {
        open_corner_margin_permille: 0,
        ..contact
    }
}

/// §24.9 test 11 as restated (module docs): the column's routes round the open plateau corner
/// at `t + t / 2`, and no body touches the cliff there.
#[test]
fn a_column_rounds_an_open_corner_on_the_wider_margin() -> TestResult {
    let mut world = world_with(plateau_corner_map()?, |contact| contact)?;
    let rules = world.catalog.movement_rules().contact();
    assert_eq!(rules.pipeline, MovementPipeline::Horizon);
    assert_eq!(rules.open_corner_margin_permille, 500);
    let members = column(&mut world, (30, 20), at(18, 40))?;
    let corner = at(24, 24);
    let reach = SimScalar::from_i32(2);
    let (mut near_ticks, mut near_waypoints) = (0_u32, 0_u32);
    play(&mut world, TICKS, |world| {
        for id in &members {
            let Some(entity) = world.entities.get(id) else {
                continue;
            };
            let walking = matches!(
                entity.order_queue.front(),
                Some(UnitOrder::AttackMove { .. })
            ) && entity.current_target.is_none();
            if !walking {
                continue;
            }
            let terrain = world
                .catalog
                .get(entity.unit_type_id)?
                .default_locomotion
                .terrain_radius;
            let rounded = terrain + terrain / 2;
            for waypoint in &entity.current_funnel_waypoints {
                let off = waypoint.distance(corner);
                if off <= reach {
                    near_waypoints += 1;
                    assert!(
                        off + TOUCH >= rounded,
                        "{id:?}'s route passes the corner {off} off, under {rounded}"
                    );
                }
            }
            let position = entity.position;
            if position.distance(corner) > reach {
                continue;
            }
            near_ticks += 1;
            let gap = cliff_gap(world, position, terrain);
            assert!(
                gap >= TOUCH,
                "{id:?} touches the cliff at {position:?}: gap {gap}"
            );
        }
        Ok(())
    })?;
    assert!(
        near_ticks >= COLUMN,
        "the column never passed the corner ({near_ticks} unit-ticks)"
    );
    assert!(
        near_waypoints >= COLUMN,
        "no route rounded the corner ({near_waypoints} waypoints)"
    );
    Ok(())
}

/// The distance from a body of terrain radius `terrain` at `position` to the nearest wall, less
/// that radius (world units); a wall farther than a cell beyond the body reads as a cell.
fn cliff_gap(world: &mut SimWorld, position: SimVec2, terrain: SimScalar) -> SimScalar {
    let probe = terrain + SimScalar::ONE;
    let request = PathRequestWithVision {
        start: position,
        goal: position,
        radius: probe,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: sim_map::TerrainClass::GROUND,
    };
    let clearance = world
        .pathfinder
        .wall_contact(&world.map, &request, position)
        .map_or(probe, |contact| {
            SimScalar::from_raw(
                i64::try_from(contact.distance_sq.max(0).isqrt()).unwrap_or(i64::MAX),
            )
        });
    clearance - terrain
}

/// §24.9 test 12 (N1): the column through a one-file gap plays bit for bit as with the rule off.
#[test]
fn a_column_through_a_one_file_gap_is_routed_as_today() -> TestResult {
    let scene = ((20, 18), at(28, 32));
    let open = trajectory(one_file_gap_map()?, scene, |contact| contact)?;
    let base = trajectory(one_file_gap_map()?, scene, uniform)?;
    let last = open.0.last().ok_or("no tick played")?;
    assert!(
        last.iter().all(|p| p.y > SimScalar::from_i32(25)),
        "the column did not pass the gap: {last:?}"
    );
    assert_eq!(open, base);
    Ok(())
}

/// §24.9 test 10 (S-H7): under the `Solver` pipeline the field is not honoured: the open-corner
/// scene plays bit for bit with the field set and at 0.
#[test]
fn the_solver_pipeline_ignores_the_open_corner_margin() -> TestResult {
    let scene = ((30, 20), at(18, 40));
    let solver = |contact: ContactRules| ContactRules {
        pipeline: MovementPipeline::Solver,
        ..contact
    };
    let with_field = trajectory(plateau_corner_map()?, scene, solver)?;
    let without = trajectory(plateau_corner_map()?, scene, |contact| {
        uniform(solver(contact))
    })?;
    assert_eq!(with_field, without);
    // The scene does round an open corner: under Horizon the field moves the column.
    let horizon = trajectory(plateau_corner_map()?, scene, |contact| contact)?;
    let horizon_uniform = trajectory(plateau_corner_map()?, scene, uniform)?;
    assert_ne!(horizon, horizon_uniform);
    Ok(())
}
