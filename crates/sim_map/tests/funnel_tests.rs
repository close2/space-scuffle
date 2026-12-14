//! Integration tests for Simple Stupid Funnel (String-Pulling) algorithm,
//! Euclidean shortcuts around L-shaped obstacles, and corner radius offsets.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/arena.rs"]
mod arena;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/oracle.rs"]
mod oracle;

#[path = "support/radii.rs"]
mod radii;
use radii::{ALL_RADII, MEDIUM_RADIUS, SMALL_RADIUS};

use sim_map::{
    CellFlags, CliffLevel, GameMap, LatticePoint, MapCell, MapError, MapFile, PathRequest,
    PathRequestWithVision, Pathfinder, Side, CORNER_SAFETY_MARGIN,
};
use sim_types::{EntityId, SimScalar, SimVec2};

#[test]
fn test_straight_line_optimization() {
    let width = 30u32;
    let height = 30u32;
    let map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(1))).unwrap();
    let mut pathfinder = Pathfinder::new(&map);

    let start = SimVec2::new(SimScalar::from_num(2), SimScalar::from_num(2));
    let goal = SimVec2::new(SimScalar::from_num(25), SimScalar::from_num(20));

    let request = PathRequest {
        start,
        goal,
        radius: MEDIUM_RADIUS,
    };

    let result = pathfinder.find_path(&map, &request).unwrap();

    // Straight open path must collapse down to exactly 2 waypoints: [Start, Goal]
    assert_eq!(
        result.waypoints.len(),
        2,
        "Path should contain exactly Start and Goal: {:?}",
        result.waypoints
    );
    assert_eq!(result.waypoints[0], start);
    assert_eq!(result.waypoints[1], goal);

    let expected_dist = start.distance(goal);
    assert_eq!(result.total_length, expected_dist);
}

#[test]
fn test_l_shaped_obstacle_euclidean_shortcut() {
    let width = 20u32;
    let height = 20u32;
    let mut map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(1))).unwrap();

    // Construct L-shaped impassable obstacle blocking direct line between (2, 2) and (10, 10):
    // Vertical stem: x in 5..=6, y in 0..=6
    for y in 0..=6 {
        for x in 5..=6 {
            map.cell_mut(x, y).unwrap().flags = CellFlags::UNPASSABLE_CLIFF;
        }
    }
    // Horizontal base extending East: x in 7..=9, y in 2..=3
    for y in 2..=3 {
        for x in 7..=9 {
            map.cell_mut(x, y).unwrap().flags = CellFlags::UNPASSABLE_CLIFF;
        }
    }

    let mut pathfinder = Pathfinder::new(&map);

    let start = SimVec2::new(SimScalar::from_num(2), SimScalar::from_num(2));
    let goal = SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10));

    let request = PathRequest {
        start,
        goal,
        radius: MEDIUM_RADIUS,
    };

    let result = pathfinder.find_path(&map, &request).unwrap();

    // The string-pulled path has no grid staircase: start, the arc round the obstacle corner
    // (5, 7) as points on its circle of radius + margin (plan Amendment 2), and the goal.
    let waypoints = &result.waypoints;
    assert_eq!(waypoints.first(), Some(&start));
    assert_eq!(waypoints.last(), Some(&goal));
    let corner_vertex = SimVec2::new(SimScalar::from_num(5), SimScalar::from_num(7));
    let expected_offset = MEDIUM_RADIUS + CORNER_SAFETY_MARGIN;
    let interior = &waypoints[1..waypoints.len() - 1];
    assert!(
        (1..=8).contains(&interior.len()),
        "one arc round the L-corner: {waypoints:?}"
    );
    for &w in interior {
        let diff = (w.distance(corner_vertex) - expected_offset).abs();
        assert!(
            diff < SimScalar::from_num(0.001),
            "waypoint {w:?} must lie at radius + margin ({expected_offset:?}) from the corner"
        );
    }
}

#[test]
fn test_corner_clearance_radius_offset_scaling() {
    let width = 20u32;
    let height = 20u32;
    let mut map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(1))).unwrap();

    // Single corner obstacle block: x in 5..=6, y in 0..=6
    for y in 0..=6 {
        for x in 5..=6 {
            map.cell_mut(x, y).unwrap().flags = CellFlags::UNPASSABLE_CLIFF;
        }
    }

    let mut pathfinder = Pathfinder::new(&map);
    let start = SimVec2::new(SimScalar::from_num(2), SimScalar::from_num(2));
    let goal = SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(10));

    // Test Small vs Medium clearance radius offsets
    let req_small = PathRequest {
        start,
        goal,
        radius: SMALL_RADIUS,
    };
    let req_medium = PathRequest {
        start,
        goal,
        radius: MEDIUM_RADIUS,
    };

    let path_small = pathfinder.find_path(&map, &req_small).unwrap();
    let path_medium = pathfinder.find_path(&map, &req_medium).unwrap();

    let corner_vertex = SimVec2::new(SimScalar::from_num(5), SimScalar::from_num(7));

    let dist_small = (path_small.waypoints[1] - corner_vertex).length();
    let dist_medium = (path_medium.waypoints[1] - corner_vertex).length();

    let expected_small = SMALL_RADIUS + CORNER_SAFETY_MARGIN;
    let expected_medium = MEDIUM_RADIUS + CORNER_SAFETY_MARGIN;

    assert!((dist_small - expected_small).abs() < SimScalar::from_num(0.01));
    assert!((dist_medium - expected_medium).abs() < SimScalar::from_num(0.01));

    // Medium waypoint must be placed farther outward from the corner than Small waypoint
    assert!(dist_medium > dist_small);
}

#[test]
fn test_sandbox_all_blue_units_direct_path_no_errant_detour() {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0))).unwrap();

    // Blue structures
    map.place_structure(
        EntityId(23),
        (5, 5),
        sim_map::StructureFootprint::square(5, 5),
    )
    .unwrap();
    map.place_structure(
        EntityId(24),
        (12, 5),
        sim_map::StructureFootprint::square(2, 2),
    )
    .unwrap();
    map.place_structure(
        EntityId(25),
        (16, 5),
        sim_map::StructureFootprint::square(3, 3),
    )
    .unwrap();

    // Red structures
    map.place_structure(
        EntityId(26),
        (54, 54),
        sim_map::StructureFootprint::square(5, 5),
    )
    .unwrap();
    map.place_structure(
        EntityId(27),
        (48, 54),
        sim_map::StructureFootprint::square(2, 2),
    )
    .unwrap();
    map.place_structure(
        EntityId(28),
        (42, 54),
        sim_map::StructureFootprint::square(3, 3),
    )
    .unwrap();

    let mut pathfinder = Pathfinder::new(&map);
    let goal = SimVec2::new(SimScalar::from_num(45), SimScalar::from_num(32));

    // 10 Light Ranged units at x = 15, y in {23, 25, 27, 29, 31, 33, 35, 37, 39, 41}
    for i in 0..10i32 {
        let y_offset = i * 2 - 9;
        let start = SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(32 + y_offset));
        let request = PathRequest {
            start,
            goal,
            radius: SMALL_RADIUS,
        };
        let result = pathfinder
            .find_path(&map, &request)
            .expect("path should exist");
        assert_eq!(
            result.waypoints,
            vec![start, goal],
            "Light unit at {:?} should path directly to goal",
            start
        );
    }

    // 2 Heavy Armored units at (12, 30) and (12, 34) (including EntityId(11) at (12, 30))
    for &y in &[30i32, 34i32] {
        let start = SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(y));
        let request = PathRequest {
            start,
            goal,
            radius: MEDIUM_RADIUS,
        };
        let result = pathfinder
            .find_path(&map, &request)
            .expect("path should exist");
        assert_eq!(
            result.waypoints,
            vec![start, goal],
            "Heavy unit at {:?} must path directly to {:?} without errant detour",
            start,
            goal
        );
        for wp in &result.waypoints {
            assert!(
                wp.y <= SimScalar::from_num(44),
                "Waypoint {:?} unexpectedly detoured North towards Red structures",
                wp
            );
        }
    }
}

#[test]
fn test_showcase_canyon_ramp_funnel_paths_are_concise() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/showcase_canyon.scmap.ron");
    let map = MapFile::load(&path)?.decode()?.to_game_map()?;
    let mut pathfinder = Pathfinder::new(&map);

    // Ramp 1: Low-ground (32.0, 52.5) to High-ground (41.0, 52.5)
    let r1_start = SimVec2::new(
        SimScalar::from_f32_lossy(32.0),
        SimScalar::from_f32_lossy(52.5),
    );
    let r1_goal = SimVec2::new(
        SimScalar::from_f32_lossy(41.0),
        SimScalar::from_f32_lossy(52.5),
    );
    let r1_req = PathRequest {
        start: r1_start,
        goal: r1_goal,
        radius: SMALL_RADIUS,
    };
    let r1_path = pathfinder.find_path(&map, &r1_req)?;
    assert!(
        r1_path.waypoints.len() <= 4,
        "Ramp 1 path must be concise (<= 4 waypoints, got {:?})",
        r1_path.waypoints
    );

    // Ramp 2: Low-ground (32.0, 11.5) to High-ground (23.0, 11.5)
    let r2_start = SimVec2::new(
        SimScalar::from_f32_lossy(32.0),
        SimScalar::from_f32_lossy(11.5),
    );
    let r2_goal = SimVec2::new(
        SimScalar::from_f32_lossy(23.0),
        SimScalar::from_f32_lossy(11.5),
    );
    let r2_req = PathRequest {
        start: r2_start,
        goal: r2_goal,
        radius: SMALL_RADIUS,
    };
    let r2_path = pathfinder.find_path(&map, &r2_req)?;
    assert!(
        r2_path.waypoints.len() <= 4,
        "Ramp 2 path must be concise (<= 4 waypoints, got {:?})",
        r2_path.waypoints
    );

    Ok(())
}

