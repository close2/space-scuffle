//! Property tests for the clearance field and the funnel path invariants.
//!
//! # Responsibility
//! Checks laws that must hold on every map rather than on chosen examples: the distance
//! transform agrees with a brute-force oracle, clearance has no directional bias, and every
//! path the search returns is legal, complete and no shorter than a straight line.
//!
//! # How it fits
//! All ground movement starts from these results. The oracle in this file is deliberately
//! simple and shares no code with the linear-time transform it verifies.
//!
//! # Invariants
//! Maps are small, so the O(cells * walls) oracle stays cheap. The navigation mesh's routes
//! (sc2 pathfinding WP6) are compared with the exact disc oracle of `support/oracle.rs`. Generated maps may be entirely
//! disconnected; properties that need a route are conditional on the search finding one.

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
    CellFlags, CliffLevel, GameMap, MapCell, MapError, PathRequest, PathRequestWithVision,
    Pathfinder, Side, CORNER_SAFETY_MARGIN,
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

/// Fallbacks from a wedged start that `funnel_paths_are_legal_and_no_shorter_than_a_straight_line`
/// exempted, counted across its cases.
static WEDGED_FALLBACKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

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

    /// Every returned path joins its endpoints through legal segments, and reporting is honest.
    /// A start where the disc does not fit may always be left (plan D-3), so its first leg is
    /// held to the predicate only when the disc fits at the start. A counted fallback to portal
    /// midpoints is exempt only from a wedged start (plan `2026-11-19-funnel-fallbacks` §9), and
    /// each exempted case is counted in the test's output. The maps carry seeded structures,
    /// every one known: the mesh search takes no player knowledge
    /// (`a_route_request_with_player_knowledge_is_refused`).
    #[test]
    fn funnel_paths_are_legal_and_no_shorter_than_a_straight_line(
        blocked in obstacle_mask(8),
        structures in vec((0..SIDE - 3, 0..SIDE - 3, 1_u8..4), 0..5),
        start in (0..SIDE, 0..SIDE),
        goal in (0..SIDE, 0..SIDE),
        tier_index in 0_u8..3,
    ) {
        let mut map = build_map(&blocked)?;
        for (id, &(x, y, size)) in (60_000_u32..).zip(&structures) {
            let footprint = sim_map::StructureFootprint::square(size, size);
            // A refused placement leaves the map as it was.
            let _refused = map.place_structure(sim_types::EntityId(id), (x, y), footprint);
        }
        let mut pathfinder = Pathfinder::new(&map);
        let request = mesh_request(centre(start.0, start.1), centre(goal.0, goal.1), tier(tier_index));
        let fallbacks = pathfinder.mesh_funnel_fallbacks();
        let found = pathfinder.find_path_with_vision(&map, &request);
        // A counted fallback through portal midpoints (plan D-6, R-2) is exempt from legality.
        let fell_back = pathfinder.mesh_funnel_fallbacks() != fallbacks;
        let start_fits =
            pathfinder.segment_is_passable(&map, &request, request.start, request.start);
        prop_assert!(!fell_back || !start_fits, "fallback from a fitting start: {:?}", request);
        if fell_back {
            let exempted = WEDGED_FALLBACKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            eprintln!("wedged-start fallback {exempted}: {request:?}");
        }
        if let Ok(path) = found {
            prop_assert_eq!(path.waypoints.first(), Some(&request.start));
            prop_assert_eq!(path.waypoints.last(), Some(&request.goal));
            // D-3: legs from a wedged start up to the first waypoint where the disc fits are held
            // to the predicate for the unit's centre only, as the search's own legality check
            // holds them. A turn rounded right beside the wedged start puts its first arc point
            // inside the disc's band along the wall that wedges it (the seed of record, start
            // (9, 12), radius 0.625).
            let centre_only = PathRequestWithVision {
                radius: SimScalar::ZERO,
                ..request
            };
            let mut wedged = true;
            let mut measured = SimScalar::ZERO;
            for pair in path.waypoints.windows(2) {
                measured += pair[0].distance(pair[1]);
                wedged = wedged
                    && !pathfinder.segment_is_passable(&map, &request, pair[0], pair[0]);
                let legal = if wedged {
                    pathfinder.segment_is_passable(&map, &centre_only, pair[0], pair[1])
                } else {
                    pathfinder.segment_is_passable(&map, &request, pair[0], pair[1])
                };
                prop_assert!(fell_back || legal, "illegal segment {:?} (wedged {})", pair, wedged);
            }
            prop_assert_eq!(measured, path.total_length);
            let straight = request.start.distance(request.goal);
            prop_assert!(path.total_length >= straight - SimScalar::from_num(0.001));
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
        let forward = PathRequest {
            start: centre(start.0, start.1),
            goal: centre(goal.0, goal.1),
            radius,
        };
        let backward = PathRequest {
            start: forward.goal,
            goal: forward.start,
            radius,
        };
        let fits = |pathfinder: &mut Pathfinder, at: SimVec2| {
            pathfinder.segment_is_passable(&map, &forward.into(), at, at)
        };
        if fits(&mut pathfinder, forward.start) && fits(&mut pathfinder, forward.goal) {
            prop_assert_eq!(
                pathfinder.find_path(&map, &forward).is_ok(),
                pathfinder.find_path(&map, &backward).is_ok()
            );
        }
    }

    /// Searching twice with reused buffers gives the same result as a fresh pathfinder.
    #[test]
    fn repeated_queries_do_not_depend_on_buffer_history(
        blocked in obstacle_mask(8),
        first in (0..SIDE, 0..SIDE),
        second in (0..SIDE, 0..SIDE),
    ) {
        let map = build_map(&blocked)?;
        let mut reused = Pathfinder::new(&map);
        let distraction = PathRequest {
            start: centre(first.0, first.1),
            goal: centre(second.0, second.1),
            radius: SMALL_RADIUS,
        };
        let target = PathRequest {
            start: distraction.goal,
            goal: distraction.start,
            radius: MEDIUM_RADIUS,
        };
        let _discarded = reused.find_path(&map, &distraction);
        let after_reuse = reused.find_path(&map, &target);
        let fresh = Pathfinder::new(&map).find_path(&map, &target);
        prop_assert_eq!(after_reuse.ok(), fresh.ok());
    }
}

