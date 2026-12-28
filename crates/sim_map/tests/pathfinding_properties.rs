//! Property tests for the clearance field and the mesh's reachability.
//!
//! # Responsibility
//! Checks laws that must hold on every map rather than on chosen examples: the distance
//! transform agrees with a brute-force oracle, clearance has no directional bias, and the mesh
//! finds a way ([`Pathfinder::reaches`]) symmetrically, repeatably, and exactly when the exact
//! disc oracle of `support/oracle.rs` finds a route.
//!
//! # How it fits
//! The clearance oracle in this file is deliberately simple and shares no code with the
//! linear-time transform it verifies. The route properties that stood here (legal legs, lengths
//! against the oracle) went with the mesh route search; what they said about existence stays.
//!
//! # Invariants
//! Maps are small, so the O(cells * walls) oracle stays cheap. Generated maps may be entirely
//! disconnected.

#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "indices into a 16x16 test map always fit in i64 and u32"
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/oracle.rs"]
mod oracle;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/arena.rs"]
mod arena;

#[path = "support/draw.rs"]
mod draw;
use draw::draw_index;

#[path = "support/radii.rs"]
mod radii;

use radii::{required_clearance, LARGE_RADIUS, MEDIUM_RADIUS, SMALL_RADIUS};

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, PathRequestWithVision, Pathfinder,
    CORNER_SAFETY_MARGIN,
};
use sim_types::{SimScalar, SimVec2};

const SIDE: u32 = 16;
const CELLS: usize = (SIDE as usize) * (SIDE as usize);

/// The proptest configuration of every property here: `cases` cases, failures recorded in
/// `pathfinding_properties.proptest-regressions` beside this file. Proptest's default,
/// `SourceParallel`, looks for the crate's `lib.rs` above the source file, which an integration
/// test under `tests/` never has, and warns on every failure before falling back to this file.
///
/// `SIM_MAP_PROPERTY_CASES=<n>` in the environment replaces `cases`, for a long soak of one
/// property by hand (`with_cases` would otherwise override proptest's own `PROPTEST_CASES`).
fn config(cases: u32) -> ProptestConfig {
    let cases = std::env::var("SIM_MAP_PROPERTY_CASES")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(cases);
    ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource(
            "proptest-regressions",
        ))),
        ..ProptestConfig::with_cases(cases)
    }
}

/// A blocked-cell mask with roughly one cell in `density` blocked.
fn obstacle_mask(density: u32) -> impl Strategy<Value = Vec<bool>> {
    vec((0..density).prop_map(|roll| roll == 0), CELLS)
}

fn build_map(blocked: &[bool]) -> Result<GameMap, TestCaseError> {
    let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(1)))
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
    for (cell, &is_blocked) in map.cells_mut().iter_mut().zip(blocked) {
        if is_blocked {
            cell.flags = CellFlags::empty();
        }
    }
    Ok(map)
}