/// Plan 2026-11-09-sc2-pathfinding WP4 (B-101), restated for the mesh (WP9): the waypoints that
/// round a corner lie on the circle of the requesting unit's own radius plus
/// `CORNER_SAFETY_MARGIN` round it: 0.55 for a body of radius 0.5 and 0.425 for one of 0.375.
#[test]
fn corner_offsets_use_the_units_own_radius() {
    let mut map = GameMap::new(20, 20, MapCell::default_ground(CliffLevel(1))).unwrap();
    for y in 0..10 {
        for x in 0..10 {
            map.cell_mut(x, y).unwrap().flags = CellFlags::UNPASSABLE_CLIFF;
        }
    }
    let vertex = SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10));
    for (radius, expected) in [(0.5_f64, 0.55_f64), (0.375, 0.425)] {
        let mut pathfinder = Pathfinder::new(&map);
        let request = PathRequest {
            start: SimVec2::new(SimScalar::from_num(2.5), SimScalar::from_num(12.5)),
            goal: SimVec2::new(SimScalar::from_num(12.5), SimScalar::from_num(2.5)),
            radius: SimScalar::from_num(radius),
        };
        let path = pathfinder.find_path(&map, &request).unwrap();
        let corners: Vec<SimVec2> = path
            .waypoints
            .iter()
            .copied()
            .filter(|&w| {
                w != request.start
                    && w != request.goal
                    && w.distance(vertex) < SimScalar::from_num(2)
            })
            .collect();
        assert!(
            !corners.is_empty(),
            "an arc near the vertex: {:?}",
            path.waypoints
        );
        for corner in corners {
            let gap = f64::from(corner.distance(vertex).to_f32());
            assert!(
                (gap - expected).abs() < 1e-4,
                "radius {radius}: corner {corner:?} is {gap} from the vertex, expected {expected}"
            );
        }
    }
}

// --- Navigation mesh routes (sc2 pathfinding WP6): TA*, Demyen widths and the radius funnel.

fn mesh_request(
    start: SimVec2,
    goal: SimVec2,
    radius: SimScalar,
) -> PathRequestWithVision<'static> {
    PathRequestWithVision {
        start,
        goal,
        radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: sim_map::TerrainClass::GROUND,
    }
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn f64_of(p: SimVec2) -> (f64, f64) {
    (f64::from(p.x.to_f32()), f64::from(p.y.to_f32()))
}

/// Routes `start -> goal` on the mesh and checks it against the exact oracle: every leg passes
/// the segment predicate, the route's tangent-and-arc length is within 1 % of the oracle's, and
/// its polyline is no longer than its tangent-and-arc length (arcs are emitted on their circle,
/// plan Amendment 2). Returns the polyline length and the oracle's length at
/// `r + margin / 2`, the closest any leg may come to a vertex it turns around.
fn assert_mesh_route_matches_oracle(
    map: &GameMap,
    start: SimVec2,
    goal: SimVec2,
    radius: f64,
) -> (f64, f64) {
    let radius = SimScalar::from_num(radius);
    let rho = f64::from((radius + CORNER_SAFETY_MARGIN).to_f32());
    let mut pathfinder = Pathfinder::new(map);
    let request = mesh_request(start, goal, radius);
    let route = pathfinder
        .find_route_mesh(map, &request)
        .expect("a route exists");
    assert!(!route.fallback, "funnel fell back: {route:?}");
    for pair in route.waypoints.windows(2) {
        assert!(
            pathfinder.segment_is_passable(map, &request, pair[0], pair[1]),
            "leg {pair:?}"
        );
    }
    let oracle = oracle::Oracle::new(oracle::walls_of(map), rho);
    let reference = oracle
        .shortest(f64_of(start), f64_of(goal))
        .expect("the oracle finds a route");
    let turns: Vec<((f64, f64), i8)> = route
        .turns
        .iter()
        .map(|&(p, side)| (f64_of(p.to_sim()), if side == Side::Left { -1 } else { 1 }))
        .collect();
    let smooth = oracle::smooth_length(f64_of(start), f64_of(goal), &turns, rho);
    assert!(
        smooth <= reference * 1.01,
        "route {smooth} against oracle {reference}: {route:?}"
    );
    let polyline = f64::from(route.total_length.to_f32());
    assert!(
        polyline <= smooth + 1e-3,
        "polyline {polyline} against arcs {smooth}"
    );
    let dipped = f64::from((radius + CORNER_SAFETY_MARGIN / 2).to_f32());
    let floor = oracle::Oracle::new(oracle::walls_of(map), dipped)
        .shortest(f64_of(start), f64_of(goal))
        .expect("the oracle finds a route");
    (polyline, floor)
}

#[test]
fn mesh_route_rounds_an_l_shaped_wall_at_the_oracle_length() {
    let mut map = GameMap::new(20, 20, MapCell::default_ground(CliffLevel(1))).unwrap();
    for i in 5..15 {
        map.cell_mut(i, 10).unwrap().flags = CellFlags::empty();
        map.cell_mut(14, i).unwrap().flags = CellFlags::empty();
    }
    for radius in [0.25, 0.375, 0.5, 0.875] {
        let (length, reference) =
            assert_mesh_route_matches_oracle(&map, at(10.5, 5.5), at(10.5, 15.5), radius);
        assert!(
            length >= reference - 1e-3,
            "radius {radius}: {length} shorter than {reference}"
        );
    }
}

#[test]
fn mesh_route_climbs_the_default_arena_ramp_at_the_oracle_length() {
    let map = arena::default_arena();
    assert_mesh_route_matches_oracle(&map, at(10.5, 20.5), at(45.5, 50.5), 0.375);
    assert_mesh_route_matches_oracle(&map, at(31.5, 12.5), at(32.5, 40.5), 0.5);
}

/// The §3.4 pair of the plan, where the grid corridor was 2.7 % longer than the reference.
#[test]
fn mesh_route_for_the_showcase_pair_is_at_the_oracle_length() {
    let map = arena::load_game_map(arena::SHOWCASE_CANYON_FILE);
    for radius in [0.375, 0.5] {
        assert_mesh_route_matches_oracle(&map, at(61.5, 24.5), at(16.5, 35.5), radius);
    }
}

/// A unit standing just south of ramp E's side wall, its body touching it, goes round the wall's
/// western end, up the ramp and out of its eastern side: the route wraps the corner (35, 52) by
/// more than a half turn. The shrunk funnel loses that turn; the pinned retry keeps it, so the
/// route is legal and no fallback to portal midpoints is needed (plan Amendment 2; WP8's worst
/// pair, 3.08 times the grid's length through the midpoints).
#[test]
fn mesh_route_wraps_the_end_of_a_thin_wall_without_falling_back() {
    let map = arena::load_game_map(arena::SHOWCASE_CANYON_FILE);
    let (start, goal) = (at(36.5, 51.5), at(43.5, 49.5));
    let radius = SimScalar::HALF;
    let mut pathfinder = Pathfinder::new(&map);
    let request = mesh_request(start, goal, radius);
    let route = pathfinder
        .find_route_mesh(&map, &request)
        .expect("a route exists");
    assert!(!route.fallback, "funnel fell back: {route:?}");
    for pair in route.waypoints.windows(2) {
        assert!(
            pathfinder.segment_is_passable(&map, &request, pair[0], pair[1]),
            "leg {pair:?}"
        );
    }
    let corners: Vec<(LatticePoint, Side)> = route.turns.clone();
    assert_eq!(
        corners,
        [
            (LatticePoint::cell_corner(35, 52), Side::Right),
            (LatticePoint::cell_corner(38, 52), Side::Right)
        ]
    );
    let legal = oracle::Oracle::new(oracle::walls_of(&map), 0.5)
        .shortest(f64_of(start), f64_of(goal))
        .expect("the oracle finds a route");
    let length = f64::from(route.total_length.to_f32());
    assert!(
        length >= legal - 1e-3 && length <= legal * 1.02,
        "route {length} against the legal minimum {legal}"
    );
}

/// A wall across the map with one opening of `gap` cells at `x = 8`.
fn wall_with_gap(gap: u32) -> GameMap {
    let mut map = GameMap::new(20, 12, MapCell::default_ground(CliffLevel(1))).unwrap();
    for x in (0..20).filter(|&x| !(8..8 + gap).contains(&x)) {
        map.cell_mut(x, 6).unwrap().flags = CellFlags::empty();
    }
    map
}