/// Radii whose disc and safety-margin disc fit the same lattice gaps, with room to spare: no gap
/// width `sqrt(k)` lies in `[2r - 0.02, 2(r + margin) + 0.02]`, so a route exists at `r` exactly
/// when it does at `r + margin`, and no route squeezes through a slot a hair wider than the disc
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

/// Compares the mesh route with the oracle for one pair. Returns the ratio of the route's
/// tangent-and-arc length to the oracle's at `r + margin` (`None` when neither finds a route),
/// or a violated law. The route may be shorter than that oracle where its straight shortcut
/// passes within the margin of a corner, but never shorter than the oracle at `r` itself.
fn compare_with_oracle(
    map: &GameMap,
    pathfinder: &mut Pathfinder,
    tight: &oracle::Oracle,
    padded: &oracle::Oracle,
    (start, goal): (SimVec2, SimVec2),
    radius: SimScalar,
) -> Result<Option<f64>, String> {
    let rho = f64::from((radius + CORNER_SAFETY_MARGIN).to_f32());
    let (s, g) = (to_f64(start), to_f64(goal));
    let request = mesh_request(start, goal, radius);
    let mesh = pathfinder.find_route_mesh(map, &request);
    let reference = padded.shortest(s, g);
    let (route, reference) = match (mesh, reference) {
        (Err(_), None) => return Ok(None),
        (Ok(route), Some(reference)) => (route, reference),
        (mesh, reference) => {
            return Err(format!(
                "existence differs: mesh {mesh:?}, oracle {reference:?}"
            ));
        }
    };
    if route.fallback {
        // R-2's second outcome: the D-6 post-check refused the funnel route and the portal
        // midpoints were used. Counted by the share test; existence still had to agree.
        return Ok(Some(FALLBACK));
    }
    for pair in route.waypoints.windows(2) {
        if !pathfinder.segment_is_passable(map, &request, pair[0], pair[1]) {
            return Err(format!("leg {pair:?} fails the segment predicate"));
        }
    }
    let turns: Vec<((f64, f64), i8)> = route
        .turns
        .iter()
        .map(|&(p, side)| {
            (
                (
                    f64::from(p.to_sim().x.to_f32()),
                    f64::from(p.to_sim().y.to_f32()),
                ),
                if side == Side::Left { -1 } else { 1 },
            )
        })
        .collect();
    let polyline = f64::from(route.total_length.to_f32());
    let smooth = if turns.is_empty() {
        polyline
    } else {
        oracle::smooth_length(s, g, &turns, rho)
    };
    let floor = tight.shortest(s, g).unwrap_or(reference);
    if polyline < floor - 1e-3 {
        return Err(format!(
            "route {polyline} is shorter than the legal minimum {floor}"
        ));
    }
    Ok(Some(if reference > 0.0 {
        smooth / reference
    } else {
        1.0
    }))
}

