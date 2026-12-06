//! # Integration Test: A Co-Walker Beside a Straight Wall Takes the Correction (Rule `D-H9`, B-300)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 25 (§29.5), rule `D-H9`: under
//! the `Horizon` pipeline, when two walking friends that co-move overlap beside a straight wall
//! face the wall-side body walks along, with room for another body on its open side, the part of
//! the wall-side body's correction that points into the face goes to its partner instead. §29.8
//! tests 4 and 7 live here:
//!
//! - **Test 7:** a column of eight armed ground walkers, two files wide, climbs a ramp four cells
//!   wide and turns north round its top corner, so its route's leg runs along the ramp's north
//!   side wall (a straight face): no walking body that touches a face its leg runs along is moved
//!   into that face by the contact phase. Without the rule the same scene has 24 such presses
//!   (the tests' red run); the scene is battle 40's terrain with the goal on the plateau north of
//!   the ramp.
//! - **Test 4 (must stay green, §23.6's failures):** the harness's `hallway` scene of seed 2 (a
//!   lone walker meets a file of six in a two-diameter corridor) and `gap` scene of seed 70
//!   (walkers beside the gap's wall face reach the opening): every walker arrives. Both are out
//!   of the rule's scope by its room test, the places that stopped rule `D-H7x` (§23.6).
//!
//! # Invariants
//! - No unit is named: the walker is the armed mobile ground archetype of the shipped catalog
//!   with the smallest terrain radius (lowest identity on a tie), found by its properties (C5).
//! - The contact phase's displacement of a body is its tick's displacement less its own step
//!   (`Entity::own_velocity`, written by the movement phase, so pushes never count).
//! - Fixed-point throughout; a face is the exact test of §29.5 item 2.

use sim_core::catalog::MovementPipeline;
use sim_core::{SimWorld, UnitArchetype};
use sim_fixtures::harness::corpus::generate;
use sim_fixtures::harness::{run_scenario, Family, RunOptions};
use sim_map::{CliffLevel, GameMap, MapCell, PathRequestWithVision, RampDir};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The column's owner.
const BLUE: PlayerId = PlayerId(0);

/// Bodies in the column: two files of four.
const COLUMN: u32 = 8;

/// Ticks the ramp scene is played: long enough for the whole column to climb and turn.
const TICKS: u32 = 300;

/// The contact rule's rounding allowance (`WALL_CONTACT_TOLERANCE`, 2⁻²⁰ world units): a body
/// nearer a wall than its terrain radius plus this touches it, and a displacement into a wall
/// smaller than this is rounding.
const TOUCH: SimScalar = SimScalar::from_raw(1 << 12);

/// A point in world units from tenths.
fn tenths(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_i32(x) / SimScalar::from_i32(10),
        SimScalar::from_i32(y) / SimScalar::from_i32(10),
    )
}

/// Battle 40's terrain (`matchup_matrix.ron`): a 96 × 96 map at cliff level 0 whose cells with
/// `x >= 47` stand one level up, and a ramp four cells wide (`y` 43 to 46) of three cells
/// (`x` 44 to 46) ascending east onto it. The ramp's sides `y = 43` and `y = 47` are straight
/// walls; a route north over the ramp rounds the north wall's end `(47, 47)` and runs along it.
fn ramp_map() -> Result<GameMap, sim_map::MapError> {
    let mut map = GameMap::new(96, 96, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..96 {
        for x in 47..96 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    for y in 43..47 {
        for x in 44..47 {
            map.cell_mut(x, y)?.ramp = Some(RampDir::East);
        }
    }
    Ok(map)
}

/// The armed mobile ground archetype with the smallest terrain radius (lowest identity on a tie).
fn walker(world: &SimWorld) -> TestResult<UnitArchetype> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            a.mover_type == MoverType::Ground
                && a.max_speed > SimScalar::ZERO
                && a.weapon_against(MoverType::Ground, None).is_some()
        })
        .min_by_key(|a| (a.terrain_radius, a.unit_type_id))
        .cloned()
        .ok_or("an armed mobile ground archetype")?)
}