fn centre(x: u32, y: u32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

/// One of the three sample body radii, by index.
fn tier(index: u8) -> SimScalar {
    match index {
        0 => SMALL_RADIUS,
        1 => MEDIUM_RADIUS,
        _ => LARGE_RADIUS,
    }
}

/// Every half-cell lattice point lying on a wall of a flat map.
fn wall_points(blocked: &[bool]) -> Vec<(i64, i64)> {
    let lattice = i64::from(2 * SIDE);
    let mut points = Vec::new();
    for offset in 0..=lattice {
        points.extend([
            (offset, 0),
            (offset, lattice),
            (0, offset),
            (lattice, offset),
        ]);
    }
    for (index, _) in blocked.iter().enumerate().filter(|(_, &cell)| cell) {
        let (x, y) = (
            index as i64 % i64::from(SIDE),
            index as i64 / i64::from(SIDE),
        );
        for offset_y in 0..=2 {
            for offset_x in 0..=2 {
                points.push((2 * x + offset_x, 2 * y + offset_y));
            }
        }
    }
    points
}

/// The toes of the four map-corner bevels of a flat map, in half-cell lattice units: each runs
/// between the two edge midpoints beside its map corner (plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3). A map of one level has no other convex
/// corner, whatever its walkability flags.
fn corner_toes() -> [((i64, i64), (i64, i64)); 4] {
    let s = i64::from(2 * SIDE);
    [
        ((0, 1), (1, 0)),
        ((s - 1, 0), (s, 1)),
        ((0, s - 1), (1, s)),
        ((s - 1, s), (s, s - 1)),
    ]
}

/// Sixteen times the squared distance, in squared half cells (so squared eighths of a cell),
/// from lattice point `p` to the unit diagonal segment `toe`, rounded down: exact, since the
/// squared distance to the segment's interior is `cross² / 2`.
fn toe_distance_eighths(p: (i64, i64), toe: ((i64, i64), (i64, i64))) -> i64 {
    let (a, b) = toe;
    let d = (b.0 - a.0, b.1 - a.1);
    let (ap, bp) = ((p.0 - a.0, p.1 - a.1), (p.0 - b.0, p.1 - b.1));
    let along = ap.0 * d.0 + ap.1 * d.1;
    let length = d.0 * d.0 + d.1 * d.1;
    if along <= 0 {
        16 * (ap.0 * ap.0 + ap.1 * ap.1)
    } else if along >= length {
        16 * (bp.0 * bp.0 + bp.1 * bp.1)
    } else {
        let cross = ap.0 * d.1 - ap.1 * d.0;
        16 * cross * cross / length
    }
}

/// Brute-force clearance of a cell, in eighths of a world unit: the best lattice point of the
/// cell, by its distance to the nearest wall point or map-corner toe.
fn oracle_clearance(walls: &[(i64, i64)], x: i64, y: i64) -> u8 {
    let mut best = 0;
    for offset_y in 0..=2 {
        for offset_x in 0..=2 {
            let (point_x, point_y) = (2 * x + offset_x, 2 * y + offset_y);
            let nearest_wall = walls
                .iter()
                .map(|&(wall_x, wall_y)| {
                    16 * ((wall_x - point_x).pow(2) + (wall_y - point_y).pow(2))
                })
                .min()
                .unwrap_or(0);
            let nearest_toe = corner_toes()
                .into_iter()
                .map(|toe| toe_distance_eighths((point_x, point_y), toe))
                .min()
                .unwrap_or(i64::MAX);
            best = best.max(nearest_wall.min(nearest_toe));
        }
    }
    u8::try_from(best.unsigned_abs().isqrt()).unwrap_or(u8::MAX)
}

proptest! {
    #![proptest_config(config(64))]

    /// The linear-time transform gives the same answer as checking every wall point.
    #[test]
    fn clearance_matches_brute_force_oracle(blocked in obstacle_mask(6)) {
        let map = build_map(&blocked)?;
        let pathfinder = Pathfinder::new(&map);
        let walls = wall_points(&blocked);
        for y in 0..SIDE {
            for x in 0..SIDE {
                prop_assert_eq!(
                    pathfinder.clearance_at(x, y),
                    oracle_clearance(&walls, i64::from(x), i64::from(y)),
                    "cell ({}, {})", x, y
                );
            }
        }
    }

    /// Blocked cells have zero clearance, and every open cell admits the smallest unit, except
    /// a map-corner cell: its bevel (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3)
    /// leaves its centre `1/(2√2)` from the toe, two eighths, when its neighbours are blocked.
    #[test]
    fn zero_clearance_means_exactly_blocked(blocked in obstacle_mask(4)) {
        let map = build_map(&blocked)?;
        let pathfinder = Pathfinder::new(&map);
        for (index, &is_blocked) in blocked.iter().enumerate() {
            let index = index as u32;
            let (x, y) = (index % SIDE, index / SIDE);
            let clearance = pathfinder.clearance_at(x, y);
            prop_assert_eq!(clearance == 0, is_blocked);
            let corner = (x == 0 || x == SIDE - 1) && (y == 0 || y == SIDE - 1);
            if !is_blocked {
                let required = if corner { 2 } else { required_clearance(SMALL_RADIUS) };
                prop_assert!(clearance >= required, "cell ({}, {}): {}", x, y, clearance);
            }
        }
    }

    /// Rotating a map half a turn rotates its clearance, so walls have no preferred side.
    #[test]
    fn clearance_has_no_directional_bias(blocked in obstacle_mask(5)) {
        let rotated: Vec<bool> = blocked.iter().rev().copied().collect();
        let forward = Pathfinder::new(&build_map(&blocked)?);
        let backward = Pathfinder::new(&build_map(&rotated)?);
        for y in 0..SIDE {
            for x in 0..SIDE {
                prop_assert_eq!(
                    forward.clearance_at(x, y),
                    backward.clearance_at(SIDE - 1 - x, SIDE - 1 - y)
                );
            }
        }
    }

    /// Reachability is symmetric: terrain has no one-way doors. Compared where both endpoints
    /// take the disc: a wedged start may be left (D-3) while the same point is refused as a goal.
    #[test]
    fn reachability_is_symmetric(
        blocked in obstacle_mask(5),
        start in (0..SIDE, 0..SIDE),
        goal in (0..SIDE, 0..SIDE),
        tier_index in 0_u8..3,
    ) {
        let map = build_map(&blocked)?;
        let mut pathfinder = Pathfinder::new(&map);
        let radius = tier(tier_index);
        let forward = mesh_request(centre(start.0, start.1), centre(goal.0, goal.1), radius);
        let backward = mesh_request(forward.goal, forward.start, radius);
        let fits = |pathfinder: &mut Pathfinder, at: SimVec2| {
            pathfinder.segment_is_passable(&map, &forward, at, at)
        };
        if fits(&mut pathfinder, forward.start) && fits(&mut pathfinder, forward.goal) {
            prop_assert_eq!(
                pathfinder.reaches(&map, &forward),
                pathfinder.reaches(&map, &backward)
            );
        }
    }

    /// Asking twice with reused buffers gives the same answers as a fresh pathfinder.
    #[test]
    fn repeated_queries_do_not_depend_on_buffer_history(
        blocked in obstacle_mask(8),
        first in (0..SIDE, 0..SIDE),
        second in (0..SIDE, 0..SIDE),
    ) {
        let map = build_map(&blocked)?;
        let mut reused = Pathfinder::new(&map);
        let distraction =
            mesh_request(centre(first.0, first.1), centre(second.0, second.1), SMALL_RADIUS);
        let target = mesh_request(distraction.goal, distraction.start, MEDIUM_RADIUS);
        let _discarded = reused.reaches(&map, &distraction);
        let _discarded = reused.nearest_reachable_point(&map, &distraction);
        let mut fresh = Pathfinder::new(&map);
        prop_assert_eq!(reused.reaches(&map, &target), fresh.reaches(&map, &target));
        prop_assert_eq!(
            reused.nearest_reachable_point(&map, &target),
            fresh.nearest_reachable_point(&map, &target)
        );
    }
}

/// Radii whose disc and safety-margin disc fit the same lattice gaps, with room to spare: no gap
/// width `sqrt(k)` lies in `[2r - 0.02, 2(r + margin) + 0.02]`, so a way exists at `r` exactly
/// when it does at `r + margin`, and no way squeezes through a slot a hair wider than the disc
/// (where floating-point tolerance, not geometry, would decide the oracle's answer).
fn radius_is_unambiguous(radius: f64) -> bool {
    let rho = radius + f64::from(CORNER_SAFETY_MARGIN.to_f32());
    (1..=64).all(|k: u32| {
        let gap = f64::from(k).sqrt();
        gap < 2.0 * radius - 0.02 || gap > 2.0 * rho + 0.02
    })
}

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

fn to_f64(p: SimVec2) -> (f64, f64) {
    (f64::from(p.x.to_f32()), f64::from(p.y.to_f32()))
}

/// Every cell centre with room for the padded disc, in index order.
fn roomy_centres(map: &GameMap, padded: &oracle::Oracle, rho: f64) -> Vec<SimVec2> {
    let mut out = Vec::new();
    for y in 0..map.height() {
        for x in 0..map.width() {
            let p = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            if map.terrain_step_is_connected((x, y), (x, y)) && padded.clearance(p) >= rho + 1e-6 {
                out.push(centre(x, y));
            }
        }
    }
    out
}

proptest! {
    #![proptest_config(config(24))]

    /// The mesh finds a way exactly when the exact oracle finds a route (sc2 pathfinding WP6,
    /// D-11), between cell centres with room for the padded disc, at radii where the disc and
    /// the padded disc fit the same gaps.
    #[test]
    fn a_way_exists_exactly_when_the_exact_oracle_finds_one(
        blocked in obstacle_mask(5),
        radius_steps in 0u32..=75,
        picks in vec((0usize..1000, 0usize..1000), 4),
    ) {
        let radius_f = 0.25 + f64::from(radius_steps) * 0.01;
        prop_assume!(radius_is_unambiguous(radius_f));
        let radius = SimScalar::from_num(radius_f);
        let rho = f64::from((radius + CORNER_SAFETY_MARGIN).to_f32());
        let map = build_map(&blocked)?;
        let padded = oracle::Oracle::new(oracle::walls_of(&map), rho);
        let centres = roomy_centres(&map, &padded, rho);
        prop_assume!(centres.len() >= 2);
        let mut pathfinder = Pathfinder::new(&map);
        for (a, b) in picks {
            let (start, goal) = (centres[a % centres.len()], centres[b % centres.len()]);
            let mesh = pathfinder.reaches(&map, &mesh_request(start, goal, radius));
            let reference = padded.shortest(to_f64(start), to_f64(goal));
            prop_assert_eq!(
                mesh.clone(),
                Ok(reference.is_some()),
                "{:?} -> {:?} at r {}: mesh {:?}, oracle {:?}",
                start, goal, radius_f, mesh, reference
            );
        }
    }

    /// Ways exist symmetrically and the answer repeats exactly, with reused or fresh buffers.
    #[test]
    fn ways_are_symmetric_and_repeatable(
        blocked in obstacle_mask(5),
        start in (0..SIDE, 0..SIDE),
        goal in (0..SIDE, 0..SIDE),
        radius_steps in 0u32..=75,
    ) {
        let map = build_map(&blocked)?;
        let radius = SimScalar::from_num(0.25 + f64::from(radius_steps) * 0.01);
        let (a, b) = (centre(start.0, start.1), centre(goal.0, goal.1));
        let mut pathfinder = Pathfinder::new(&map);
        let forward = pathfinder.reaches(&map, &mesh_request(a, b, radius));
        let backward = pathfinder.reaches(&map, &mesh_request(b, a, radius));
        // An invalid end is no answer about the way: a wedged start may be left (D-3) while the
        // same point is refused as a goal.
        if forward.is_ok() && backward.is_ok() {
            prop_assert_eq!(&forward, &backward);
        }
        let again = pathfinder.reaches(&map, &mesh_request(a, b, radius));
        let fresh = Pathfinder::new(&map).reaches(&map, &mesh_request(a, b, radius));
        prop_assert_eq!(&forward, &again);
        prop_assert_eq!(&forward, &fresh);
    }
}

/// Exact fits (plan `2026-11-19-funnel-fallbacks` Amendment 2): on 60 seeded maps, at radii 0.5
/// and 1.0, where a one-cell or two-cell gap is exactly as wide as the disc, the mesh finds a way
/// exactly when the exact oracle finds a route.
///
/// The oracle runs at `r - 10⁻⁵`, not at `r`: its float tolerance and one-degree arc samples
/// miss a passage exactly `2r` wide, and a hair less finds it.
#[test]
fn exact_fit_ways_agree_with_the_oracle() {
    use rand::{Rng, SeedableRng};
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x0e_8ac7_f175);
    let (mut ways, mut none) = (0_u32, 0_u32);
    let mut at_bevelled_corners = 0_u32;
    for map_index in 0..60_u32 {
        let radius_f = if map_index % 2 == 0 { 0.5 } else { 1.0 };
        let blocked: Vec<bool> = (0..CELLS)
            .map(|_| rng.gen_range::<i32, _>(0..6) == 0)
            .collect();
        let Ok(map) = build_map(&blocked) else {
            continue;
        };
        let radius = SimScalar::from_num(radius_f);
        let tight = oracle::Oracle::new(oracle::walls_of(&map), radius_f - 1e-5);
        let mut pathfinder = Pathfinder::new(&map);
        // The population drawn from is the cell centres where the disc fitted before the map's
        // corner cells were bevelled (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3),
        // so the sample is the one this test was written on: an open corner cell's centre fitted
        // a disc of 0.5 (tangent to both borders; the even maps) and never one of 1.0. Such a
        // centre lies `1/(2√2)` behind its bevel's toe now, so a pair that draws one is skipped
        // and counted.
        let mut fitting = Vec::new();
        for y in 0..SIDE {
            for x in 0..SIDE {
                let p = centre(x, y);
                let request = mesh_request(p, p, radius);
                let corner = (x == 0 || x == SIDE - 1) && (y == 0 || y == SIDE - 1);
                let fitted_before_the_bevel =
                    map_index % 2 == 0 && !blocked[(y * SIDE + x) as usize];
                if pathfinder.segment_is_passable(&map, &request, p, p)
                    || (corner && fitted_before_the_bevel)
                {
                    fitting.push(p);
                }
            }
        }
        if fitting.len() < 2 {
            continue;
        }
        for _ in 0..6 {
            let (start, goal) = (
                fitting[draw_index(&mut rng, fitting.len())],
                fitting[draw_index(&mut rng, fitting.len())],
            );
            let bevelled = |p: SimVec2| {
                let (x, y) = (p.x.saturating_to_u32(), p.y.saturating_to_u32());
                !map.convex_bevels(x, y).is_empty()
            };
            if bevelled(start) || bevelled(goal) {
                at_bevelled_corners += 1;
                continue;
            }
            let mesh = pathfinder.reaches(&map, &mesh_request(start, goal, radius));
            let reference = tight.shortest(to_f64(start), to_f64(goal));
            assert_eq!(
                mesh,
                Ok(reference.is_some()),
                "{start:?} -> {goal:?} at r {radius_f}: oracle {reference:?}"
            );
            if reference.is_some() {
                ways += 1;
            } else {
                none += 1;
            }
        }
    }
    eprintln!(
        "exact fits against the oracle: {ways} ways, {none} pairs without one; \
         {at_bevelled_corners} pairs at a bevelled corner cell skipped"
    );
    assert!(ways >= 200 && none >= 1, "{ways} ways, {none} without");
}