/// The ratio reported for a route that fell back to portal midpoints.
const FALLBACK: f64 = -1.0;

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

fn is_no_path<T>(result: &Result<T, MapError>) -> bool {
    matches!(result, Err(MapError::NoPathFound { .. }))
}

proptest! {
    #![proptest_config(config(24))]

    /// The mesh finds a route exactly when the exact oracle does, its legs pass the segment
    /// predicate, it is never shorter than the legal minimum, and it is never more than
    /// [`MESH_RATIO_BOUND`] times the oracle's length (sc2 pathfinding WP6, D-11; the share
    /// within 1 % is measured by `mesh_route_lengths_are_within_one_percent_of_the_oracle`).
    #[test]
    fn mesh_routes_agree_with_the_exact_oracle(
        blocked in obstacle_mask(5),
        radius_steps in 0u32..=75,
        picks in vec((0usize..1000, 0usize..1000), 4),
    ) {
        let radius_f = 0.25 + f64::from(radius_steps) * 0.01;
        prop_assume!(radius_is_unambiguous(radius_f));
        let radius = SimScalar::from_num(radius_f);
        let rho = f64::from((radius + CORNER_SAFETY_MARGIN).to_f32());
        let map = build_map(&blocked)?;
        let walls = oracle::walls_of(&map);
        let tight = oracle::Oracle::new(walls.clone(), f64::from(radius.to_f32()));
        let padded = oracle::Oracle::new(walls, rho);
        let centres = roomy_centres(&map, &padded, rho);
        prop_assume!(centres.len() >= 2);
        let mut pathfinder = Pathfinder::new(&map);
        for (a, b) in picks {
            let pair = (centres[a % centres.len()], centres[b % centres.len()]);
            let ratio = compare_with_oracle(&map, &mut pathfinder, &tight, &padded, pair, radius)
                .map_err(TestCaseError::fail)?;
            if let Some(ratio) = ratio.filter(|&ratio| ratio != FALLBACK) {
                prop_assert!(ratio <= MESH_RATIO_BOUND, "{pair:?} at r {radius_f}: ratio {ratio}");
            }
        }
    }

    /// Mesh routes exist symmetrically and repeat exactly, with reused or fresh buffers.
    #[test]
    fn mesh_routes_are_symmetric_and_repeatable(
        blocked in obstacle_mask(5),
        start in (0..SIDE, 0..SIDE),
        goal in (0..SIDE, 0..SIDE),
        radius_steps in 0u32..=75,
    ) {
        let map = build_map(&blocked)?;
        let radius = SimScalar::from_num(0.25 + f64::from(radius_steps) * 0.01);
        let (a, b) = (centre(start.0, start.1), centre(goal.0, goal.1));
        let mut pathfinder = Pathfinder::new(&map);
        let forward = pathfinder.find_route_mesh(&map, &mesh_request(a, b, radius));
        let backward = pathfinder.find_route_mesh(&map, &mesh_request(b, a, radius));
        let endpoints_fit = |r: &Result<sim_map::MeshRoute, MapError>| {
            !matches!(r, Err(MapError::InvalidStart(_) | MapError::InvalidGoal(_)))
        };
        if endpoints_fit(&forward) && endpoints_fit(&backward) {
            prop_assert_eq!(is_no_path(&forward), is_no_path(&backward));
        }
        let again = pathfinder.find_route_mesh(&map, &mesh_request(a, b, radius));
        let fresh = Pathfinder::new(&map).find_route_mesh(&map, &mesh_request(a, b, radius));
        prop_assert_eq!(&forward, &again);
        prop_assert_eq!(&forward, &fresh);
    }
}

