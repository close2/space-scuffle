//! # Integration Test: disc contact with terrain (plan `2026-11-11-contact-and-missiles` WP3)
//!
//! A ground body's disc never goes deeper into a wall, whether it walks or is pushed (plan D-1);
//! a move that would press it in slides along the wall or round its corner instead (D-2). These
//! tests play `SimWorld::step` on small synthetic maps and on the shipped showcase, and measure
//! each body's depth (`terrain radius − distance to the nearest wall`, `sim_map`'s
//! `Pathfinder::wall_contact` under the physical request) after every tick. The disc against
//! walls is the terrain radius (`UnitArchetype::terrain_radius`, plan `2026-11-18-inner-radius`;
//! the small body's collision radius is 0.375, its terrain radius what the catalog authors):
//! - T-B1: a crowd rounding a corner never presses a body deeper;
//! - T-B2: a hostile push at 45° into a straight wall slides the body along it;
//! - T-B3: a body overlapping a wall walks past the wall's end without being thrown;
//! - T-B4: a body spawned into a wall leaves along its route, and a push does not deepen it;
//! - T-B5: the crowd of bug B-113's trace rounds the showcase map's ramp E corner without wedging;
//! - T-B6: walking a route's legs never needs a projection, on both shipped maps;
//! - T-B9: a body touching a wall's end walks round it without near-stalling (steering's disc
//!   probe and its slide along the wall, risk R-3).
//!
//! Units are picked from the shipped catalog by radius, never by name (charter §3.3).

#![allow(clippy::expect_used, clippy::too_many_lines)]

use sim_core::SimWorld;
use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, MapFile, PathRequest, PathRequestWithVision,
    Pathfinder,
};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};

/// How far a disc may stand inside a wall by rounding, world units. The clean-room pipeline
/// clamps bodies on a wall distance field stored in 1/64 units on a quarter-cell lattice, whose
/// blend between lattice points rounds a convex corner off by at most this much.
const TOLERANCE: f64 = 1.0 / 32.0;

fn s(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(s(x), s(y))
}

/// A flat level-1 map of `size` × `size` with the cells for which `wall` holds made cliffs.
fn walled(size: u32, wall: impl Fn(u32, u32) -> bool) -> GameMap {
    let mut map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(1)))
        .expect("invariant: a valid size");
    for y in 0..size {
        for x in 0..size {
            if wall(x, y) {
                map.cell_mut(x, y).expect("inside").flags = CellFlags::UNPASSABLE_CLIFF;
            }
        }
    }
    map
}

/// Which 0.375 body a test runs: its terrain radius equal to its collision radius (the
/// marine's), or smaller (the workers' 0.3125, plan `2026-11-18-inner-radius`). Every test of
/// the rule runs both (review F-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// Terrain radius equal to the collision radius.
    Equal,
    /// Terrain radius below the collision radius.
    Smaller,
}

/// Both bodies, in the order the tests run them.
const BODIES: [Body; 2] = [Body::Equal, Body::Smaller];

/// A mobile ground archetype of collision radius 0.375 whose terrain radius is equal to it or
/// smaller, as `body` asks, chosen from the shipped catalog by those radii (charter §3.3).
fn small_body(world: &SimWorld, body: Body) -> UnitTypeId {
    world
        .catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.collision_radius == s(0.375)
                && (a.default_locomotion.terrain_radius == a.collision_radius)
                    == (body == Body::Equal)
        })
        .map(|a| a.unit_type_id)
        .expect("invariant: the shipped catalog has both 0.375 ground bodies")
}

fn spawn(world: &mut SimWorld, body: Body, owner: u8, position: SimVec2) -> EntityId {
    let kind = small_body(world, body);
    world
        .spawn_unit(kind, PlayerId(owner), position)
        .expect("invariant: a free spot")
}

fn order(world: &mut SimWorld, owner: u8, entities: Vec<EntityId>, order: UnitOrder) {
    step_with(
        world,
        vec![PlayerCommand {
            player_id: PlayerId(owner),
            entities,
            order,
            queue: false,
        }],
    );
}

fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn step(world: &mut SimWorld) {
    step_with(world, Vec::new());
}