/// The map of the case macOS CI drew on 2026-12-28 (run 52209164759, commit e3b421c21), south row
/// first: a pocket (cells x 2 to 4, rows 1 to 3) whose only way out is the slot one cell high
/// under the wall cell (4, 1), along the map's south border.
const LOW_SLOT_ROWS: [&str; SIDE as usize] = [
    "##.............#",
    "##..#.......####",
    "##...#####...###",
    "###.#######..###",
    "###########..###",
    "###########..###",
    "########........",
    ".....#..........",
    ".....#..........",
    ".#..#..#......#.",
    "................",
    "...#....#.......",
    "...##....#......",
    ".#.....#.......#",
    "........#......#",
    "....#.......#..#",
];

/// B-258's family: a medium body (diameter 1.25) has no way out of the pocket of
/// [`LOW_SLOT_ROWS`] through its slot one cell high, with a one-cell structure standing at
/// (11, 1) and without it. Asked with the structure unknown, the flood does find a way, as the
/// removed route search did (it answered with portal midpoints): the structure's corner is the
/// apex of the triangle on the border edge, and the width test calls a corner the request does
/// not know unbounded, so with player knowledge the answer is a necessary condition only
/// ([`Pathfinder::reaches`] says so). That case is pinned here so a change of it is seen.
#[test]
fn a_slot_lower_than_the_disc_is_no_way_out() -> Result<(), TestCaseError> {
    let blocked: Vec<bool> = LOW_SLOT_ROWS
        .iter()
        .flat_map(|row| row.bytes().map(|cell| cell == b'#'))
        .collect();
    let bare = build_map(&blocked)?;
    let mut map = build_map(&blocked)?;
    map.place_structure(
        sim_types::EntityId(60_000),
        (11, 1),
        sim_map::StructureFootprint::square(1, 1),
    )
    .map_err(|error| TestCaseError::fail(error.to_string()))?;
    let plain = mesh_request(centre(3, 2), centre(11, 11), MEDIUM_RADIUS);
    let mut pathfinder = Pathfinder::new(&map);
    assert!(
        pathfinder.segment_is_passable(&map, &plain, plain.start, plain.start),
        "the disc fits at the start"
    );
    assert_eq!(pathfinder.reaches(&map, &plain), Ok(false));
    assert_eq!(Pathfinder::new(&bare).reaches(&bare, &plain), Ok(false));
    let unknown = vec![false; CELLS];
    let believing = PathRequestWithVision {
        known_structures: Some(unknown.as_slice()),
        ..plain
    };
    assert_eq!(pathfinder.reaches(&map, &believing), Ok(true));
    Ok(())
}