/// Hard bound of a mesh route's length over the oracle's. D-11 asks for 1.01; TA* with a
/// bounded anytime search can settle on a slightly longer channel, so 1.01 is held as a share
/// below (recorded deviation of WP6) and this bound catches real defects.
const MESH_RATIO_BOUND: f64 = 1.10;

/// Over a fixed set of seeded maps, radii and pairs, at least 95 % of mesh routes are within
/// 1 % of the oracle's length, none is beyond [`MESH_RATIO_BOUND`], none disagrees on
/// existence or fails a leg, and none falls back to portal midpoints: every endpoint has room
/// for the disc (plan `2026-11-19-funnel-fallbacks` WP4; before its D-2 and D-3, up to 2 % did).
///
/// No pull of any route ends at the refinement's round bound (plan
/// `2026-12-16-refine-cycle-closure` P-2, B-289).
#[test]
fn mesh_route_lengths_are_within_one_percent_of_the_oracle() {
    use rand::{Rng, SeedableRng};
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x0_7ac1e);
    let (mut within, mut total, mut worst, mut fallbacks) = (0u32, 0u32, 1.0f64, 0u32);
    let mut bound_hits = 0_u64;
    let mut maps = 0;
    while maps < 120 {
        let radius_f = 0.25 + f64::from(rng.gen_range::<u32, _>(0..=75)) * 0.01;
        if !radius_is_unambiguous(radius_f) {
            continue;
        }
        maps += 1;
        let blocked: Vec<bool> = (0..CELLS)
            .map(|_| rng.gen_range::<i32, _>(0..5) == 0)
            .collect();
        let Ok(map) = build_map(&blocked) else {
            continue;
        };
        let radius = SimScalar::from_num(radius_f);
        let rho = f64::from((radius + CORNER_SAFETY_MARGIN).to_f32());
        let walls = oracle::walls_of(&map);
        let tight = oracle::Oracle::new(walls.clone(), f64::from(radius.to_f32()));
        let padded = oracle::Oracle::new(walls, rho);
        let centres = roomy_centres(&map, &padded, rho);
        if centres.len() < 2 {
            continue;
        }
        let mut pathfinder = Pathfinder::new(&map);
        for _ in 0..6 {
            let pair = (
                centres[draw_index(&mut rng, centres.len())],
                centres[draw_index(&mut rng, centres.len())],
            );
            let outcome = compare_with_oracle(&map, &mut pathfinder, &tight, &padded, pair, radius);
            assert!(outcome.is_ok(), "{pair:?} at r {radius_f}: {outcome:?}");
            let ratio = outcome.ok().flatten();
            if let Some(ratio) = ratio {
                total += 1;
                fallbacks += u32::from(ratio == FALLBACK);
                within += u32::from(ratio != FALLBACK && ratio <= 1.01);
                worst = worst.max(ratio);
            }
        }
        bound_hits += pathfinder.mesh_refine_bound_hits();
    }
    let share = f64::from(within) / f64::from(total.max(1));
    eprintln!(
        "mesh against oracle: {within}/{total} within 1 %, worst ratio {worst:.4}, \
         {fallbacks} fallbacks, {bound_hits} pulls at the refinement's round bound"
    );
    assert_eq!(fallbacks, 0, "{fallbacks}/{total} fell back");
    assert_eq!(
        bound_hits, 0,
        "pulls at the refinement's round bound (P-2, B-289)"
    );
    assert!(worst <= MESH_RATIO_BOUND, "worst ratio {worst}");
    assert!(share >= 0.95, "only {within}/{total} within 1 %");
}