#[test]
fn mesh_gap_of_exactly_two_radii_passes_and_a_hair_less_does_not() {
    let (start, goal) = (at(8.5, 2.5), at(8.5, 10.5));
    for (gap, radius) in [(1, SimScalar::HALF), (2, SimScalar::ONE)] {
        let map = wall_with_gap(gap);
        let mut pathfinder = Pathfinder::new(&map);
        let fits = pathfinder.find_route_mesh(&map, &mesh_request(start, goal, radius));
        assert!(
            fits.is_ok(),
            "gap {gap} must admit radius {radius}: {fits:?}"
        );
        let wider = radius + SimScalar::EPSILON;
        let blocked = pathfinder.find_route_mesh(&map, &mesh_request(start, goal, wider));
        assert!(
            matches!(blocked, Err(MapError::NoPathFound { .. })),
            "gap {gap} must refuse radius {wider}: {blocked:?}"
        );
    }
}

#[test]
fn mesh_diagonal_gap_is_exact() {
    // Row 5 is blocked for x < 6 and row 7 for x >= 7: the only way up passes between the
    // corners (6, 6) and (7, 7), sqrt(2) = 1.41421 apart.
    let mut map = GameMap::new(14, 12, MapCell::default_ground(CliffLevel(1))).unwrap();
    for x in 0..6 {
        map.cell_mut(x, 5).unwrap().flags = CellFlags::empty();
    }
    for x in 7..14 {
        map.cell_mut(x, 7).unwrap().flags = CellFlags::empty();
    }
    for y in 0..12 {
        if y != 5 && y != 6 && y != 7 {
            continue;
        }
        map.cell_mut(13, y).unwrap().flags = CellFlags::empty();
    }
    let (start, goal) = (at(10.5, 2.5), at(2.5, 10.5));
    let mut pathfinder = Pathfinder::new(&map);
    let fits = pathfinder.find_route_mesh(
        &map,
        &mesh_request(start, goal, SimScalar::from_num(7071) / 10_000),
    );
    assert!(fits.is_ok(), "{fits:?}");
    let blocked = pathfinder.find_route_mesh(
        &map,
        &mesh_request(start, goal, SimScalar::from_num(7072) / 10_000),
    );
    assert!(
        matches!(blocked, Err(MapError::NoPathFound { .. })),
        "{blocked:?}"
    );
}

#[test]
fn mesh_structures_touching_at_a_corner_block_every_radius_until_unknown() {
    // A barrier of column 7 above y = 9 and column 8 below y = 7, closed by two one-cell
    // structures at (7, 8) and (8, 7) that touch only at the point (8, 8).
    let mut map = GameMap::new(18, 16, MapCell::default_ground(CliffLevel(1))).unwrap();
    for y in 9..16 {
        map.cell_mut(7, y).unwrap().flags = CellFlags::empty();
    }
    for y in 0..7 {
        map.cell_mut(8, y).unwrap().flags = CellFlags::empty();
    }
    map.place_structure(
        EntityId(1),
        (7, 8),
        sim_map::StructureFootprint::square(1, 1),
    )
    .unwrap();
    map.place_structure(
        EntityId(2),
        (8, 7),
        sim_map::StructureFootprint::square(1, 1),
    )
    .unwrap();
    let mut pathfinder = Pathfinder::new(&map);
    let (start, goal) = (at(3.5, 7.5), at(14.5, 7.5));
    for radius in [0.05, 0.25, 0.375, 0.5] {
        let result = pathfinder.find_route_mesh(
            &map,
            &mesh_request(start, goal, SimScalar::from_num(radius)),
        );
        assert!(
            matches!(result, Err(MapError::NoPathFound { .. })),
            "radius {radius}: {result:?}"
        );
    }
    let unknown = vec![false; 18 * 16];
    let request = PathRequestWithVision {
        known_structures: Some(&unknown),
        ..mesh_request(start, goal, SimScalar::from_num(0.375))
    };
    assert!(
        pathfinder.find_route_mesh(&map, &request).is_ok(),
        "unknown structures are walked through"
    );
}

// --- Funnel fallbacks (plan `2026-11-19-funnel-fallbacks`, B-141): zero-room pinches (class E)
// and obstacle corners outside the channel (class M). Each case fell back to the portal
// midpoints before the plan's D-2 and D-3.

/// A structure for [`b141_map`]: its cell, its `Place` size and, for a contour, its shape as
/// `(half-width, half-height, chamfer)` in quarter cells (`None` for the full square).
type B141Structure = ((u32, u32), (u8, u8), Option<(u16, u16, u16)>);

/// The default arena with `structures` placed in order.
fn b141_map(structures: &[B141Structure]) -> GameMap {
    let mut map = arena::default_arena();
    for (id, &(cell, (width, height), shape)) in (40_000u32..).zip(structures) {
        let footprint = match shape {
            None => sim_map::StructureFootprint::square(width, height),
            Some((half_width_q, half_height_q, chamfer_q)) => sim_map::StructureFootprint {
                width,
                height,
                shape: sim_types::FootprintShape::Box {
                    half_width_q,
                    half_height_q,
                    chamfer_q,
                },
            },
        };
        map.place_structure(EntityId(id), cell, footprint).unwrap();
    }
    map
}

/// Routes `start -> goal` for a disc of `radius` on `map` and asserts that the funnel did not
/// fall back and that every leg passes the segment predicate.
fn b141_route(map: &GameMap, start: SimVec2, goal: SimVec2, radius: f64) -> sim_map::MeshRoute {
    let mut pathfinder = Pathfinder::new(map);
    let request = mesh_request(start, goal, SimScalar::from_num(radius));
    let route = pathfinder
        .find_route_mesh(map, &request)
        .expect("a route exists");
    assert!(!route.fallback, "funnel fell back: {route:?}");
    for pair in route.waypoints.windows(2) {
        assert!(
            pathfinder.segment_is_passable(map, &request, pair[0], pair[1]),
            "leg {pair:?} of {route:?}"
        );
    }
    route
}

/// Asserts that the route's polyline is within 0.1 % of `expected` world units.
fn assert_length_near(route: &sim_map::MeshRoute, expected: f64) {
    let length = f64::from(route.total_length.to_f32());
    assert!(
        (length - expected).abs() <= expected * 0.001,
        "length {length} against {expected}: {route:?}"
    );
}

/// E1 (plan §3.2): the route bends round the west face `x = 2` of a 2×2 at cell (2, 49), between
/// the face and the map border `x = 0`, exactly `2r = 2` wide. The only legal shape runs on the
/// pinch's tangent line `x = 1`: one leg lies on `x == 1` exactly and spans the whole face,
/// `y` from 49 to 51. (Restated with Amendment 1: without unneeded gate runs the leg's ends lie
/// just beyond the face, at `y` 48.90 and 51.05, not on it.)
#[test]
fn an_exact_border_pinch_is_rounded_on_its_tangent() {
    let map = b141_map(&[((2, 49), (2, 2), None)]);
    let route = b141_route(&map, at(1.5, 56.5), at(3.5, 36.5), 1.0);
    let (low, high) = (SimScalar::from_num(49), SimScalar::from_num(51));
    assert!(
        route.waypoints.windows(2).any(|leg| {
            leg.iter().all(|p| p.x == SimScalar::ONE)
                && leg[0].y.max(leg[1].y) >= high
                && leg[0].y.min(leg[1].y) <= low
        }),
        "no leg on x = 1 beside the face: {route:?}"
    );
    assert_length_near(&route, 20.272);
}

/// E2 (plan §3.2): the goal sits exactly between the corner (10, 29) of a 3×2 at cell (7, 27)
/// and the cliff edge `y = 30`, an edge of the goal triangle. The last leg runs on `y = 29.5`.
#[test]
fn a_goal_in_a_pinch_is_reached_along_the_pinch() {
    let map = b141_map(&[((7, 27), (3, 2), None)]);
    let route = b141_route(&map, at(60.5, 45.5), at(9.5, 29.5), 0.5);
    let n = route.waypoints.len();
    let half = SimScalar::from_num(29.5);
    assert!(
        route.waypoints[n - 2].y == half && route.waypoints[n - 1].y == half,
        "last leg off y = 29.5: {route:?}"
    );
    assert_length_near(&route, 55.736);
}

/// E3 (plan §3.2): seeded layout 23 of `navmesh_tests::fallback_counts`, full squares. The
/// corridor `x` in `[27, 28]` between the structures at cells (25, 44) and (28, 43) is exactly
/// one cell wide, and the route walks down its middle `x = 27.5`. The goal is the centre of cell
/// (1, 1): the map's corner cell (0, 0) is bevelled since plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3 (its centre lies `1/(2√2)` behind the toe,
/// so the disc of radius 0.5 no longer fits there; the goal was (0.5, 0.5)).
#[test]
fn a_one_wide_zigzag_is_walked_down_its_middle() {
    let map = b141_map(&[
        ((57, 52), (5, 5), None),
        ((28, 43), (3, 2), None),
        ((31, 13), (3, 3), None),
        ((43, 11), (2, 2), None),
        ((11, 37), (2, 2), None),
        ((57, 6), (5, 5), None),
        ((56, 0), (1, 1), None),
        ((6, 43), (5, 5), None),
        ((12, 26), (2, 2), None),
        ((9, 41), (1, 1), None),
        ((39, 26), (2, 2), None),
        ((25, 44), (2, 2), None),
    ]);
    let route = b141_route(&map, at(25.5, 60.5), at(1.5, 1.5), 0.5);
    let corridor: Vec<SimVec2> = route
        .waypoints
        .iter()
        .copied()
        .filter(|p| {
            p.x > SimScalar::from_num(27)
                && p.x < SimScalar::from_num(28)
                && p.y > SimScalar::from_num(44)
                && p.y < SimScalar::from_num(45)
        })
        .collect();
    assert!(!corridor.is_empty(), "{route:?}");
    assert!(
        corridor.iter().all(|p| p.x == SimScalar::from_num(27.5)),
        "corridor waypoints off its centre line: {corridor:?}"
    );
}