/// The terrain radius of the small body, world units: the radius of its disc against walls
/// (`UnitArchetype::terrain_radius`, plan `2026-11-18-inner-radius`), which the contact rule
/// keeps. The body's collision radius is 0.375; its terrain radius is what the data authors.
fn small_terrain_radius(world: &SimWorld, body: Body) -> f64 {
    let kind = small_body(world, body);
    f64::from(
        world
            .catalog
            .get(kind)
            .expect("registered")
            .default_locomotion
            .terrain_radius
            .to_f32(),
    )
}

/// The depth of `id`'s terrain disc into the walls, in world units.
fn depth(world: &mut SimWorld, id: EntityId) -> f64 {
    let entity = &world.entities[&id];
    let radius = world
        .catalog
        .get(entity.unit_type_id)
        .expect("registered")
        .default_locomotion
        .terrain_radius;
    let p = entity.position;
    let request = PathRequestWithVision {
        start: p,
        goal: p,
        radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: sim_map::TerrainClass::GROUND,
    };
    let distance = world
        .pathfinder
        .wall_contact(&world.map, &request, p)
        .map_or(f64::from(radius.to_f32()), |contact| {
            #[expect(clippy::cast_precision_loss, reason = "a test measure")]
            let squared = contact.distance_sq as f64;
            squared.sqrt() / 4_294_967_296.0
        });
    (f64::from(radius.to_f32()) - distance).max(0.0)
}

/// Steps `ticks` ticks and asserts that on none of them a body of `ids` stands deeper in a wall
/// than at its shallowest before, so the allowance does not add up over the ticks.
fn step_never_deeper(world: &mut SimWorld, ids: &[EntityId], ticks: u32, label: &str) {
    let mut shallowest: Vec<f64> = ids.iter().map(|&id| depth(world, id)).collect();
    for _ in 0..ticks {
        step(world);
        for (index, &id) in ids.iter().enumerate() {
            let now = depth(world, id);
            assert!(
                now <= shallowest[index] + TOLERANCE,
                "{label}: {id:?} went from depth {} to {now} on tick {} at {:?}",
                shallowest[index],
                world.current_tick,
                world.entities[&id].position
            );
            shallowest[index] = shallowest[index].min(now);
        }
    }
}

/// T-B1: eight friends attack-move round the north corner of an L-shaped cliff. On every tick
/// no body's depth rises.
#[test]
fn a_crowd_never_presses_a_body_inside_its_radius_of_a_corner() {
    for body in BODIES {
        a_crowd_never_presses_a_body_inside_its_radius_of_a_corner_with(body);
    }
}

fn a_crowd_never_presses_a_body_inside_its_radius_of_a_corner_with(body: Body) {
    let map = walled(32, |x, y| {
        ((14..18).contains(&x) && (6..26).contains(&y))
            || ((18..26).contains(&x) && (6..10).contains(&y))
    });
    let mut world = sim_fixtures::world(map, 0xC0_4E5);
    let mut crowd = Vec::new();
    for row in 0..2_u32 {
        for column in 0..4_u32 {
            let x = 9.0 + 0.8 * f64::from(column);
            let y = 22.0 + 0.8 * f64::from(row);
            crowd.push(spawn(&mut world, body, 0, at(x, y)));
        }
    }
    order(
        &mut world,
        0,
        crowd.clone(),
        UnitOrder::AttackMove {
            target: at(22.0, 16.0),
        },
    );
    step_never_deeper(&mut world, &crowd, 300, "crowd");
    let arrived = crowd
        .iter()
        .filter(|id| world.entities[id].position.x > s(18.0))
        .count();
    assert!(
        arrived >= 6,
        "the crowd got round the corner: {arrived} of 8"
    );
}

/// T-B2: a hostile body overlapping a body that touches a straight wall pushes it at 45° into the
/// wall. The body stays at its terrain radius from the wall and moves by the push's part along it.
#[test]
fn a_push_into_a_straight_wall_slides_along_it() {
    for body in BODIES {
        a_push_into_a_straight_wall_slides_along_it_with(body);
    }
}