/// Plan `2026-11-19-funnel-fallbacks` WP4: routes for discs exactly as wide as whole-cell gaps
/// (r 0.5 and 1.0) on seeded maps, between cell centres where the disc fits. Every route is
/// legal with no fallback, none is shorter than the oracle's by more than 10⁻³, existence agrees,
/// and none is beyond [`MESH_RATIO_BOUND`]. Of the routes the zero-room retry produced
/// (`MeshRoute::zero_room`: no pull with a corner margin was legal, so the route is an exact fit),
/// at least 95 % are within 1 % of the oracle's length: stop rule 8's measure (plan Amendment 2).
/// Its arcs are bisected to a thirty-second of a turn, whose circumscribed factor 1.0032 keeps a
/// route of many corners within that bound. Routes that keep the margin are longer than this
/// margin-free oracle by design and are compared with it only from below. The six zero-room
/// routes beyond 1 % take another channel than the oracle's (TA*'s channel choice, evidence
/// WP4).
///
/// The oracle runs at `r - 10⁻⁵`, not at `r`: its float tolerance and one-degree arc samples
/// miss a passage exactly `2r` wide (the plan's §4.3 found it reporting 0.976 and 0.899 times
/// the mesh's length at `r`), and a hair less finds it. Routes with room for the margin keep it
/// round their corners, so they are compared with this margin-free oracle only from below.
///
/// No pull of any route ends at the refinement's round bound (plan
/// `2026-12-16-refine-cycle-closure` P-2, B-289).
#[test]
fn exact_fit_routes_agree_with_the_oracle() {
    use rand::{Rng, SeedableRng};
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x0e_8ac7_f175);
    let (mut routes, mut exact, mut within, mut worst) = (0u32, 0u32, 0u32, 1.0f64);
    let mut at_bevelled_corners = 0_u32;
    let mut bound_hits = 0_u64;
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
            let request = mesh_request(start, goal, radius);
            let bevelled = |p: SimVec2| {
                let (x, y) = (p.x.saturating_to_u32(), p.y.saturating_to_u32());
                !map.convex_bevels(x, y).is_empty()
            };
            if bevelled(start) || bevelled(goal) {
                at_bevelled_corners += 1;
                continue;
            }
            let mesh = pathfinder.find_route_mesh(&map, &request);
            let reference = tight.shortest(to_f64(start), to_f64(goal));
            let (Ok(route), Some(reference)) = (&mesh, reference) else {
                assert!(
                    mesh.is_err() && reference.is_none(),
                    "{start:?} -> {goal:?} at r {radius_f}: mesh {mesh:?}, oracle {reference:?}"
                );
                continue;
            };
            assert!(!route.fallback, "fallback at r {radius_f}: {route:?}");
            for pair in route.waypoints.windows(2) {
                assert!(
                    pathfinder.segment_is_passable(&map, &request, pair[0], pair[1]),
                    "leg {pair:?} at r {radius_f}"
                );
            }
            let length = f64::from(route.total_length.to_f32());
            assert!(
                length >= reference - 1e-3,
                "{start:?} -> {goal:?} at r {radius_f}: {length} shorter than {reference}"
            );
            routes += 1;
            if reference <= 0.0 {
                continue;
            }
            let ratio = length / reference;
            worst = worst.max(ratio);
            if route.zero_room {
                exact += 1;
                within += u32::from(ratio <= 1.01);
            }
        }
        bound_hits += pathfinder.mesh_refine_bound_hits();
    }
    eprintln!(
        "exact fits against the oracle: {routes} routes (worst ratio {worst:.4}), {within} of \
         {exact} zero-room routes within 1 %; {at_bevelled_corners} pairs at a bevelled corner \
         cell skipped; {bound_hits} pulls at the refinement's round bound"
    );
    assert_eq!(
        bound_hits, 0,
        "pulls at the refinement's round bound (P-2, B-289)"
    );
    assert!(
        routes >= 200 && exact >= 20,
        "{routes} routes, {exact} exact fits"
    );
    assert!(worst <= MESH_RATIO_BOUND, "worst ratio {worst}");
    assert!(
        within * 100 >= exact * 95,
        "only {within} of {exact} zero-room routes within 1 %"
    );
}

