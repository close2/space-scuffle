//! The mesh queries of movement: the segment predicate, wall contact, and the flood with its two
//! readers, the nearest reachable point and whether a point is reached at all.
//!
//! # Responsibility
//! Answers, on one terrain class's navigation mesh and for a disc of the request's radius:
//! whether the disc may sweep a segment (plan `2026-11-09-sc2-pathfinding` D-7), where it touches
//! the edges that block it (plan `2026-11-11-contact-and-missiles` D-5), and which point nearest
//! a goal it can reach at all (a flood over the triangles with the width test of D-4).
//!
//! # How it fits
//! `Pathfinder::segment_is_passable`, `Pathfinder::wall_contact`,
//! `Pathfinder::nearest_reachable_point` and `Pathfinder::reaches` are thin wrappers over this
//! module. It finds no routes:
//! units walk by the route layer of `sim_core` (plan `2026-12-20-cleanroom-movement` WP-C10), and
//! the triangle A* with its radius funnel that once lived here is removed.
//!
//! # Invariants
//! - Every query is a pure function of the mesh and the request; the buffers of [`MeshSearch`]
//!   are scratch, cleared by the query that uses them, so no query allocates in steady state.
//! - The flood enters the start triangle whatever its width (a unit standing where its body does
//!   not fit may always leave, D-3); every later triangle passed through must admit the disc
//!   between its entry and exit edges.

use sim_types::{SimScalar, SimVec2};

use super::segment::{
    nearest_blocking_point, nearest_blocking_point_exhaustive, segment_clear, SegmentScratch,
    WallContact,
};
use super::{next, Access, NavMesh};
use crate::error::{MapError, Result};
use crate::grid::GameMap;
use crate::pathfinding::PathRequestWithVision;

/// The entry of the flood's start state: no edge was crossed to reach the start triangle.
const NO_EDGE: u8 = 3;

/// Reusable buffers of the mesh queries.
#[derive(Debug, Default)]
pub struct MeshSearch {
    /// Per triangle, the `(triangle, entry edge)` states the flood reached: bit `entry`, and bit
    /// [`NO_EDGE`] for the start.
    visits: Vec<u8>,
    /// The flood's stack of `(triangle, entry edge)` states.
    flood_stack: Vec<(u32, u8)>,
    /// Reachable cells of [`nearest_reachable_point`]: `(distance squared, cell index, x)`.
    candidates: Vec<(u64, u32, u32)>,
    pub(crate) segment: SegmentScratch,
}

/// Whether a disc of `request.radius` may sweep from `a` to `b` (D-7).
pub fn segment_is_passable(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    a: SimVec2,
    b: SimVec2,
) -> bool {
    const MAX_BOX_PRECHECK_SPAN: SimScalar = SimScalar::from_raw(4 << 32);
    let access = Access::new(mesh, map, request);
    // PERFORMANCE RATIONALE:
    // Why: Local steering (`probe_permits`) and engagement-ring probes (`disc_fits_at`) test short
    //      ground segments thousands of times per tick in 400-unit clashes, whereas a full-map
    //      route leg (`~108` cells) would make an `O(L^2)` bounding-box scan visit ~11,881 cells
    //      before falling through to the `O(L)` 1D `segment_clear` portal walk anyway.
    // What: Run the exact `contact_free_box` early-out only on all-known local segments spanning
    //       at most `MAX_BOX_PRECHECK_SPAN` (4 world units) per axis; longer route legs go
    //       straight to `segment_clear`.
    // Trade-off: Two axis-span comparisons before `contact_free_box`, preserving bit-identical
    //            passability (`contact_free_box` is strictly a sound `true` shortcut for
    //            `segment_clear`, verified in `wall_contact_tests.rs`).
    if access.is_all_known()
        && (a.x - b.x).abs() <= MAX_BOX_PRECHECK_SPAN
        && (a.y - b.y).abs() <= MAX_BOX_PRECHECK_SPAN
        && mesh.contact_free_box(map, a, b, request.radius)
    {
        return true;
    }
    segment_clear(mesh, &access, &mut search.segment, a, b, request.radius)
}

/// Where a disc of `request.radius` at `p` touches the edges that block `request`, or `None`
/// (plan `2026-11-11-contact-and-missiles` D-5; see [`nearest_blocking_point`]).
pub fn wall_contact(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    p: SimVec2,
) -> Option<WallContact> {
    let access = Access::new(mesh, map, request);
    // PERFORMANCE RATIONALE:
    // Why: Every moving ground body asks for its wall contact once or twice a tick; in the
    //      400-unit canyon scenario that is up to 800 floods per tick, most in open ground.
    // What: An exact early-out: if every cell the disc's bounding square touches is open with no
    //      blocking side (one look-up per cell of a per-cell table built with the mesh), no wall
    //      is within the radius and the flood is skipped. Only for all-known requests.
    // Trade-off: A second code path that must agree with the flood; a property test compares it
    //      with the exhaustive reference on both shipped maps, with and without structures.
    if access.is_all_known() && mesh.contact_free_near(map, p, request.radius) {
        return None;
    }
    nearest_blocking_point(mesh, &access, &mut search.segment, p, request.radius)
}