fn a_push_into_a_straight_wall_slides_along_it_with(body: Body) {
    let map = walled(20, |x, _| x >= 10);
    let mut world = sim_fixtures::world(map, 0xC0_4E6);
    let radius = small_terrain_radius(&world, body);
    let pushed = spawn(&mut world, body, 0, at(10.0 - radius, 10.0));
    let pusher = spawn(&mut world, body, 1, at(10.0 - radius - 0.45, 10.45));
    world
        .entities
        .get_mut(&pusher)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    let start = world.entities[&pushed].position;
    step_never_deeper(&mut world, &[pushed], 1, "pushed");
    let end = world.entities[&pushed].position;
    assert!(
        end.x <= s(10.0 - radius + TOLERANCE),
        "at most touching the wall: {end:?}"
    );
    assert!(end.y < start.y, "slid south along the wall: {end:?}");
}

/// T-B3 (variant F's regression): a body whose centre is 0.02 from a straight wall (its terrain
/// disc overlapping it by all but 0.02 of its radius) walks along it past its end at (10, 12). It
/// moves at most its speed a tick, and never deeper.
#[test]
fn a_body_passing_a_wall_end_is_never_thrown() {
    for body in BODIES {
        a_body_passing_a_wall_end_is_never_thrown_with(body);
    }
}

fn a_body_passing_a_wall_end_is_never_thrown_with(body: Body) {
    let map = walled(24, |x, y| x >= 10 && y < 12);
    let mut world = sim_fixtures::world(map, 0xC0_4E7);
    let x = 9.98;
    let body = spawn(&mut world, body, 0, at(x, 6.0));
    let kind = world.entities[&body].unit_type_id;
    let speed = world
        .catalog
        .get(kind)
        .expect("registered")
        .default_locomotion
        .max_speed;
    order(
        &mut world,
        0,
        vec![body],
        UnitOrder::Move {
            target: at(x, 18.0),
        },
    );
    let mut previous = world.entities[&body].position;
    for _ in 0..80 {
        step_never_deeper(&mut world, &[body], 1, "walker");
        let now = world.entities[&body].position;
        assert!(
            now.distance(previous) <= speed + s(TOLERANCE),
            "never thrown: {previous:?} to {now:?}"
        );
        previous = now;
    }
    assert!(previous.y > s(12.0), "walked past the wall's end");
}

/// T-B4: a body spawned 0.2 into a wall is not moved out by force; pushed towards the wall by a
/// hostile walker it goes no deeper, and ordered away it leaves along its route.
#[test]
fn a_wedged_spawn_leaves_but_never_goes_deeper() {
    for body in BODIES {
        a_wedged_spawn_leaves_but_never_goes_deeper_with(body);
    }
}

fn a_wedged_spawn_leaves_but_never_goes_deeper_with(body: Body) {
    let map = walled(24, |x, _| x >= 10);
    let mut world = sim_fixtures::world(map, 0xC0_4E8);
    let radius = small_terrain_radius(&world, body);
    let wedged = spawn(&mut world, body, 0, at(10.0 - radius + 0.2, 6.0));
    let walker = spawn(&mut world, body, 1, at(6.0, 6.0));
    assert!((depth(&mut world, wedged) - 0.2).abs() < 1e-6);
    order(
        &mut world,
        1,
        vec![walker],
        UnitOrder::Move {
            target: at(9.9, 6.0),
        },
    );
    step_never_deeper(&mut world, &[wedged], 40, "pushed while wedged");
    order(
        &mut world,
        0,
        vec![wedged],
        UnitOrder::Move {
            target: at(4.0, 12.0),
        },
    );
    step_never_deeper(&mut world, &[wedged], 60, "leaving");
    assert!(depth(&mut world, wedged) == 0.0, "left the wall");
}