/// B-143's shrunk case (plan `2026-11-18-contour-footprints` Amendment 5, evidence §6e): the
/// route from (11.5, 12.5) to (6.5, 7.5) at radius 0.26 turns left round three collinear
/// corners, (11, 12), (8, 9) and (7, 8). The middle turn sweeps nothing, and the smooth length
/// once counted a whole circle for it (ratio 1.270); the route equals the oracle's.
#[test]
fn a_straight_pass_round_collinear_corners_sweeps_no_circle() -> Result<(), TestCaseError> {
    const MASK: [&str; 16] = [
        "......#....#....",
        ".#......##....#.",
        ".......##..##...",
        ".#.....#...#....",
        "..#.....##......",
        "#..#...#.....#..",
        ".##..#....#....#",
        "#....#.#....##..",
        ".....#..#......#",
        ".##..##.......#.",
        ".......#...#....",
        "#.#...#....##..#",
        "..#.............",
        "##...........#..",
        "..............#.",
        "#........#.#..##",
    ];
    let blocked: Vec<bool> = MASK
        .iter()
        .flat_map(|row| row.bytes().map(|c| c == b'#'))
        .collect();
    let map = build_map(&blocked)?;
    let radius = SimScalar::from_num(0.26);
    let rho = f64::from((radius + CORNER_SAFETY_MARGIN).to_f32());
    let walls = oracle::walls_of(&map);
    let tight = oracle::Oracle::new(walls.clone(), f64::from(radius.to_f32()));
    let padded = oracle::Oracle::new(walls, rho);
    let pair = (centre(11, 12), centre(6, 7));
    let mut pathfinder = Pathfinder::new(&map);
    let ratio = compare_with_oracle(&map, &mut pathfinder, &tight, &padded, pair, radius)
        .map_err(TestCaseError::fail)?;
    let Some(ratio) = ratio else {
        return Err(TestCaseError::fail(
            "the oracle and the mesh both find a route",
        ));
    };
    assert!((ratio - 1.0).abs() < 1e-9, "ratio {ratio}");
    let route = pathfinder
        .find_route_mesh(&map, &mesh_request(pair.0, pair.1, radius))
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
    // Lattice points are in quarter cells.
    let corners: Vec<(i32, i32, Side)> = route
        .turns
        .iter()
        .map(|&(p, side)| (p.x, p.y, side))
        .collect();
    assert_eq!(
        corners,
        [
            (44, 48, Side::Left),
            (32, 36, Side::Left),
            (28, 32, Side::Left)
        ],
        "the case still turns round three collinear corners"
    );
    Ok(())
}

/// The flat map of rows `rows`, north row first, `#` a blocked cell and `.` open ground.
fn map_of_rows(rows: &[&str; SIDE as usize]) -> Result<GameMap, TestCaseError> {
    let blocked: Vec<bool> = rows
        .iter()
        .rev()
        .flat_map(|row| row.bytes().map(|cell| cell == b'#'))
        .collect();
    build_map(&blocked)
}

/// Routes `start -> goal` for a disc of `radius` on `map`, knowing every structure, and fails on
/// a route with a leg the segment predicate refuses (B-259). `NoPathFound` is an answer, not a
/// failure.
fn assert_route_legal(
    map: &GameMap,
    (start, goal): (SimVec2, SimVec2),
    radius: SimScalar,
) -> Result<(), TestCaseError> {
    let request = mesh_request(start, goal, radius);
    let mut pathfinder = Pathfinder::new(map);
    prop_assert!(pathfinder.segment_is_passable(map, &request, start, start));
    let route = match pathfinder.find_route_mesh(map, &request) {
        Ok(route) => route,
        Err(MapError::NoPathFound { .. }) => return Ok(()),
        Err(error) => return Err(TestCaseError::fail(error.to_string())),
    };
    prop_assert!(
        !route.fallback,
        "fallback from a fitting start: {:?}",
        route
    );
    for leg in route.waypoints.windows(2) {
        prop_assert!(
            pathfinder.segment_is_passable(map, &request, leg[0], leg[1]),
            "leg {:?} fails the segment predicate: {:?}",
            leg,
            route
        );
    }
    Ok(())
}