/// [`wall_contact`] from every blocking edge of the mesh, with no flood: its reference.
#[must_use]
pub fn wall_contact_exhaustive(
    mesh: &NavMesh,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    p: SimVec2,
) -> Option<WallContact> {
    let access = Access::new(mesh, map, request);
    nearest_blocking_point_exhaustive(mesh, &access, p, request.radius)
}

/// Marks every triangle a disc of `radius` reaches from `start` (width test included) in
/// `search.visits` (1 = reached).
fn flood(
    search: &mut MeshSearch,
    mesh: &NavMesh,
    access: &Access<'_>,
    start: u32,
    radius: SimScalar,
) {
    // A triangle may be reached through each of its three edges; each (triangle, entry) state is
    // expanded once. Bit `entry` of `visits` records the state, bit 3 the start.
    search.visits.clear();
    search.visits.resize(mesh.triangle_count(), 0);
    let mut stack = std::mem::take(&mut search.flood_stack);
    stack.clear();
    stack.push((start, NO_EDGE));
    search.visits[start as usize] = 1 << NO_EDGE;
    while let Some((t, entry)) = stack.pop() {
        for k in 0..3 {
            if usize::from(entry) == k || mesh.edge_blocks(t, k, |x| access.open(x)) {
                continue;
            }
            if entry != NO_EDGE
                && !access
                    .width(t, 3 - usize::from(entry) - k)
                    .admits_diameter(radius)
            {
                continue;
            }
            let child = mesh.triangle_neighbors(t)[k];
            let q = mesh.triangle_vertices(t)[next(k)];
            let child_entry = mesh
                .triangle_vertices(child)
                .iter()
                .position(|&v| v == q)
                .map_or(0, next);
            let bit = 1u8 << child_entry;
            if search.visits[child as usize] & bit == 0 {
                search.visits[child as usize] |= bit;
                stack.push((child, u8::try_from(child_entry).unwrap_or(NO_EDGE)));
            }
        }
    }
    search.flood_stack = stack;
}

/// Whether a disc of `request.radius` standing at `request.start` can come to `request.goal`:
/// the flood of [`nearest_reachable_point`] reaches the goal's triangle, and the disc fits at
/// the goal. `Ok(true)` at once when the disc may sweep the straight segment.
///
/// It says that a way exists, not which: no unit walks by it. With player knowledge in the
/// request, a corner of a structure the request does not know bounds nothing, so the width test
/// is then a necessary condition only ([`NavMesh::width_at`]).
///
/// # Errors
/// [`MapError::InvalidStart`] if the start is off the mesh or in a triangle the request may not
/// enter; [`MapError::InvalidGoal`] likewise for the goal, or when the disc does not fit there.
pub fn reaches(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
) -> Result<bool> {
    let access = Access::new(mesh, map, request);
    let (from, to, radius) = (request.start, request.goal, request.radius);
    let start = mesh
        .locate(from)
        .filter(|&t| access.open(t))
        .ok_or(MapError::InvalidStart(from))?;
    let goal = mesh
        .locate(to)
        .filter(|&t| access.open(t))
        .ok_or(MapError::InvalidGoal(to))?;
    if !segment_clear(mesh, &access, &mut search.segment, to, to, radius) {
        return Err(MapError::InvalidGoal(to));
    }
    if segment_clear(mesh, &access, &mut search.segment, from, to, radius) {
        return Ok(true);
    }
    flood(search, mesh, &access, start, radius);
    Ok(search.visits[goal as usize] != 0)
}

/// The point nearest `request.goal` that the unit can reach, on the mesh: the centre of the
/// reachable cell nearest the goal cell (ties to the lowest cell index) where the disc fits, so
/// every unit of one region gets the same point. `None` when that is the unit's own cell.
///
/// # Errors
/// [`MapError::InvalidStart`] if the start is off the map or in a closed triangle;
/// [`MapError::InvalidGoal`] if the goal is off the map.
pub fn nearest_reachable_point(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
) -> Result<Option<SimVec2>> {
    let access = Access::new(mesh, map, request);
    let start = mesh
        .locate(request.start)
        .filter(|&t| access.open(t))
        .ok_or(MapError::InvalidStart(request.start))?;
    let start_cell = map
        .world_to_cell(request.start)
        .map_err(|_| MapError::InvalidStart(request.start))?;
    let goal = map
        .world_to_cell(request.goal)
        .map_err(|_| MapError::InvalidGoal(request.goal))?;
    flood(search, mesh, &access, start, request.radius);
    let mut candidates = std::mem::take(&mut search.candidates);
    candidates.clear();
    for y in 0..map.height() {
        for x in 0..map.width() {
            let centre = map.cell_to_world_center(x, y)?;
            if mesh
                .locate(centre)
                .is_some_and(|t| search.visits[t as usize] != 0)
            {
                let (dx, dy) = (u64::from(x.abs_diff(goal.0)), u64::from(y.abs_diff(goal.1)));
                candidates.push((dx * dx + dy * dy, y * map.width() + x, x));
            }
        }
    }
    candidates.sort_unstable();
    let mut found = None;
    for &(_, index, x) in &candidates {
        let y = index / map.width();
        let centre = map.cell_to_world_center(x, y)?;
        if segment_clear(
            mesh,
            &access,
            &mut search.segment,
            centre,
            centre,
            request.radius,
        ) {
            found = ((x, y) != start_cell).then_some(centre);
            break;
        }
    }
    search.candidates = candidates;
    Ok(found)
}