/// T-B5 (bug B-113's reproduction, restated by the plan's Amendment 1): on the showcase's map, the
/// crowd of six that rounded the ramp E corner (35, 52) when the bug was traced, placed where
/// player 0's pulse bots stood at that trace's tick 740 and attack-moving to player 1's base as
/// they did. On the base the crowd pushed the second body (pulse bot 7) to 0.30 from the corner,
/// inside its radius of 0.375, and it turned 454° stepping back and forth. What the rule guarantees
/// is pinned: no body comes within its terrain radius of the corner on any tick, and no body goes
/// deeper into a wall; the crowd's front gets round. The showcase's battle has changed since (plan
/// `2026-11-11-contact-and-missiles` Amendment 1, plan `2026-11-18-inner-radius` Amendment 1), so
/// this test keeps the episode on its own. How long the second body queues at the corner is not
/// pinned here (evidence §4: from tick 25 a friend leaves it about a quarter of a step budget that
/// its acceleration keeps near 0.01, so it creeps about 0.003 a tick; a sliver of slide along the
/// wall is waited out).
#[test]
fn showcase_crowd_rounds_the_ramp_e_corner_without_wedging() {
    for body in BODIES {
        showcase_crowd_rounds_the_ramp_e_corner_without_wedging_with(body);
    }
}

fn showcase_crowd_rounds_the_ramp_e_corner_without_wedging_with(body: Body) {
    let map = shipped("showcase_canyon.scmap.ron");
    let mut world = sim_fixtures::world(map, 0x00C0_4EB5);
    let corner = at(35.0, 52.0);
    // Player 0's pulse bots 5, 7, 8, 9, 10 and 11 at trace tick 740 of the base run.
    let starts = [
        (34.1464, 50.7486),
        (34.3760, 50.0328),
        (34.0989, 51.4946),
        (32.9688, 49.8523),
        (33.6076, 50.2379),
        (33.6374, 49.4914),
    ];
    let crowd: Vec<EntityId> = starts
        .iter()
        .map(|&(x, y)| spawn(&mut world, body, 0, at(x, y)))
        .collect();
    order(
        &mut world,
        0,
        crowd.clone(),
        UnitOrder::AttackMove {
            target: at(52.5, 52.5),
        },
    );
    for tick in 0..60_u32 {
        step_never_deeper(&mut world, &crowd, 1, "crowd at the corner");
        for &id in &crowd {
            let entity = &world.entities[&id];
            let radius = world
                .catalog
                .get(entity.unit_type_id)
                .expect("registered")
                .default_locomotion
                .terrain_radius;
            let gap = entity.position.distance(corner);
            assert!(
                gap >= radius - s(TOLERANCE),
                "tick {tick}: {id:?} at {:?} is {gap:?} from the corner",
                entity.position
            );
        }
    }
    let past = crowd
        .iter()
        .filter(|id| world.entities[id].position.x > s(36.0))
        .count();
    assert!(
        past >= 3,
        "the crowd's front got round the corner: {past} of 6"
    );
}

/// T-B9 (plan D-3, risk R-3; the showcase's pulse bot 18 at the ramp E corner): a body touching
/// a wall's end from below the line its route takes round it, ordered to a point behind the
/// wall, walks round the end without near-stalling. Heading straight for its next point would
/// press its disc into the corner, which the settle cuts to nothing; steering's disc probe slides
/// the step along the corner instead. Until the body is round the end its step never shrinks (it
/// accelerates from rest to its speed), it is round within 20 ticks, and it never goes deeper.
#[test]
fn a_body_heading_past_a_wall_end_walks_round_it_without_stalling() {
    for body in BODIES {
        a_body_heading_past_a_wall_end_walks_round_it_without_stalling_with(body);
    }
}