/// M1 (plan §3.3): the straight leg to the goal passes 0.5996 from the corner (40, 6) of a 2×2
/// at cell (38, 6), inside the radius 0.625, and that corner belongs to no triangle of the
/// channel. The route rounds it with the corner on the walker's left (north of the eastward leg;
/// the plan's §3.3 says "on the right", a slip: `Side::Left` is the vertex on the walker's left).
#[test]
fn an_outside_corner_is_rounded() {
    let map = b141_map(&[((38, 6), (2, 2), None)]);
    let route = b141_route(&map, at(27.5, 2.5), at(40.5, 5.5), 0.625);
    assert!(
        route
            .turns
            .contains(&(LatticePoint::cell_corner(40, 6), Side::Left)),
        "{route:?}"
    );
    assert_length_near(&route, 13.350);
}

/// Flush layout 1138 of the plan's probe (contours): the start (21.5, 48.5) touches the bottom
/// face of the structure at cell (21, 49) at exactly the radius 0.5. The route must not circle
/// that structure's corner (21.5, 49) to leave (plan D-2.2's exemption).
#[test]
fn a_start_touching_a_corner_does_not_circle_it() {
    let map = b141_map(&[
        ((21, 49), (2, 2), Some((4, 4, 2))),
        ((21, 51), (2, 2), Some((2, 2, 1))),
        ((38, 25), (3, 3), Some((6, 6, 3))),
        ((54, 46), (2, 2), Some((4, 4, 2))),
        ((21, 40), (3, 3), Some((6, 6, 2))),
        ((48, 20), (1, 1), Some((2, 2, 0))),
        ((44, 13), (2, 2), Some((4, 4, 2))),
        ((46, 13), (3, 3), Some((6, 6, 2))),
        ((4, 28), (2, 2), Some((2, 2, 1))),
        ((51, 14), (1, 1), Some((2, 2, 0))),
        ((19, 45), (3, 2), Some((6, 4, 2))),
    ]);
    let route = b141_route(&map, at(21.5, 48.5), at(25.5, 16.5), 0.5);
    let corner = LatticePoint::new(86, 196);
    assert!(
        route.turns.iter().all(|&(p, _)| p != corner),
        "the route circles (21.5, 49): {route:?}"
    );
}

// --- Free portal vertices (plan `2026-11-19-partial-knowledge-funnel`, B-146): a structure the
// request does not know is open ground, but its outline and interior cell lines stay mesh edges,
// and their ends are free vertices that bound nothing. Each case is red before the plan's WP2 or
// WP3.

/// A structure for [`pkf_map`]: its cell, its `Place` size, its contour as `(half-width,
/// half-height, chamfer)` in quarter cells (`None` for the full square), and whether the request
/// knows it.
type PkfStructure = ((u32, u32), (u8, u8), Option<(u16, u16, u16)>, bool);

/// A flat `size` × `size` map with `structures` placed in order, and the known-structure mask
/// that knows exactly the cells of the structures marked known.
fn pkf_map(size: u32, structures: &[PkfStructure]) -> (GameMap, Vec<bool>) {
    let mut map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(1))).unwrap();
    let mut known = vec![false; (size * size) as usize];
    for (id, &(cell, (width, height), shape, is_known)) in (41_000u32..).zip(structures) {
        let footprint = match shape {
            None => sim_map::StructureFootprint::square(width, height),
            Some((half_width_q, half_height_q, chamfer_q)) => sim_map::StructureFootprint {
                width,
                height,
                shape: sim_types::FootprintShape::Box {
                    half_width_q,
                    half_height_q,
                    chamfer_q,
                },
            },
        };
        map.place_structure(EntityId(id), cell, footprint).unwrap();
        if is_known {
            for y in cell.1..cell.1 + u32::from(height) {
                for x in cell.0..cell.0 + u32::from(width) {
                    known[(y * size + x) as usize] = true;
                }
            }
        }
    }
    (map, known)
}

/// Routes `start -> goal` for a disc of `radius` under the knowledge `known`, and asserts that
/// the funnel did not fall back and that every leg passes the segment predicate.
fn pkf_route(
    (map, known): &(GameMap, Vec<bool>),
    start: SimVec2,
    goal: SimVec2,
    radius: f64,
) -> sim_map::MeshRoute {
    let mut pathfinder = Pathfinder::new(map);
    let request = PathRequestWithVision {
        known_structures: Some(known),
        ..mesh_request(start, goal, SimScalar::from_num(radius))
    };
    let route = pathfinder
        .find_route_mesh(map, &request)
        .expect("a route exists");
    assert!(!route.fallback, "r {radius}: funnel fell back: {route:?}");
    for pair in route.waypoints.windows(2) {
        assert!(
            pathfinder.segment_is_passable(map, &request, pair[0], pair[1]),
            "r {radius}: leg {pair:?} of {route:?}"
        );
    }
    route
}

/// N1 (plan §3.4): a known 2×8 at cell (6, 2) bends the route, and an unknown 4×4 at (9, 9) lies
/// across it. The route crosses the unknown footprint as open ground: a turn at one of its
/// lattice points is a point bend, emitted as the vertex itself with no arc round it, and the
/// route is as long as the prototype's (before the plan, r 0.75 rounded five lattice points and
/// was 20.898 long).
#[test]
fn a_route_crosses_an_unknown_footprint_without_zigzag() {
    let layout = pkf_map(
        24,
        &[((6, 2), (2, 8), None, true), ((9, 9), (4, 4), None, false)],
    );
    for (radius, expected) in [(0.5, 16.975), (0.75, 17.192), (1.0, 17.432)] {
        let route = pkf_route(&layout, at(3.5, 4.5), at(15.5, 14.5), radius);
        let rho = SimScalar::from_num(radius) + CORNER_SAFETY_MARGIN;
        let inside = |p: LatticePoint| (36..=52).contains(&p.x) && (36..=52).contains(&p.y);
        for &(corner, _) in route.turns.iter().filter(|&&(p, _)| inside(p)) {
            let vertex = corner.to_sim();
            assert!(
                route.waypoints.contains(&vertex),
                "r {radius}: the free turn {vertex:?} is not a waypoint: {route:?}"
            );
            assert!(
                route
                    .waypoints
                    .iter()
                    .all(|&w| w == vertex || w.distance(vertex) >= rho),
                "r {radius}: an arc round the free vertex {vertex:?}: {route:?}"
            );
        }
        assert_length_near(&route, expected);
    }
}

/// N2 (plan §3.4): an unknown 3×3 flush east of a known 3×3 at (8, 8). The free column `x = 12`
/// one cell from the known face `x = 11` is no pinch: the route takes the full margin round the
/// known structure (before the plan, the zero-room retry zigzagged between the two, 10.274).
#[test]
fn an_unknown_neighbour_makes_no_pinch() {
    let layout = pkf_map(
        24,
        &[((8, 8), (3, 3), None, true), ((11, 8), (3, 3), None, false)],
    );
    let route = pkf_route(&layout, at(9.5, 5.5), at(9.5, 14.5), 0.5);
    assert!(!route.zero_room, "{route:?}");
    assert_length_near(&route, 10.329);
}

/// N3 (plan §3.4): an unknown 3×3 at (12, 8), one cell east of a known 3×3 at (8, 8). The gap is
/// open ground beside an unknown structure, not a pinch: one turn, at the known corner (11, 8).
#[test]
fn open_ground_is_not_a_gap() {
    let layout = pkf_map(
        24,
        &[((8, 8), (3, 3), None, true), ((12, 8), (3, 3), None, false)],
    );
    let route = pkf_route(&layout, at(9.5, 5.5), at(12.5, 14.5), 0.5);
    assert!(!route.zero_room, "{route:?}");
    assert_eq!(
        route.turns.iter().map(|&(p, _)| p).collect::<Vec<_>>(),
        vec![LatticePoint::cell_corner(11, 8)],
        "{route:?}"
    );
    assert_length_near(&route, 9.829);
}