/// Spawns the column in two files along `y` 44.5 and 45.6, 1.1 apart towards smaller `x` from
/// `x = 38`, and orders it to attack-move to `goal`. Returns the column's members.
fn column(world: &mut SimWorld, goal: SimVec2) -> TestResult<Vec<EntityId>> {
    let kind = walker(world)?.unit_type_id;
    let mut members = Vec::new();
    for i in 0..COLUMN {
        let (rank, file) = (i32::try_from(i / 2)?, i32::try_from(i % 2)?);
        let position = tenths(380 - 11 * rank, 445 + 11 * file);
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

/// The nearest wall to a body of terrain radius `terrain` at `position` within a cell beyond
/// it, when the body touches it at a face: its open-side unit normal. `None` when the body does
/// not touch a wall, or touches it at an edge's end.
fn touched_face(world: &mut SimWorld, position: SimVec2, terrain: SimScalar) -> Option<SimVec2> {
    let probe = terrain + SimScalar::ONE;
    let request = PathRequestWithVision {
        start: position,
        goal: position,
        radius: probe,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
    };
    let contact = world
        .pathfinder
        .wall_contact(&world.map, &request, position)?;
    let clearance =
        SimScalar::from_raw(i64::try_from(contact.distance_sq.max(0).isqrt()).ok()?);
    if clearance - terrain >= TOUCH {
        return None;
    }
    let away = position - contact.point;
    let normal = contact.normal;
    let lateral = away.x * normal.y - away.y * normal.x;
    (lateral.abs() <= TOUCH && away.dot(normal) >= SimScalar::ZERO).then_some(normal)
}

/// Contact-phase presses of the scene: unit-ticks at which a walking member (attack-moving with
/// no target) touches a face its route's next leg runs along (`(w0 − p)·n ≥ 0`) and the contact
/// phase moved it into that face by more than [`TOUCH`]; and the members that reached the
/// plateau north of the ramp (`x > 47`, `y > 47`).
fn ramp_presses() -> TestResult<(u32, u32)> {
    let mut world = sim_fixtures::world(ramp_map()?, 0xD_0009);
    assert_eq!(
        world.catalog.movement_rules().contact().pipeline,
        MovementPipeline::Horizon
    );
    let members = column(&mut world, tenths(560, 700))?;
    let mut presses = 0_u32;
    for tick in 1..=TICKS {
        let starts: Vec<Option<SimVec2>> = members
            .iter()
            .map(|id| world.entities.get(id).map(|e| e.position))
            .collect();
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        for (id, start) in members.iter().zip(starts) {
            let Some(entity) = world.entities.get(id) else {
                continue;
            };
            let walking = matches!(
                entity.order_queue.front(),
                Some(UnitOrder::AttackMove { .. })
            ) && entity.current_target.is_none();
            let (Some(start), Some(&next), true) =
                (start, entity.current_funnel_waypoints.first(), walking)
            else {
                continue;
            };
            let (position, own) = (entity.position, entity.own_velocity);
            let terrain = world.catalog.get(entity.unit_type_id)?.terrain_radius;
            let Some(face) = touched_face(&mut world, position, terrain) else {
                continue;
            };
            if (next - position).dot(face) < SimScalar::ZERO {
                continue;
            }
            let contact_phase = position - start - own;
            if contact_phase.dot(face) < -TOUCH {
                presses += 1;
            }
        }
    }
    let north = SimScalar::from_i32(47);
    let arrived = members
        .iter()
        .filter_map(|id| world.entities.get(id))
        .filter(|e| e.position.x > north && e.position.y > north)
        .count();
    Ok((presses, u32::try_from(arrived)?))
}

/// §29.8 test 7: the column climbing the ramp and turning along the plateau's edge is never
/// pressed by the contact phase into a face its leg runs along.
#[test]
fn a_column_beside_a_straight_wall_is_not_pressed_into_it() -> TestResult {
    let (presses, arrived) = ramp_presses()?;
    assert_eq!(arrived, COLUMN, "the column did not climb and turn");
    assert_eq!(presses, 0, "{presses} contact-phase presses into a face");
    Ok(())
}

/// §29.8 test 4: §23.6's `hallway` seed 2 and `gap` seed 70 scenes, outside the rule's scope by
/// its room test, still bring every walker home.
#[test]
fn the_hallway_and_gap_scenes_of_d_h7x_still_arrive() -> TestResult {
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon)?;
    for (family, seed) in [(Family::Hallway, 2), (Family::Gap, 70)] {
        let scenario = generate(family, seed, false);
        let row = run_scenario(&scenario, &options)?;
        assert_eq!(
            (row.done, row.giveups, row.deadlocked),
            (row.expected, 0, 0),
            "{family:?} seed {seed}: {row:?}"
        );
    }
    Ok(())
}