/// B-259: `mesh_routes_agree_with_the_exact_oracle`'s shrunk case of the WP6 package gate
/// (seed `cc b496c5b0…`). Start (9.5, 1.5) and goal (7.5, 1.5) lie in one mesh triangle, and
/// `route` returned the straight leg for one triangle without the segment predicate: the leg
/// passes 0.5 below the blocked cell (8, 2), inside a disc of radius 0.6. The one-triangle
/// shortcut must hold the leg to the predicate and search when it fails.
#[test]
fn a_one_triangle_request_is_held_to_the_segment_predicate() -> Result<(), TestCaseError> {
    let map = map_of_rows(&[
        "##..#...........",
        ".....#..##......",
        ".##....#..#...##",
        "#...........#...",
        "................",
        "................",
        "..........#....#",
        "#............#..",
        "#....#..........",
        "..##....#.#.##..",
        ".#..##.#.......#",
        ".#.......#......",
        "........#.......",
        "........#...##..",
        "................",
        "#..............#",
    ])?;
    assert_route_legal(&map, (centre(9, 1), centre(7, 1)), SimScalar::from_num(0.6))
}

/// B-259, sweep case 74749 of plan `2026-11-19-partial-knowledge-funnel` WP6 (A3.6): all known,
/// r 0.625, (5.5, 2.5) -> (10.5, 1.5) in one triangle whose straight leg passes 0.588 from the
/// convex corner (6, 3) of the blocked cells (6, 3) and (7, 3).
#[test]
fn a_one_triangle_leg_past_a_corner_is_held_to_the_segment_predicate() -> Result<(), TestCaseError>
{
    let mut map = map_of_rows(&[
        "...#............",
        "................",
        "#........#......",
        ".#..............",
        "..#...........##",
        "........#.......",
        "................",
        "....#.......#...",
        "................",
        ".......#........",
        "#.........#.....",
        "#....#..........",
        "#.....##.....#..",
        ".#..........##..",
        "............#...",
        "..............#.",
    ])?;
    for (id, cell, size) in [(60_000, (5, 10), 1), (60_001, (5, 12), 3)] {
        map.place_structure(
            sim_types::EntityId(id),
            cell,
            sim_map::StructureFootprint::square(size, size),
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
    }
    assert_route_legal(&map, (centre(5, 2), centre(10, 1)), MEDIUM_RADIUS)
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

/// The mesh search takes no player knowledge (B-258's family). CI's request, a medium body
/// (diameter 1.25) leaving the pocket of [`LOW_SLOT_ROWS`] while a one-cell structure it does not
/// know stands at (11, 1), was answered with portal midpoints from a fitting start: the
/// structure's corner is the apex of the triangle on the border edge, the width test calls such
/// a corner unbounded, and so nothing compared the wall above the slot with the border below it.
/// There is no route. Asked with the structure unknown the search now refuses; asked plainly it
/// finds none, with the structure and without it.
#[test]
fn a_route_request_with_player_knowledge_is_refused() -> Result<(), TestCaseError> {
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
    let unknown = vec![false; CELLS];
    let believing = PathRequestWithVision {
        known_structures: Some(unknown.as_slice()),
        ..plain
    };
    let mut pathfinder = Pathfinder::new(&map);
    assert!(
        pathfinder.segment_is_passable(&map, &believing, plain.start, plain.start),
        "the disc fits at the start"
    );
    let refused = pathfinder.find_path_with_vision(&map, &believing);
    assert!(
        matches!(refused, Err(MapError::RouteWithPlayerKnowledge)),
        "{refused:?}"
    );
    let found = pathfinder.find_path_with_vision(&map, &plain);
    assert!(is_no_path(&found), "{found:?}");
    assert_eq!(pathfinder.mesh_funnel_fallbacks(), 0);
    let mut on_bare = Pathfinder::new(&bare);
    let found = on_bare.find_path_with_vision(&bare, &plain);
    assert!(is_no_path(&found), "{found:?}");
    assert_eq!(on_bare.mesh_funnel_fallbacks(), 0);
    Ok(())
}