/// N4 (plan §3.4): a known 3×3 contour at (10, 10) and an unknown 2×2 contour at (13, 10). The
/// unknown contour's corner (13.5, 10) is 0.707 from the known chamfer corner (13, 10.5), inside
/// the clearance of r 0.75: pulled as a point it would lead the disc into the known structure, so
/// it is clamped out of that clearance (D-2). Before the plan the route fell back on this map (on
/// a 28 × 28 map it was legal but zigzagged through the unknown contour, 21.03 long). Restated
/// with Amendment 2 (B-255), test-only: `v − O` = (0.5, −0.5) is at a right angle to the known
/// chamfer's edge, beside it, so D-3 no longer keeps the free corner's circle; the route turns at
/// the known chamfer corners (13, 10.5) and (13, 12.5) themselves, at x = 13.8, 15.361 long (the
/// prototype's 15.510 rounded the free corner too).
#[test]
fn a_free_end_inside_the_clearance_is_clamped_out() {
    let layout = pkf_map(
        24,
        &[
            ((10, 10), (3, 3), Some((6, 6, 2)), true),
            ((13, 10), (2, 2), Some((4, 4, 2)), false),
        ],
    );
    let route = pkf_route(&layout, at(12.5, 7.5), at(12.5, 22.5), 0.75);
    assert_length_near(&route, 15.361);
}

/// The far-side case (plan §3.5): request 1 of the `CONTOUR_PATH_GOLDEN` corpus's showcase
/// fallbacks, rebuilt with the one structure it meets, the corpus's 5×5 contour at (30, 45) with
/// the corpus's per-cell knowledge. The chamfer corner (35, 46.5) is free (its cells are unknown)
/// and 0.707 from the known cut point (34.5, 46), its partner across a portal, which is inside the
/// clearance of r 0.75 and 1.0. The disc cannot pass between them, so the route passes the free
/// corner on its far side and turns at no anchor there (before the plan it fell back).
#[test]
fn a_free_end_across_a_narrow_portal_is_passed_on_its_far_side() {
    // Row-major from the structure's top-left cell (30, 45): the corpus's knowledge draw.
    const KNOWN: [bool; 25] = [
        false, true, false, false, true, //
        true, true, false, false, false, //
        false, false, true, true, false, //
        true, false, false, false, true, //
        false, false, false, false, true,
    ];
    let mut map = arena::load_game_map(arena::SHOWCASE_CANYON_FILE);
    let footprint = sim_map::StructureFootprint {
        width: 5,
        height: 5,
        shape: sim_types::FootprintShape::Box {
            half_width_q: 10,
            half_height_q: 10,
            chamfer_q: 6,
        },
    };
    map.place_structure(EntityId(9_107), (30, 45), footprint)
        .unwrap();
    let width = map.width() as usize;
    let mut known = vec![false; width * map.height() as usize];
    for (index, _) in KNOWN.iter().enumerate().filter(|&(_, &k)| k) {
        known[(45 + index / 5) * width + 30 + index % 5] = true;
    }
    let free = LatticePoint::new(140, 186);
    let layout = (map, known);
    for radius in [0.75, 1.0] {
        let route = pkf_route(&layout, at(42.75, 49.5), at(26.25, 19.5), radius);
        assert!(
            route.turns.iter().all(|&(p, _)| p != free),
            "r {radius}: the route turns at the free corner (35, 46.5): {route:?}"
        );
    }
}

// --- Free vertices beside a wall (plan `2026-11-19-partial-knowledge-funnel` Amendment 2, B-255):
// a free vertex keeps its circle only under an obstacle corner's arc. Beside a straight wall the
// clearance is the wall's offset line, and a circle there is a wall the map does not have.

/// Side of the constructed map, in cells.
const BESIDE_SIDE: i32 = 16;
/// Row of the passage's entrance: the south face of the known block west of the passage.
const BESIDE_ENTRANCE: i32 = 9;
/// The canonical wall's west face, in cells: every cell `x >= BESIDE_WALL` is blocked.
const BESIDE_WALL: i32 = 12;

/// One of the square map's eight symmetries applied to a point in `unit`ths of a cell: the
/// mirror `x -> side - x` when bit 2 is set, then a quarter turn counter-clockwise per unit of
/// the low two bits.
fn beside_symmetry(symmetry: u8, unit: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let n = unit * BESIDE_SIDE;
    let (x, y) = if symmetry & 4 == 0 {
        (x, y)
    } else {
        (n - x, y)
    };
    match symmetry & 3 {
        0 => (x, y),
        1 => (n - y, x),
        2 => (n - x, n - y),
        _ => (y, n - x),
    }
}

/// The cell rectangle at `cell` of `size` cells under `symmetry`: its new lowest cell and size.
fn beside_rect(symmetry: u8, cell: (i32, i32), size: (i32, i32)) -> ((u32, u32), (u32, u32)) {
    let a = beside_symmetry(symmetry, 1, cell);
    let b = beside_symmetry(symmetry, 1, (cell.0 + size.0, cell.1 + size.1));
    let low = (a.0.min(b.0).unsigned_abs(), a.1.min(b.1).unsigned_abs());
    (
        low,
        ((a.0 - b.0).unsigned_abs(), (a.1 - b.1).unsigned_abs()),
    )
}

/// The constructed map of A2.5 item 5 in its canonical orientation, then turned by `symmetry`,
/// for a disc whose diameter is `diameter_q` quarter cells. A straight wall fills `x >= 12`. North
/// of row 9 a known block fills the west, its east face `diameter_q` quarters from the wall, so
/// the passage between them is an exact fit for the disc; the face is a known 2-wide contour of
/// full height whose south-east corner is a real convex corner. With `unknown = Some((side, y0))`
/// an unknown square structure of `side` cells stands flush against the wall at row `y0`, below
/// the passage: its interior cell lines end on the wall, and its top outline lies below the
/// corner. Returns the map and the mask that knows the contour.
fn beside_map(symmetry: u8, diameter_q: i32, unknown: Option<(i32, i32)>) -> (GameMap, Vec<bool>) {
    let side = BESIDE_SIDE.unsigned_abs();
    let mut map = GameMap::new(side, side, MapCell::default_ground(CliffLevel(1))).unwrap();
    let face_q = 4 * BESIDE_WALL - diameter_q;
    let east_cell = (face_q + 3) / 4;
    let mut block = |cell: (i32, i32), size: (i32, i32)| {
        let ((x0, y0), (w, h)) = beside_rect(symmetry, cell, size);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                map.cell_mut(x, y).unwrap().flags = CellFlags::empty();
            }
        }
    };
    block((BESIDE_WALL, 0), (BESIDE_SIDE - BESIDE_WALL, BESIDE_SIDE));
    block(
        (0, BESIDE_ENTRANCE),
        (east_cell - 2, BESIDE_SIDE - BESIDE_ENTRANCE),
    );
    let height = BESIDE_SIDE - BESIDE_ENTRANCE;
    let ((x0, y0), (w, h)) = beside_rect(symmetry, (east_cell - 2, BESIDE_ENTRANCE), (2, height));
    let half_across = u16::try_from(face_q - 4 * (east_cell - 1)).unwrap();
    let half_along = u16::try_from(2 * height).unwrap();
    let (half_width_q, half_height_q) = if symmetry & 1 == 0 {
        (half_across, half_along)
    } else {
        (half_along, half_across)
    };
    let contour = sim_map::StructureFootprint {
        width: u8::try_from(w).unwrap(),
        height: u8::try_from(h).unwrap(),
        shape: sim_types::FootprintShape::Box {
            half_width_q,
            half_height_q,
            chamfer_q: 0,
        },
    };
    map.place_structure(EntityId(42_000), (x0, y0), contour)
        .unwrap();
    let mut known = vec![false; (side * side) as usize];
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            known[(y * side + x) as usize] = true;
        }
    }
    if let Some((size, row)) = unknown {
        let ((x, y), _) = beside_rect(symmetry, (BESIDE_WALL - size, row), (size, size));
        let square = sim_map::StructureFootprint::square(
            u8::try_from(size).unwrap(),
            u8::try_from(size).unwrap(),
        );
        map.place_structure(EntityId(42_001), (x, y), square)
            .unwrap();
    }
    (map, known)
}

/// The cases of [`free_vertices_beside_a_wall_stay_points`] that bug B-258 fails (plan
/// `2026-11-19-partial-knowledge-funnel` Amendment 3, A3.1 kind B): the free end sits in an exact
/// pinch between two obstacle vertices, every near exit of the clamp lies in the other disc, and
/// the clamp takes a far exit across an obstacle vertex. Each fails on the base too. When B-258
/// is fixed the property's assertion that they still fail turns red, and this list is deleted.
const B258_CASES: [(u8, i64, i32, i32); 3] = [(2, 8, 4, 5), (6, 8, 4, 5), (5, 8, 3, 6)];