fn a_body_heading_past_a_wall_end_walks_round_it_without_stalling_with(body: Body) {
    // The wall is every cell west of x = 10 and south of y = 12: its end is the vertex (10, 12).
    let map = walled(24, |x, y| x < 10 && y < 12);
    let mut world = sim_fixtures::world(map, 0xC0_4E9);
    let radius = small_terrain_radius(&world, body);
    // Touching the vertex, 0.072 below the line y = 12 + radius + margin the route rounds it on.
    let start = at(10.126, 12.0 + (radius * radius - 0.126 * 0.126_f64).sqrt());
    let body = spawn(&mut world, body, 0, start);
    let kind = world.entities[&body].unit_type_id;
    let speed = f64::from(
        world
            .catalog
            .get(kind)
            .expect("registered")
            .default_locomotion
            .max_speed
            .to_f32(),
    );
    order(
        &mut world,
        0,
        vec![body],
        UnitOrder::Move {
            target: at(4.0, 13.0),
        },
    );
    let mut previous = world.entities[&body].position;
    let mut last_step = 0.0_f64;
    let mut rounded = None;
    for tick in 0..60_u32 {
        step_never_deeper(&mut world, &[body], 1, "rounding");
        let now = world.entities[&body].position;
        let moved = f64::from(now.distance(previous).to_f32());
        if rounded.is_none() {
            // The unit accelerates from rest, so its step grows to its speed; a stall shrinks it.
            assert!(
                moved >= last_step.min(speed) - 1e-3,
                "tick {tick}: stepped {moved:.4} after {last_step:.4} at {now:?}"
            );
        }
        if rounded.is_none() && now.x < s(9.5) {
            rounded = Some(tick);
        }
        previous = now;
        last_step = moved;
    }
    let rounded = rounded.expect("the body got round the wall's end");
    assert!(rounded <= 20, "round the end by tick {rounded}");
}

/// A seeded uniform draw in `[low, high)` (splitmix64), so the test needs no random crate.
fn draw(state: &mut u64, low: f64, high: f64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    #[expect(clippy::cast_precision_loss, reason = "a test draw")]
    let unit = (z >> 11) as f64 / (1_u64 << 53) as f64;
    low + (high - low) * unit
}

/// Loads a shipped map.
fn shipped(name: &str) -> GameMap {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps")
        .join(name);
    MapFile::load(&path)
        .and_then(|file| file.decode())
        .and_then(|document| document.to_game_map())
        .expect("a shipped map")
}

/// T-B6 (plan D-4): on both shipped maps, a disc walking any leg of a route from a start clear
/// of walls keeps its whole radius from every wall, so following a route never
/// needs a projection. Seeded starts and goals, radii 0.375 to 1.
#[test]
fn walking_a_route_never_presses_a_disc_into_a_wall() {
    for name in ["default_arena.scmap.ron", "showcase_canyon.scmap.ron"] {
        let map = shipped(name);
        let mut pathfinder = Pathfinder::new(&map);
        let mut rng = 0x00C0_47AD_u64;
        let (width, height) = (f64::from(map.width()), f64::from(map.height()));
        let mut legs = 0;
        for _ in 0..200 {
            let start = at(
                draw(&mut rng, 1.0, width - 1.0),
                draw(&mut rng, 1.0, height - 1.0),
            );
            let goal = at(
                draw(&mut rng, 1.0, width - 1.0),
                draw(&mut rng, 1.0, height - 1.0),
            );
            let radius = s(draw(&mut rng, 0.375, 1.0));
            let Ok(route) = pathfinder.find_path(
                &map,
                &PathRequest {
                    start,
                    goal,
                    radius,
                },
            ) else {
                continue;
            };
            let clearance = |pathfinder: &mut Pathfinder, p: SimVec2| {
                let request = PathRequestWithVision {
                    start: p,
                    goal: p,
                    radius,
                    vision: None,
                    block_unexplored_ramps: false,
                    known_structures: None,
                    class: sim_map::TerrainClass::GROUND,
                };
                pathfinder
                    .wall_contact(&map, &request, p)
                    .map(|c| c.distance_sq)
            };
            // A wedged start's route may leave through ground narrower than the disc (the start
            // triangle rule of the pathfinding plan's D-3), which the contact rule lets it walk.
            if clearance(&mut pathfinder, start).is_some() {
                continue;
            }
            for (index, leg) in route.waypoints.windows(2).enumerate() {
                legs += 1;
                for k in 0..=20 {
                    let t = s(f64::from(k) / 20.0);
                    let p = leg[0] + (leg[1] - leg[0]) * t;
                    let radius_raw = i128::from(radius.raw());
                    let floor = radius_raw - (1 << 12);
                    if let Some(squared) = clearance(&mut pathfinder, p) {
                        assert!(
                            squared >= floor * floor,
                            "{name}: leg {index} of {:?} presses a disc of {radius:?} at {p:?}",
                            route.waypoints
                        );
                    }
                }
            }
        }
        assert!(legs >= 100, "{name}: {legs} legs walked");
    }
}