/// One case of [`free_vertices_beside_a_wall_stay_points`]: `symmetry`, the radius in eighths of
/// a cell (3, 5 or 8, the sample radii), the structure's side and row. `None` when the disc does
/// not fit at the start; else `Err` with the reason when the route falls back, has an illegal
/// leg or is more than 1.01 times the same request's route on the map without the structure.
fn beside_case(symmetry: u8, eighths: i64, size: i32, row: i32) -> Option<Result<(), String>> {
    let eighth = |v: i32| SimScalar::from_raw(i64::from(v) << 29);
    let point = |p: (i32, i32)| {
        let (x, y) = beside_symmetry(symmetry, 8, p);
        SimVec2::new(eighth(x), eighth(y))
    };
    let radius = SimScalar::from_raw(eighths << 29);
    let diameter_q = i32::try_from(eighths).unwrap();
    let goal = point((8 * BESIDE_WALL - diameter_q, 8 * BESIDE_SIDE - 8));
    let start = point((8 * BESIDE_WALL - 4 * size, 8 * row + 4 * size));
    let (map, known) = beside_map(symmetry, diameter_q, Some((size, row)));
    let request = PathRequestWithVision {
        known_structures: Some(&known),
        ..mesh_request(start, goal, radius)
    };
    let mut pathfinder = Pathfinder::new(&map);
    if !pathfinder.segment_is_passable(&map, &request, start, start) {
        return None;
    }
    let route = match pathfinder.find_route_mesh(&map, &request) {
        Ok(route) => route,
        Err(error) => return Some(Err(error.to_string())),
    };
    if route.fallback {
        return Some(Err(format!("fallback {route:?}")));
    }
    let illegal = route
        .waypoints
        .windows(2)
        .find(|leg| !pathfinder.segment_is_passable(&map, &request, leg[0], leg[1]));
    if let Some(leg) = illegal {
        return Some(Err(format!("illegal leg {leg:?} of {route:?}")));
    }
    let (free_map, free_known) = beside_map(symmetry, diameter_q, None);
    let free_request = PathRequestWithVision {
        known_structures: Some(&free_known),
        ..request
    };
    let reference = Pathfinder::new(&free_map)
        .find_route_mesh(&free_map, &free_request)
        .expect("the map without the structure has a route");
    let bound = reference.total_length.to_f32() * 1.01;
    if route.total_length.to_f32() > bound {
        return Some(Err(format!(
            "{} against the structure-free {}",
            route.total_length.to_f32(),
            reference.total_length.to_f32()
        )));
    }
    Some(Ok(()))
}

/// A2.5 item 5 (B-255): free vertices beside a wall stay points. On the constructed map of
/// [`beside_map`], in all eight orientations, for every structure side 2 to 4 and every row
/// it can stand at below the passage, at each sample radius, a disc starting on the unknown
/// structure where it fits reaches the passage's far end with no fallback, every leg passes
/// the segment predicate, and the route is at most 1.01 times as long as the same request's on
/// the map without the structure (D-8 rule 8's oracle bound). Before Amendment 2 the circles of
/// the structure's free vertices beside the wall and beside the corner's face closed the passage;
/// before Amendment 3 a clamped point on the circle of the corner the route rounds cut its arc.
/// The three cases of [`B258_CASES`] are bug B-258's and are asserted to fail still, so none
/// leaves the property silently.
#[test]
fn free_vertices_beside_a_wall_stay_points() {
    let (mut cases, mut failures, mut b258_passing) = (0, Vec::new(), Vec::new());
    for symmetry in 0..8 {
        for radius in ALL_RADII {
            let eighths = radius.raw() >> 29;
            for size in 2..=4 {
                for row in 0..=BESIDE_ENTRANCE - size {
                    let Some(result) = beside_case(symmetry, eighths, size, row) else {
                        continue;
                    };
                    cases += 1;
                    let label = format!("symmetry {symmetry}, r {radius}, side {size}, row {row}");
                    let b258 = B258_CASES.contains(&(symmetry, eighths, size, row));
                    match (result, b258) {
                        (Ok(()), true) => b258_passing.push(label),
                        (Err(reason), false) => failures.push(format!("{label}: {reason}")),
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(cases >= 8 * 3 * 10, "only {cases} cases fit at the start");
    assert!(
        failures.is_empty(),
        "{} of {cases} cases fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        b258_passing.is_empty(),
        "B-258's cases pass now; delete B258_CASES and un-ignore \
         b258_the_clamp_keeps_to_the_near_exit: {b258_passing:?}"
    );
}

/// B-258 (plan `2026-11-19-partial-knowledge-funnel` Amendment 3, A3.6): the three cases of
/// [`B258_CASES`] pass once the clamp keeps to a disc's near exit. Ignored until B-258's own plan
/// fixes the clamp's far exit.
#[test]
#[ignore = "B-258: the clamp takes a disc's far exit at an exact pinch; un-ignored by B-258's plan"]
fn b258_the_clamp_keeps_to_the_near_exit() {
    for (symmetry, eighths, size, row) in B258_CASES {
        let result = beside_case(symmetry, eighths, size, row)
            .expect("the disc fits at the start of every B-258 case");
        assert!(
            result.is_ok(),
            "symmetry {symmetry}, r {eighths}/8, side {size}, row {row}: {result:?}"
        );
    }
}

// --- A start inside the rounding circle (plan `2026-12-03-movement-work-on-solver` Amendment 3,
// D-A3, B-241): a route whose start lies inside the circle of the first vertex it rounds leaves
// along the tangent of its own circle about that vertex, not straight out along the radius.

/// The corner every D-A3 scene rounds: the south-west corner of a 4 × 4 structure at cell
/// (10, 10) on a flat 24 × 24 map, world units.
const A3_CORNER: (f64, f64) = (10.0, 10.0);

/// The goal of every D-A3 scene, south-east of the structure, world units.
const A3_GOAL: (f64, f64) = (16.0, 8.0);

/// The body radius of every D-A3 scene, world units.
const A3_RADIUS: f64 = 0.5;

/// The D-A3 map: flat, with one 4 × 4 structure at cell (10, 10).
fn a3_map() -> GameMap {
    let mut map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(1))).unwrap();
    map.place_structure(
        EntityId(1),
        (10, 10),
        sim_map::StructureFootprint::square(4, 4),
    )
    .unwrap();
    map
}

/// The exact value of a fixed-point point, for measurement only (`to_f32` would lose the raw
/// grid's steps at these coordinates).
fn exact(p: SimVec2) -> (f64, f64) {
    let unit = f64::from(1u32 << 16) * f64::from(1u32 << 16);
    #[allow(
        clippy::cast_precision_loss,
        reason = "raw values of a few world units"
    )]
    (p.x.raw() as f64 / unit, p.y.raw() as f64 / unit)
}

/// The rounding circle's radius of the D-A3 body, `r + CORNER_SAFETY_MARGIN`, world units.
fn a3_rho() -> f64 {
    exact(SimVec2::new(
        SimScalar::from_num(A3_RADIUS) + CORNER_SAFETY_MARGIN,
        SimScalar::ZERO,
    ))
    .0
}

/// The start `d` world units from [`A3_CORNER`] at `degrees` (counter-clockwise from east).
fn a3_start(degrees: f64, d: f64) -> SimVec2 {
    let a = degrees.to_radians();
    at(A3_CORNER.0 + d * a.cos(), A3_CORNER.1 + d * a.sin())
}

/// The route of the D-A3 body from `start` to [`A3_GOAL`], with the pathfinder that found it.
fn a3_route(map: &GameMap, start: SimVec2) -> (sim_map::MeshRoute, Pathfinder) {
    let mut pathfinder = Pathfinder::new(map);
    let request = mesh_request(
        start,
        at(A3_GOAL.0, A3_GOAL.1),
        SimScalar::from_num(A3_RADIUS),
    );
    let route = pathfinder
        .find_route_mesh(map, &request)
        .expect("a route exists");
    (route, pathfinder)
}

/// The first leg of `route` from `start` in the start's own frame about [`A3_CORNER`]: its
/// components along the outward radius `n_s` and along the counter-clockwise tangent
/// `T = perp(n_s)` (the sense in which these routes round the corner), as fractions of its
/// length, and its length in world units.
fn first_leg_frame(start: SimVec2, route: &sim_map::MeshRoute) -> (f64, f64, f64) {
    let (from, to) = (exact(start), exact(route.waypoints[1]));
    let dist = (from.0 - A3_CORNER.0).hypot(from.1 - A3_CORNER.1);
    let normal = ((from.0 - A3_CORNER.0) / dist, (from.1 - A3_CORNER.1) / dist);
    let tangent = (-normal.1, normal.0);
    let leg = (to.0 - from.0, to.1 - from.1);
    let len = leg.0.hypot(leg.1);
    (
        (leg.0 * normal.0 + leg.1 * normal.1) / len,
        (leg.0 * tangent.0 + leg.1 * tangent.1) / len,
        len,
    )
}

/// D-A3, case 2 (A3.5): starts `r + f · margin` from the corner, `f` in {0.25, 0.5, 0.75, 0.9},
/// at 190° to 210°, leave along the tangent of their own circle: the first leg never approaches
/// the vertex, and it is parallel to `T`. Before D-A3 the first leg was the radius (`along_n` 1).
#[test]
fn a_start_inside_the_rounding_circle_leaves_along_its_own_tangent() {
    let map = a3_map();
    let margin = a3_rho() - A3_RADIUS;
    for (degrees, f) in [(200.0, 0.5), (195.0, 0.25), (210.0, 0.75), (190.0, 0.9)] {
        let start = a3_start(degrees, A3_RADIUS + f * margin);
        let (route, _) = a3_route(&map, start);
        assert!(
            route.departed,
            "{degrees}° f {f}: the departure is not reported"
        );
        let (along_n, along_t, len) = first_leg_frame(start, &route);
        assert!(
            along_n >= -1e-6,
            "{degrees}° f {f}: the first leg approaches the corner ({along_n}): {route:?}"
        );
        assert!(
            along_t >= along_n && (1.0 - along_t) * len <= 1e-6,
            "{degrees}° f {f}: the first leg is not the start's own tangent \
             (along_t {along_t}, along_n {along_n}, length {len}): {route:?}"
        );
    }
}

/// The signed angle from `a` to `b` about [`A3_CORNER`] in `sense` (1 counter-clockwise, -1
/// clockwise), in `[0, 2π)`, radians.
fn arc_angle(a: (f64, f64), b: (f64, f64), sense: f64) -> f64 {
    let (ua, ub) = (
        (a.0 - A3_CORNER.0, a.1 - A3_CORNER.1),
        (b.0 - A3_CORNER.0, b.1 - A3_CORNER.1),
    );
    let angle = (ua.0 * ub.1 - ua.1 * ub.0).atan2(ua.0 * ub.0 + ua.1 * ub.1) * sense;
    angle.rem_euclid(std::f64::consts::TAU)
}

/// D-A3's properties (A3.5) on a grid of starts inside the circle: angles 185° to 265° in 5°
/// steps, `d = r + f · margin` with `f` in eighths from 1/8 to 7/8.
/// - P2: every point of the first leg is at least `d` (less one raw step) from the vertex.
/// - P3: the first leg and the arc from its end `P₁` to the leave point `L` are no longer than
///   the radial leg `rho − d` and the arc from the radial point to `L`, computed from the emitted
///   `P₁` and `L`.
/// - Every leg passes the segment predicate.
/// - The first leg heads forward: its tangent part exceeds its radial part.
///
/// The properties are D-A3's, so they are asserted on the routes that round the corner. From
/// starts south of it (here 235° to 265° at most depths) the straight leg to the goal passes the
/// corner at the disc's radius or more, the route rounds nothing, D-A3 does not apply, and the
/// route is the same as before D-A3 (it may pass nearer the vertex than the start does, which the
/// segment predicate allows); for those only the segment predicate and the absence of a
/// departure are asserted. Most of the grid rounds the corner (asserted).
#[test]
fn a_start_inside_the_rounding_circle_keeps_its_clearance_and_is_no_longer() {
    let map = a3_map();
    let rho = a3_rho();
    let margin = rho - A3_RADIUS;
    let raw = 1.0 / (f64::from(1u32 << 16) * f64::from(1u32 << 16));
    let c = A3_CORNER;
    let mut rounding = 0;
    for step in 0..=16 {
        let degrees = 185.0 + 5.0 * f64::from(step);
        for eighth in 1..=7 {
            let d = A3_RADIUS + f64::from(eighth) / 8.0 * margin;
            let start = a3_start(degrees, d);
            let (route, mut pathfinder) = a3_route(&map, start);
            let request = mesh_request(
                start,
                at(A3_GOAL.0, A3_GOAL.1),
                SimScalar::from_num(A3_RADIUS),
            );
            for pair in route.waypoints.windows(2) {
                assert!(
                    pathfinder.segment_is_passable(&map, &request, pair[0], pair[1]),
                    "{degrees}° {eighth}/8: leg {pair:?}"
                );
            }
            if route.turns.is_empty() {
                assert!(
                    !route.departed,
                    "{degrees}° {eighth}/8: a straight route departs"
                );
                continue;
            }
            rounding += 1;
            let s = exact(start);
            let d = (s.0 - c.0).hypot(s.1 - c.1);
            let p1 = exact(route.waypoints[1]);
            // P2: the nearest point of the first leg to the vertex.
            let leg = (p1.0 - s.0, p1.1 - s.1);
            let along = (((c.0 - s.0) * leg.0 + (c.1 - s.1) * leg.1)
                / (leg.0 * leg.0 + leg.1 * leg.1))
                .clamp(0.0, 1.0);
            let nearest = (s.0 + along * leg.0, s.1 + along * leg.1);
            let clearance = (nearest.0 - c.0).hypot(nearest.1 - c.1);
            assert!(
                clearance >= d - raw,
                "{degrees}° {eighth}/8: the first leg comes {clearance} from the vertex, the \
                 start {d}: {route:?}"
            );
            let (along_n, along_t, _) = first_leg_frame(start, &route);
            assert!(
                along_t > along_n,
                "{degrees}° {eighth}/8: the first leg does not head forward (along_t {along_t}, \
                 along_n {along_n}): {route:?}"
            );
            // P3, when the route rounds the corner: L is the last of the waypoints from P₁ on
            // that lie on the circle.
            let on_circle = |p: (f64, f64)| ((p.0 - c.0).hypot(p.1 - c.1) - rho).abs() <= 1e-6;
            if !on_circle(p1) {
                continue;
            }
            let leave = route.waypoints[1..]
                .iter()
                .map(|&w| exact(w))
                .take_while(|&w| on_circle(w))
                .last()
                .expect("invariant: P₁ lies on the circle");
            let sense = 1.0;
            let radial = (c.0 + (s.0 - c.0) / d * rho, c.1 + (s.1 - c.1) / d * rho);
            let new = leg.0.hypot(leg.1) + rho * arc_angle(p1, leave, sense);
            let old = (rho - d) + rho * arc_angle(radial, leave, sense);
            assert!(
                new <= old + 1e-9,
                "{degrees}° {eighth}/8: tangent and arc {new} longer than radius and arc {old}"
            );
        }
    }
    assert!(
        rounding * 2 > 17 * 7,
        "only {rounding} of the 119 starts round the corner"
    );
}

/// D-A3, P4 (A3.5): a start on or outside the rounding circle routes exactly as before D-A3.
/// The reference waypoints, raw fixed-point coordinates, were recorded on the base before D-A3.
#[test]
fn a_start_outside_every_circle_routes_as_before() {
    let map = a3_map();
    let rho = a3_rho();
    let mut found = Vec::new();
    for degrees in [190.0, 200.0, 210.0] {
        for beyond in [1e-3, 0.05, 0.25] {
            let (route, _) = a3_route(&map, a3_start(degrees, rho + beyond));
            assert!(
                !route.departed,
                "{degrees}° +{beyond}: a departure is reported"
            );
            found.push(
                route
                    .waypoints
                    .iter()
                    .map(|p| (p.x.raw(), p.y.raw()))
                    .collect::<Vec<_>>(),
            );
        }
    }
    let expected: Vec<Vec<(i64, i64)>> = A3_OUTSIDE_REFERENCE.iter().map(|r| r.to_vec()).collect();
    assert_eq!(found, expected);
}

/// The reference routes of [`a_start_outside_every_circle_routes_as_before`], recorded on the
/// base: raw coordinates of each waypoint, starts in its loop order.
#[rustfmt::skip]
#[allow(clippy::unreadable_literal, reason = "raw fixed-point values, compared as recorded")]
const A3_OUTSIDE_REFERENCE: [&[(i64, i64)]; 9] = [
    &[(40619098842, 42538729862), (40652252750, 42400127270), (41279415911, 41279229463), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(40411842705, 42502185014), (40981127011, 41643929136), (41596617367, 41013341210), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(39565899286, 42353022365), (41648190043, 40978307368), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(40725865020, 42140273063), (40782583333, 42009533272), (41431360487, 41140013512), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(40528103515, 42068293762), (41237773685, 41321931901), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(39720913700, 41774500696), (42010286534, 40782256704), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(40900200476, 41766409470), (40978759838, 41647504941), (41594860338, 41014570161), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(40717942488, 41661182771), (41546435550, 41049392756), (42400383716, 40652191424), (68719476736, 34359738368)],
    &[(39974032330, 41231686042), (68719476736, 34359738368)],
];

// Rule `D-H8` (plan `2026-11-28-unified-crowd-horizon` §24, tests of §24.9): a route rounds an
// open corner at `r + m`, `m = min(r / 2, max(CORNER_SAFETY_MARGIN, ⌊(c − 4r) / 2⌋))` under
// `CornerRule::Open { per_radius_permille: 500 }`, `c` the distance to the nearest wall in the
// half-plane where the route passes the corner.

/// The shipped open-corner rule: half the body radius at most.
const OPEN_HALF: sim_map::CornerRule = sim_map::CornerRule::Open {
    per_radius_permille: 500,
};

/// 2⁻²⁰ world units: the tolerance of a waypoint's distance from its circle's centre.
const ON_CIRCLE: SimScalar = SimScalar::from_raw(1 << 12);

/// The route of a disc of `radius` from `start` to `goal` on `map` under `rule`.
fn route_under(
    map: &GameMap,
    (start, goal): (SimVec2, SimVec2),
    radius: SimScalar,
    rule: sim_map::CornerRule,
) -> sim_map::MeshRoute {
    let mut pathfinder = Pathfinder::new(map);
    pathfinder.set_corner_rule(rule);
    pathfinder
        .find_route_mesh(map, &mesh_request(start, goal, radius))
        .unwrap()
}

/// The least distance from `vertex` to a waypoint of `route`, and to a leg of it.
fn nearest_to(route: &sim_map::MeshRoute, vertex: SimVec2) -> (SimScalar, SimScalar) {
    let point = route
        .waypoints
        .iter()
        .map(|w| w.distance(vertex))
        .min()
        .unwrap();
    let leg = route
        .waypoints
        .windows(2)
        .map(|pair| {
            let d = pair[1] - pair[0];
            let t =
                ((vertex - pair[0]).dot(d) / d.length_sq()).clamp(SimScalar::ZERO, SimScalar::ONE);
            vertex.distance(pair[0] + d * t)
        })
        .min()
        .unwrap();
    (point, leg)
}

/// A map of `size` square with the cells of each `(x0, y0, x1, y1)` (inclusive) blocked.
fn blocked_map(size: u32, blocks: &[(u32, u32, u32, u32)]) -> GameMap {
    let mut map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(1))).unwrap();
    for &(x0, y0, x1, y1) in blocks {
        for y in y0..=y1 {
            for x in x0..=x1 {
                map.cell_mut(x, y).unwrap().flags = CellFlags::empty();
            }
        }
    }
    map
}

/// §24.9 test 2: a single convex corner in open ground, `r = 0.5`: the arc's waypoints lie at
/// `0.75` from the vertex, its chords keep `0.75 − ARC_CHORD_DIP`, and one anchor is widened.
/// Under `Uniform` the same corner is rounded at `0.55`.
#[test]
fn d_h8_an_open_corner_is_rounded_at_half_the_radius_more() {
    let map = blocked_map(30, &[(10, 10, 19, 19)]);
    let (start, goal) = (at(8.0, 12.0), at(13.0, 23.0));
    let corner = at(10.0, 20.0);
    let open = route_under(&map, (start, goal), SimScalar::HALF, OPEN_HALF);
    assert_eq!(open.widened, 1, "{open:?}");
    assert_eq!(
        open.turns,
        vec![(LatticePoint::cell_corner(10, 20), Side::Right)]
    );
    let rho = SimScalar::from_num(0.75);
    for w in &open.waypoints[1..open.waypoints.len() - 1] {
        assert!((w.distance(corner) - rho).abs() <= ON_CIRCLE, "{w:?}");
    }
    let (_, leg) = nearest_to(&open, corner);
    assert!(
        leg + ON_CIRCLE >= rho - sim_map::navmesh::funnel::ARC_CHORD_DIP,
        "{leg}"
    );
    let uniform = route_under(
        &map,
        (start, goal),
        SimScalar::HALF,
        sim_map::CornerRule::Uniform,
    );
    assert_eq!(uniform.widened, 0);
    let (point, _) = nearest_to(&uniform, corner);
    assert!((point - (SimScalar::HALF + CORNER_SAFETY_MARGIN)).abs() <= ON_CIRCLE);
}

/// The radius whose disc and two margins exceed a 2-cell gap by the least the raw grid allows:
/// `4r + 2 · CORNER_SAFETY_MARGIN = 2 + 2⁻³¹`, the widest gap below the line N1 draws.
fn n1_radius() -> SimScalar {
    let raw = (2 * SimScalar::ONE.raw() - 2 * CORNER_SAFETY_MARGIN.raw() + 3) / 4;
    SimScalar::from_raw(raw)
}

/// §24.9 test 3 (N1): through a gap of width `4r + 2 · CORNER_SAFETY_MARGIN` less a hair, the
/// route under `Open` is bit-identical to `Uniform`.
#[test]
fn d_h8_a_gap_too_narrow_for_two_files_is_routed_as_today() {
    let radius = n1_radius();
    assert!(radius * 4 + CORNER_SAFETY_MARGIN * 2 > SimScalar::from_num(2));
    let map = wall_with_gap(2);
    for (start, goal) in [
        (at(3.5, 2.5), at(14.5, 10.5)),
        (at(15.5, 2.5), at(4.5, 10.5)),
    ] {
        let open = route_under(&map, (start, goal), radius, OPEN_HALF);
        let uniform = route_under(&map, (start, goal), radius, sim_map::CornerRule::Uniform);
        assert!(!uniform.turns.is_empty(), "{uniform:?}");
        assert_eq!(open, uniform);
    }
}

/// §24.9 test 4 (N2): a gap of 2 cells, `r = 0.45`, so `4r + 0.1 < 2 < 5r`: the jamb a route
/// rounds is widened by exactly `⌊(2 − 4r) / 2⌋`, below the cap `r / 2`, and the room left
/// across the gap, `c − 2r − m`, still holds a second disc with the same margin.
#[test]
fn d_h8_a_two_file_gap_widens_its_jamb_by_half_the_spare_width() {
    let radius = SimScalar::from_num(0.45);
    let map = wall_with_gap(2);
    let width = SimScalar::from_num(2);
    let margin = SimScalar::from_raw((width - radius * 4).raw().div_euclid(2));
    assert!(margin > CORNER_SAFETY_MARGIN && margin < radius / 2);
    assert!(width - radius * 2 - margin >= radius * 2 + margin);
    let open = route_under(&map, (at(3.5, 2.5), at(14.5, 10.5)), radius, OPEN_HALF);
    assert!(open.widened >= 1, "{open:?}");
    for &(vertex, _) in &open.turns {
        let centre = at(f64::from(vertex.x) / 4.0, f64::from(vertex.y) / 4.0);
        let (point, _) = nearest_to(&open, centre);
        assert!(
            (point - (radius + margin)).abs() <= ON_CIRCLE,
            "{vertex:?}: {point}"
        );
    }
}

/// §24.9 test 5 (site A's shape): a one-cell cliff line whose tip `(29, 12)` the route rounds,
/// with a pocket wall 3 cells behind the turn (`x = 26`) and a far wall 4 cells across the
/// passage (`y = 16`), for `r = 0.75`: the pocket does not limit the tip (`m = r / 2`); with the
/// far wall 2 cells across the tip keeps `CORNER_SAFETY_MARGIN` and the route is today's.
#[test]
fn d_h8_the_pocket_behind_a_tip_does_not_limit_it_and_the_far_wall_does() {
    let radius = SimScalar::from_num(0.75);
    let (start, goal) = (at(30.5, 5.0), at(27.0, 15.0));
    let tip = at(29.0, 12.0);
    let line = (28, 2, 28, 11);
    let pocket = (25, 2, 25, 11);
    let four = blocked_map(40, &[line, pocket, (18, 16, 38, 16)]);
    let open = route_under(&four, (start, goal), radius, OPEN_HALF);
    assert_eq!(
        open.turns,
        vec![(LatticePoint::cell_corner(29, 12), Side::Left)]
    );
    assert_eq!(open.widened, 1, "{open:?}");
    let (point, _) = nearest_to(&open, tip);
    assert!(
        (point - (radius + radius / 2)).abs() <= ON_CIRCLE,
        "{point}"
    );
    let two = blocked_map(40, &[line, pocket, (18, 14, 38, 14)]);
    let goal = at(27.0, 13.0);
    let open = route_under(&two, (start, goal), radius, OPEN_HALF);
    let uniform = route_under(&two, (start, goal), radius, sim_map::CornerRule::Uniform);
    assert!(!uniform.turns.is_empty(), "{uniform:?}");
    assert_eq!(open, uniform);
}

/// The least distance from `point` to a leg of `route`, world units.
fn leg_distance(route: &sim_map::MeshRoute, point: SimVec2) -> SimScalar {
    route
        .waypoints
        .windows(2)
        .map(|pair| {
            let d = pair[1] - pair[0];
            let t =
                ((point - pair[0]).dot(d) / d.length_sq()).clamp(SimScalar::ZERO, SimScalar::ONE);
            point.distance(pair[0] + d * t)
        })
        .min()
        .unwrap()
}

/// §24.9 test 6, V4: the open corner `(10, 20)` of a 10 × 10 block (`r = 0.5`, nothing within
/// the flood's reach `4r + r = 2.5`, so `m = r / 2`) would put the leg after it within
/// `r + CORNER_SAFETY_MARGIN` of a corner of a one-cell pillar at `(12, 25)`, 5.4 from the
/// block's corner, that the uniform leg keeps clear: the widening is given back and the route is
/// today's. Without the pillar the same corner is widened.
#[test]
fn d_h8_a_widened_leg_that_would_graze_another_corner_is_given_back() {
    let radius = SimScalar::HALF;
    let (start, goal) = (at(8.0, 12.0), at(22.0, 34.0));
    let rho = radius + CORNER_SAFETY_MARGIN;
    let pillar_corners = [
        at(12.0, 25.0),
        at(13.0, 25.0),
        at(12.0, 26.0),
        at(13.0, 26.0),
    ];
    let nearest = |route: &sim_map::MeshRoute| {
        pillar_corners
            .iter()
            .map(|&c| leg_distance(route, c))
            .min()
            .unwrap()
    };
    let open_field = blocked_map(40, &[(10, 10, 19, 19)]);
    let widened = route_under(&open_field, (start, goal), radius, OPEN_HALF);
    assert_eq!(widened.widened, 1, "{widened:?}");
    assert!(
        nearest(&widened) < rho,
        "the widened leg keeps {}",
        nearest(&widened)
    );
    let pillared = blocked_map(40, &[(10, 10, 19, 19), (12, 25, 12, 25)]);
    let open = route_under(&pillared, (start, goal), radius, OPEN_HALF);
    let uniform = route_under(
        &pillared,
        (start, goal),
        radius,
        sim_map::CornerRule::Uniform,
    );
    assert_eq!(uniform.turns, widened.turns);
    assert!(
        nearest(&uniform) >= rho,
        "the uniform leg keeps {}",
        nearest(&uniform)
    );
    assert_eq!(open.widened, 0);
    assert_eq!(open, uniform);
}
