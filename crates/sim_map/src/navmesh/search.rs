//! Triangle A* (TA*, Demyen and Buro 2006) over the navigation mesh (plan D-5), and the mesh
//! queries built on it: routes, the nearest reachable point, and the segment predicate.
//!
//! # Responsibility
//! Finds a channel of triangles from the start to the goal that a disc of the request's radius
//! can traverse (the width test of D-4 at every triangle passed through), pulls the route through
//! it with the radius funnel (D-6), and validates every leg with the segment predicate (D-7).
//!
//! # How it fits
//! `Pathfinder::find_path_with_vision`, `Pathfinder::segment_is_passable` and
//! `Pathfinder::nearest_reachable_point` are thin wrappers over this module; since WP9 every
//! route, every route check and every unreachable-goal answer of the simulation comes from it.
//!
//! # Invariants
//! - Search nodes are paths, not triangles (TA*): a triangle may be reached along several
//!   channels, never twice on one channel. `g` is the largest of three lower bounds on a route
//!   of the channel to the entry edge: the straight distance from the start, each of up to eight
//!   ancestors' `g` plus the distance between the two edges, and the channel's point geodesic
//!   (plan `2026-11-20-tastar-budget` D-1: the shortest point path from the start through the
//!   channel's portals to its last bend, plus the distance from that bend to the edge). `h` is the
//!   distance from the goal to the entry edge. All are admissible: every pull of the channel
//!   crosses its portals in order, inside every portal end except a clampable one (a free vertex
//!   within `r + CORNER_SAFETY_MARGIN` of an obstacle vertex, which the radius funnel may clamp
//!   outwards), and the point funnel gives a clampable end no side.
//! - Each node carries the point funnel of its channel (apex, path length, two sides), so a
//!   child's bound costs one funnel step; the funnel is equal to the one recomputed from the
//!   start through the node's portals.
//! - The first channel to reach the goal sets the incumbent (its funnel length), and a shorter
//!   one replaces it. The search ends when no open node's `f` is below the incumbent (S11's own
//!   termination, plan `2026-11-20-tastar-budget` D-2); there is no expansion budget.
//! - **Dominance** (plan `2026-12-14-partial-knowledge-navigation` D-2): a node popped at a
//!   (triangle, entry edge) state is not expanded when an arrival already expanded there through
//!   the same apex of the clearance funnel (and, unless the node is covered, the same channel
//!   since the apex) is no worse: its clearance path to every point of the entry edge is no
//!   longer, so every continuation of the node is matched by one no longer. The start node and
//!   pinched nodes are never compared, and a *relaxed* node (one whose channel has a clampable
//!   end, which its clearance funnel leaves out) may be dominated but never dominates
//!   (Amendment 2 part 2). The legal-only search applies no dominance (Amendment 2 part 1): it
//!   ranks channels by legality first, and a dominated channel may be the only legal one.
//! - The work is bounded by the ceiling (D-3): every expansion is one of the first
//!   [`NAV_TA_STAR_STATE_EXPANSIONS`] that dominance admits at its (triangle, entry edge) state, so
//!   a pass expands at most `3 × NAV_TA_STAR_STATE_EXPANSIONS × T` nodes for a mesh of `T`
//!   triangles, each pushing at most two children. A pass whose ceiling discards an arrival is
//!   counted in [`MeshSearch::ceiling_passes`], and in [`MeshSearch::uncertified`] unless its
//!   route is no longer than the least bound discarded. A lane-restricted search counts per
//!   (state, word), and its words are the prefixes of the target extended by at most `K` letters,
//!   at most `(|target| + 1) · (2H)^K` of them for `H` cuts (plan `2026-11-10-group-routing` D-5),
//!   which multiplies that bound.
//! - Ties break on `(f, triangle, node)`; every container is a `Vec` or `BinaryHeap` filled in
//!   index order, so the result is a pure function of the mesh and the request.
//! - A route is attempted in a fixed order, each step only when every earlier one gave no legal
//!   route: TA* and its pull; TA* again with the start and goal reach checks; the pinned pull;
//!   the fitted-margin pulls; the zero-room pulls; TA* once more taking only channels whose pull
//!   is legal (plan `2026-11-20-tastar-budget` D-3); and last the portal midpoints of the first
//!   channel, counted in [`MeshSearch::fallbacks`].
//! - The start triangle is entered whatever its width (D-3); every later triangle passed through
//!   must admit the disc between its entry and exit edges.
//! - A vertex at which no edge blocks the request (a free vertex, such as a corner of a structure
//!   the request does not know) bounds nothing: the width test treats it as unbounded, the funnel
//!   pulls it as a point, and the fitted retry's channel width leaves it out (plan
//!   `2026-11-19-partial-knowledge-funnel` D-1, D-5).
//! - **Open corners** (rule `D-H8`, plan `2026-11-28-unified-crowd-horizon` §24.4–§24.5), only
//!   under `CornerRule::Open`: a legal route of a full-margin pull (TA*'s, the pinned retry's or
//!   the legal-only search's; never a fitted, zero-room or midpoint route) is re-emitted with
//!   each rounded, non-free vertex `v` at `r + m(v)`, `m(v) = min(cap, max(CORNER_SAFETY_MARGIN,
//!   ⌊(c(v) − 4r) / 2⌋))`, `c(v)` the distance to the nearest blocking edge in the half-plane where
//!   the route passes `v`, and a run of vertices rounded on one side taking its least margin. The
//!   channel, anchors, sides and turns are the pull's (N4); `m ≥ CORNER_SAFETY_MARGIN` (N3); a
//!   passage narrower than `4r + 2 · CORNER_SAFETY_MARGIN` is routed bit for bit as under
//!   `CornerRule::Uniform` (N1); a widened corner leaves at least `2r + m` across (N2). Every
//!   widened offset is validated (the tangents exist, the anchors turn with their sides, the
//!   changed legs pass the segment predicate at `r` and keep `r + CORNER_SAFETY_MARGIN` from every
//!   vertex the route does not round, a lane route keeps its word) or its run is given back, at
//!   most once per run, so the stage ends, at worst with the pull's own route.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use sim_types::{SimScalar, SimVec2};

use super::cdt::NONE;
use super::clearance::{Arrival, ClearanceFunnel, Fronts};
use super::funnel::{
    arc_middle_at, emit_waypoints, is_free, leg_keeps_clearance, portal_midpoints,
    pull_free_vertices, pull_items, radius_funnel, tangent_exists, turns_with_side, Anchor,
    Emission, FunnelRoute, FunnelScratch, Obstacles, PullStrategy, Radii, Side, ARC_CHORD_DIP,
    ZERO_ROOM_SLACK,
};
use super::lanes::{LaneCuts, LaneScratch, LaneWord, WORD_ROOT};
use super::predicates::LatticePoint;
use super::predicates::{lattice_distance_sq, lattice_point_segment_width, SquaredWidth};
use super::segment::{
    blocking_contacts_within as collect_blocking_contacts,
    blocking_contacts_within_exhaustive as collect_blocking_contacts_exhaustive,
    blocking_segments_within as collect_blocking_segments, nearest_blocking_in_half_plane,
    nearest_blocking_point, nearest_blocking_point_exhaustive, obstacle_vertices_near,
    segment_clear, SegmentScratch, WallContact, WallSegment,
};
use super::{next, prev, Access, NavMesh};
use crate::error::{MapError, Result};
use crate::grid::GameMap;
use crate::pathfinding::{CornerRule, PathRequestWithVision, CORNER_SAFETY_MARGIN};

/// Thousandths in a whole: the denominator of [`CornerRule::Open`]'s `per_radius_permille`.
const PERMILLE: u16 = 1000;

/// The most arrivals a TA* pass expands at one (triangle, entry edge) state, per lane word in a
/// restricted search: the ceiling of plan `2026-12-14-partial-knowledge-navigation` D-3 (as
/// restated by its Amendment 1). Arrivals the dominance rule (D-2) prunes do not count; the first
/// arrival at a state is always expanded, so no reachable state is missed.
///
/// Its value is the largest of 16, 32, 64, 128, 256 and 512 whose cost stays within the per-row
/// throughput bar (S-N5) on every row S-N5 names, measured on this tree (Amendment 1).
pub const NAV_TA_STAR_STATE_EXPANSIONS: u16 = 512;

const NO_EDGE: u8 = 3;

#[derive(Debug, Clone, Copy)]
struct Node {
    triangle: u32,
    /// Local index of the entry edge in `triangle`, or [`NO_EDGE`] for the start.
    entry: u8,
    /// Local index, in the parent's triangle, of the edge this node was entered through.
    via: u8,
    parent: u32,
    g: SimScalar,
    h: SimScalar,
    /// Interned lane word of the node's portal-midpoint polyline ([`WORD_ROOT`] when the search
    /// is not restricted to a lane).
    word: u32,
    /// Portals crossed from the start: 0 for the start node, its parent's plus one otherwise.
    depth: u32,
    /// The point funnel through the node's channel, up to and including its entry portal (D-1
    /// of plan `2026-11-20-tastar-budget`).
    // PERFORMANCE RATIONALE:
    // Why: The channel bound is read for every child, and recomputing the funnel from the start
    //      is O(depth) per child: +11.8 % instructions on the showcase throughput scenario.
    // What: Each node carries its funnel state, and a child advances it by its one entry portal;
    //      only when the apex moves are the portals since the new apex re-read from the ancestors.
    // Trade-off: Three points, a length and three depths more per node, and a re-read of the
    //      portals since the apex when it moves.
    funnel: PointFunnel,
    /// The clearance funnel through the node's channel, up to and including its entry portal
    /// (D-1 of plan `2026-12-14-partial-knowledge-navigation`): the disc's model path, which the
    /// dominance rule (D-2) compares at a state. Not part of `g`.
    // PERFORMANCE RATIONALE:
    // Why: Dominance compares the cost of two channels to every point of an edge, and recomputing
    //      a disc funnel from the start costs O(depth) per child.
    // What: Each node carries its clearance funnel and advances it by its one entry portal. Only
    //      the portals since the apex are re-read, and only when the apex moves. The channel since
    //      the apex is an interned id (`MeshSearch::apex_trie`), not a list.
    // Trade-off: About 150 bytes more per node, a tangent per portal end and per bend, and one
    //      trie entry per node.
    clearance: ClearanceFunnel,
}

/// A portal of the point funnel (D-1 of plan `2026-11-20-tastar-budget`) and of the clearance
/// funnel (D-1 of plan `2026-12-14-partial-knowledge-navigation`): its ends, left and right as the
/// route crosses it, and whether each end constrains the funnels.
#[derive(Debug, Clone, Copy)]
pub(super) struct BoundPortal {
    /// The left end, in world units.
    pub(super) left: SimVec2,
    /// The right end, in world units.
    pub(super) right: SimVec2,
    /// Whether the left end bounds the funnels (false for a clampable end, see
    /// `MeshSearch::classify`).
    pub(super) left_bounds: bool,
    /// Whether the right end bounds the funnels.
    pub(super) right_bounds: bool,
    /// The mesh vertex at the left end ([`NONE`] in tests that build portals from points).
    pub(super) left_vertex: u32,
    /// The mesh vertex at the right end.
    pub(super) right_vertex: u32,
    /// The offset sign the clearance funnel gives the left end (`funnel::sigma`): `-1`, a circle
    /// passed counter-clockwise, or `0` for a free vertex (no edge at it blocks the request), a
    /// point.
    pub(super) left_sigma: i32,
    /// The offset sign of the right end: `1`, a circle passed clockwise, or `0` for a free vertex.
    pub(super) right_sigma: i32,
}

/// The point funnel (Simple Stupid Funnel, Mononen) through a node's channel, start first: the
/// shortest point path from the start through the portals, cut at its last bend, and the two
/// sides of the funnel beyond it. Depths count portals from the start (the start is depth 0).
///
/// It is a separate, point-only funnel, not the radius funnel of `funnel.rs`: that one pulls a
/// disc round shrunk portals and circles, and only once per channel that reaches the goal; this
/// one is advanced at every node, so it holds a lower bound on every pull of the channel and
/// costs one step per child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PointFunnel {
    /// The last bend of the shortest point path (the start until the path bends).
    apex: SimVec2,
    /// Length of the shortest point path from the start to `apex`, in world units.
    length: SimScalar,
    /// Depth of the portal whose end is `apex`.
    apex_depth: u32,
    left: SimVec2,
    left_depth: u32,
    right: SimVec2,
    right_depth: u32,
}

impl PointFunnel {
    /// The funnel of the start node: apex and both sides at `start`.
    fn at(start: SimVec2) -> Self {
        Self {
            apex: start,
            length: SimScalar::ZERO,
            apex_depth: 0,
            left: start,
            left_depth: 0,
            right: start,
            right_depth: 0,
        }
    }

    /// Moves the apex to a side point at `depth`, `distance` further along the path.
    fn bend(&mut self, point: SimVec2, depth: u32) {
        self.length += self.apex.distance(point);
        self.apex = point;
        self.apex_depth = depth;
        (self.left, self.left_depth) = (point, depth);
        (self.right, self.right_depth) = (point, depth);
    }

    /// Advances the funnel through `portals`, the first of which is at depth `first`.
    ///
    /// A portal end that bounds narrows its side when it lies inside the funnel; when it crosses
    /// the other side, the apex moves to that side and the portals after it are taken again.
    /// The tests are inclusive (`>= 0` to narrow, `<= 0` not to cross): a portal end on the line
    /// of the other side does not move the apex (T4 of the plan, a start on the first portal's
    /// line). Returns false when the apex moved to a side set before `portals`: the state then
    /// holds the new apex, and the caller advances it again through every portal after the apex.
    fn advance(&mut self, portals: &[BoundPortal], first: u32) -> bool {
        let zero = SimScalar::ZERO;
        let mut i = 0;
        while let Some(portal) = portals.get(i) {
            let depth = first + u32::try_from(i).unwrap_or(u32::MAX - first);
            let apex = self.apex;
            if portal.right_bounds && (self.right - apex).cross_2d(portal.right - apex) >= zero {
                if apex == self.right || (self.left - apex).cross_2d(portal.right - apex) <= zero {
                    (self.right, self.right_depth) = (portal.right, depth);
                } else {
                    self.bend(self.left, self.left_depth);
                    let Some(next) = self.apex_depth.checked_sub(first) else {
                        return false;
                    };
                    i = next as usize + 1;
                    continue;
                }
            }
            let apex = self.apex;
            if portal.left_bounds && (self.left - apex).cross_2d(portal.left - apex) <= zero {
                if apex == self.left || (self.right - apex).cross_2d(portal.left - apex) >= zero {
                    (self.left, self.left_depth) = (portal.left, depth);
                } else {
                    self.bend(self.right, self.right_depth);
                    let Some(next) = self.apex_depth.checked_sub(first) else {
                        return false;
                    };
                    i = next as usize + 1;
                    continue;
                }
            }
            i += 1;
        }
        true
    }

    /// A lower bound on the length of any route through the funnel's channel from the start to
    /// the edge `[a, b]` beyond its last portal: the path to the apex, then straight to the edge.
    fn bound_to(&self, a: SimVec2, b: SimVec2) -> SimScalar {
        self.length + point_segment_distance(self.apex, a, b)
    }
}

/// A route found on the mesh, with what the search learned on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshRoute {
    /// Waypoints in world units, start first and goal last.
    pub waypoints: Vec<SimVec2>,
    /// Sum of the leg lengths, in world units.
    pub total_length: SimScalar,
    /// The channel vertices the route turns around, with the side it passes them on.
    pub turns: Vec<(LatticePoint, Side)>,
    /// Whether a funnel leg failed the segment predicate and the portal midpoints were used.
    pub fallback: bool,
    /// Whether the zero-room retry (plan `2026-11-19-funnel-fallbacks` D-2) produced the route:
    /// every pull with a corner margin failed, and the route passes a pinch with no room to
    /// spare. A diagnostic, read by the tests that hold these routes to the oracle (Amendment 2).
    pub zero_room: bool,
    /// Search nodes expanded.
    pub expansions: u32,
    /// Whether the route's first leg is a departure from inside the rounding circle of the first
    /// corner it rounds (plan `2026-12-03-movement-work-on-solver` Amendment 3, D-A3). A
    /// diagnostic for the movement's route events; it never changes the waypoints.
    pub departed: bool,
    /// How many corners rule `D-H8` rounds wider than `r + CORNER_SAFETY_MARGIN` (plan
    /// `2026-11-28-unified-crowd-horizon` §24.5 W6): 0 under [`CornerRule::Uniform`] and wherever
    /// no corner is open. A diagnostic; the waypoints are the widened route's.
    pub widened: u32,
}

/// Reusable buffers of rule `D-H8`'s re-emission (plan `2026-11-28-unified-crowd-horizon` §24.5).
#[derive(Debug, Default)]
struct WidenScratch {
    /// The free vertices of the route's channel, sorted (D-1), and their judged list.
    free: Vec<u32>,
    judged: Vec<u32>,
    /// The pull's items (the start, the portals, the goal), the refinement's candidates for V4.
    items: Vec<(Anchor, Anchor)>,
    /// Per anchor: its margin `m_j` in world units (`CORNER_SAFETY_MARGIN` where not open).
    margins: Vec<SimScalar>,
    /// Per anchor: the index of its run's first anchor (consecutive non-free vertices on one
    /// side), or `usize::MAX` for an anchor with no circle.
    runs: Vec<usize>,
    /// Per anchor: its circle's radius `r + m_j` for the current round.
    radii: Vec<SimScalar>,
    /// Per waypoint of the current re-emission: the anchor it belongs to.
    owners: Vec<usize>,
}

/// An entry of `MeshSearch::apex_trie`: the channel of its parent entry followed by `triangle`.
#[derive(Debug, Clone, Copy)]
struct ApexTrieEntry {
    triangle: u32,
    /// The first entry that extends this one, or [`NONE`].
    first_child: u32,
    /// The next entry with the same parent, or [`NONE`].
    next_sibling: u32,
}

/// The empty channel's entry in `MeshSearch::apex_trie`.
const APEX_TRIE_ROOT: u32 = 0;

/// Reusable buffers of the mesh queries.
#[derive(Debug, Default)]
pub struct MeshSearch {
    nodes: Vec<Node>,
    open: BinaryHeap<Reverse<(i64, u32, u32)>>,
    /// The dominance fronts and per-state expansions of the current TA* pass (D-2, D-3 of plan
    /// `2026-12-14-partial-knowledge-navigation`).
    fronts: Fronts,
    /// Per triangle, the entry edges by which [`nearest_reachable_point`]'s flood reached it.
    visits: Vec<u8>,
    portals: Vec<(u32, u32)>,
    /// Flood stack of [`nearest_reachable_point`]: `(triangle, entry edge)` states.
    flood_stack: Vec<(u32, u8)>,
    /// Reachable cells of [`nearest_reachable_point`]: `(distance squared, cell index, x)`.
    candidates: Vec<(u64, u32, u32)>,
    pub(crate) segment: SegmentScratch,
    /// Buffers of the funnel's refinement (plan `2026-11-19-funnel-fallbacks` D-3).
    funnel: FunnelScratch,
    /// Word trie and word-keyed visit lists of the lane-restricted search (D-5 of plan
    /// `2026-11-10-group-routing`).
    lanes: LaneScratch,
    /// Funnel legs that failed the segment predicate since construction (a diagnostic, D-6).
    pub fallbacks: u64,
    /// TA* passes whose ceiling ([`NAV_TA_STAR_STATE_EXPANSIONS`]) discarded an arrival, since
    /// construction (a diagnostic, D-3 of plan `2026-12-14-partial-knowledge-navigation`; not
    /// hashed).
    pub ceiling_passes: u64,
    /// The passes of [`MeshSearch::ceiling_passes`] that are not certified: no route, or a route
    /// longer than the least `f` the ceiling discarded, so a discarded channel may have been
    /// shorter (D-3).
    pub uncertified: u64,
    /// Test switch of P-1: `Some((dominance, ceiling))` replaces the rule's switch and the
    /// ceiling of [`NAV_TA_STAR_STATE_EXPANSIONS`].
    #[cfg(test)]
    test_arm: Option<(bool, u16)>,
    /// Per mesh vertex, whether it is free and whether it is clampable for the current search,
    /// stamped: `4 * generation + 2 * free + clampable`, any other generation meaning not yet
    /// asked.
    // PERFORMANCE RATIONALE:
    // Why: The clampable test is a fan walk and a flood, asked for the same vertex by many
    //      channels of one search.
    // What: A word per mesh vertex holding both answers under the search's generation, so a new
    //      search starts by bumping the generation instead of clearing.
    // Trade-off: One word per vertex kept between searches.
    clampable: Vec<u32>,
    /// The generation of `clampable`'s stamps.
    generation: u32,
    /// Obstacle vertices near a vertex, the clampable test's buffer.
    near: Vec<u32>,
    /// Portals re-read from a node's ancestors when its funnel's apex moves.
    bound_portals: Vec<BoundPortal>,
    /// The trie of channels since a clearance funnel's apex (D-1 of plan
    /// `2026-12-14-partial-knowledge-navigation`): entry 0 is the empty channel, and each other
    /// entry extends its parent by one triangle. Cleared per pass.
    apex_trie: Vec<ApexTrieEntry>,
    /// The triangles since a moved apex, gathered to intern them.
    apex_triangles: Vec<u32>,
    /// How routes round corners (rule `D-H8`); set by `Pathfinder::set_corner_rule`.
    pub(crate) corner_rule: CornerRule,
    /// Buffers of `D-H8`'s re-emission, boxed so the search (held inline by every world's
    /// pathfinder) grows by one pointer.
    widen: Box<WidenScratch>,
}

/// The vector from the point of `[a, b]` nearest `p` to `p`, in world units.
fn offset_from_segment(p: SimVec2, a: SimVec2, b: SimVec2) -> SimVec2 {
    let d = b - a;
    let length_sq = d.length_sq();
    if length_sq == SimScalar::ZERO {
        return p - a;
    }
    let t = ((p - a).dot(d) / length_sq).clamp(SimScalar::ZERO, SimScalar::ONE);
    p - (a + d * t)
}

/// Distance from `p` to the segment `[a, b]`, in world units.
fn point_segment_distance(p: SimVec2, a: SimVec2, b: SimVec2) -> SimScalar {
    offset_from_segment(p, a, b).length()
}

/// Exact squared length of `v` in raw units, the order [`SimVec2::length`] preserves.
fn raw_length_sq(v: SimVec2) -> u128 {
    let (x, y) = (
        u128::from(v.x.raw().unsigned_abs()),
        u128::from(v.y.raw().unsigned_abs()),
    );
    x * x + y * y
}

/// Distance between two mesh edges, which meet at most at a shared vertex.
// PERFORMANCE RATIONALE:
// Why: TA* bounds every child against up to eight ancestor edges, four point-to-segment distances
// each; a 128-bit square root per distance was the search's largest single cost (WP9 profile).
// What: Compare the four offsets by their exact squared lengths and take one root of the least.
// The integer root is monotonic, so the result is bit-identical to the least of four roots.
// Trade-off: A local squared-length helper next to `SimVec2::length`.
fn segment_distance(a: SimVec2, b: SimVec2, c: SimVec2, d: SimVec2) -> SimScalar {
    [
        offset_from_segment(a, c, d),
        offset_from_segment(b, c, d),
        offset_from_segment(c, a, b),
        offset_from_segment(d, a, b),
    ]
    .into_iter()
    .min_by_key(|&offset| raw_length_sq(offset))
    .map_or(SimScalar::ZERO, SimVec2::length)
}

/// How many ancestors' entry edges bound a node's `g` (see `MeshSearch::lower_bound`).
const NAV_TA_STAR_BOUND_ANCESTORS: usize = 8;

/// The lane restriction of a search (D-5 of plan `2026-11-10-group-routing`).
#[derive(Clone, Copy)]
struct LaneQuery<'a> {
    cuts: &'a LaneCuts,
    /// Interned id of the target word.
    target: u32,
    /// `K`: how many letters a node's word may carry beyond its longest common prefix with the
    /// target before the node is pruned.
    bound: u32,
}

#[derive(Clone, Copy)]
struct Query<'a> {
    mesh: &'a NavMesh,
    access: &'a Access<'a>,
    start: SimVec2,
    goal: SimVec2,
    goal_triangle: u32,
    radius: SimScalar,
    /// Whether the disc fits where it starts; a wedged start skips the start-triangle check.
    start_fits: bool,
    /// Whether the start and goal triangles get the straight-sweep reach check. It runs only in
    /// a second pass, when the first route fails the segment predicate: the check samples
    /// straight sweeps only, so it can refuse a triangle the disc crosses on a bend.
    end_checks: bool,
    /// The lane the route must keep, or `None` for an unrestricted search.
    lane: Option<LaneQuery<'a>>,
    /// Whether only a channel whose inscribed pull passes the segment predicate may become the
    /// incumbent (the legal-only search of plan `2026-11-20-tastar-budget` D-3). Off in every
    /// search but the last attempt before the portal-midpoint fallback: the retries repair
    /// illegal pulls that are better than any legal one.
    legal_only: bool,
}

impl MeshSearch {
    fn reset(&mut self, triangles: usize) {
        self.nodes.clear();
        self.open.clear();
        self.apex_trie.clear();
        self.apex_trie.push(ApexTrieEntry {
            triangle: NONE,
            first_child: NONE,
            next_sibling: NONE,
        });
        self.fronts.reset(3 * triangles);
    }

    /// Starts a new generation of the clampable stamps, sized to `vertices`.
    fn begin_clampable(&mut self, vertices: usize) {
        if self.generation >= u32::MAX >> 2 {
            self.generation = 0;
            self.clampable.clear();
        }
        self.generation += 1;
        if self.clampable.len() != vertices {
            self.clampable.clear();
            self.clampable.resize(vertices, 0);
        }
    }

    /// The channel of the last route returned by [`find_route`] or [`find_route_in_lane`]: the
    /// portals it crosses, as `(left, right)` vertex pairs, start first; empty for a straight
    /// route.
    pub(crate) fn channel(&self) -> &[(u32, u32)] {
        &self.portals
    }

    /// The point a node's lane word ends at: the start, or the midpoint of its entry edge.
    fn node_point(&self, query: &Query<'_>, id: u32) -> SimVec2 {
        let node = self.nodes[id as usize];
        if node.parent == NONE {
            return query.start;
        }
        let entry = usize::from(node.entry);
        (query.mesh.corner(node.triangle, next(entry)).to_sim()
            + query.mesh.corner(node.triangle, prev(entry)).to_sim())
            / 2
    }

    /// `word` followed by the crossings of the leg `from -> to`, interned.
    fn extend_word(&mut self, cuts: &LaneCuts, word: u32, from: SimVec2, to: SimVec2) -> u32 {
        let lanes = &mut self.lanes;
        let mut word = word;
        cuts.for_each_crossing(from, to, |letter| word = lanes.push(word, letter));
        word
    }

    /// The word of a child entered through the edge `[a, b]` of node `id`, or `None` when it
    /// strays more than `K` letters from every prefix of the target (D-5's pruning).
    fn child_word(&mut self, query: &Query<'_>, id: u32, a: SimVec2, b: SimVec2) -> Option<u32> {
        let Some(lane) = query.lane else {
            return Some(WORD_ROOT);
        };
        let from = self.node_point(query, id);
        let word = self.extend_word(lane.cuts, self.nodes[id as usize].word, from, (a + b) / 2);
        (self.lanes.excess(word) <= lane.bound).then_some(word)
    }

    fn push(&mut self, node: &Node) {
        let id = u32::try_from(self.nodes.len()).unwrap_or(NONE);
        let f = node.g.saturating_add(node.h).raw();
        self.nodes.push(*node);
        self.open.push(Reverse((f, node.triangle, id)));
    }

    fn on_channel(&self, mut id: u32, triangle: u32) -> bool {
        loop {
            let node = self.nodes[id as usize];
            if node.triangle == triangle {
                return true;
            }
            if node.parent == NONE {
                return false;
            }
            id = node.parent;
        }
    }

    /// Fills `self.portals` with the channel of node `id`, start first.
    fn collect_portals(&mut self, mesh: &NavMesh, mut id: u32) {
        self.portals.clear();
        while self.nodes[id as usize].parent != NONE {
            let node = self.nodes[id as usize];
            let parent = self.nodes[node.parent as usize].triangle;
            let k = usize::from(node.via);
            let tv = mesh.triangle_vertices(parent);
            self.portals.push((tv[prev(k)], tv[next(k)]));
            id = node.parent;
        }
        self.portals.reverse();
    }

    /// Expands node `id` into its children.
    fn expand(&mut self, query: &Query<'_>, id: u32) {
        let node = self.nodes[id as usize];
        let mesh = query.mesh;
        for k in 0..3 {
            if usize::from(node.entry) == k
                || mesh.edge_blocks(node.triangle, k, |t| query.access.open(t))
            {
                continue;
            }
            let child = mesh.triangle_neighbors(node.triangle)[k];
            if self.on_channel(id, child) {
                continue;
            }
            let tv = mesh.triangle_vertices(node.triangle);
            let (a, b) = (
                mesh.vertex(tv[next(k)]).to_sim(),
                mesh.vertex(tv[prev(k)]).to_sim(),
            );
            if node.entry != NO_EDGE {
                let corner = 3 - usize::from(node.entry) - k;
                let entry = usize::from(node.entry);
                // D-3: a disc wedged where it starts enters every triangle it already overlaps
                // whatever its width, so it can leave the gap it was spawned or pushed into.
                let wedged_in = !query.start_fits
                    && point_segment_distance(
                        query.start,
                        mesh.vertex(tv[next(entry)]).to_sim(),
                        mesh.vertex(tv[prev(entry)]).to_sim(),
                    ) < query.radius;
                if !wedged_in
                    && !query
                        .access
                        .width(node.triangle, corner)
                        .admits_diameter(query.radius)
                {
                    continue;
                }
            } else if query.end_checks
                && query.start_fits
                && !self.reaches_edge(query, query.start, a, b)
            {
                continue;
            }
            if query.end_checks
                && child == query.goal_triangle
                && !self.reaches_edge(query, query.goal, a, b)
            {
                continue;
            }
            let Some(word) = self.child_word(query, id, a, b) else {
                continue;
            };
            let h = point_segment_distance(query.goal, a, b);
            let g = self.lower_bound(query, id, a, b);
            let funnel = self.child_funnel(query, id, (tv[prev(k)], tv[next(k)]));
            let clearance = self.child_clearance(query, (id, child), (tv[prev(k)], tv[next(k)]));
            let entry = mesh
                .triangle_vertices(child)
                .iter()
                .position(|&v| v == tv[next(k)])
                .map_or(0, next);
            self.push(&Node {
                triangle: child,
                entry: u8::try_from(entry).unwrap_or(NO_EDGE),
                via: u8::try_from(k).unwrap_or(NO_EDGE),
                parent: id,
                g,
                h,
                word,
                depth: node.depth + 1,
                funnel,
                clearance,
            });
        }
    }

    /// Whether mesh vertex `v` is free for `query` (no edge at it blocks the request), and
    /// whether it is clampable: a free vertex with an obstacle vertex strictly within
    /// `rho_max = r + CORNER_SAFETY_MARGIN`. The radius funnel may clamp such a portal end outwards
    /// along its portal (plan `2026-11-19-partial-knowledge-funnel` D-2), so a pull may pass
    /// beyond it, and the point funnel gives it no side. `rho_max` is the largest radius any pull
    /// of the route uses (the fitted retry uses less, the zero-room retry
    /// `r + ZERO_ROOM_SLACK`). Both answers are stamped per search.
    fn classify(&mut self, query: &Query<'_>, v: u32) -> (bool, bool) {
        let slot = v as usize;
        let asked = self.clampable[slot];
        if asked >> 2 == self.generation {
            return (asked & 2 == 2, asked & 1 == 1);
        }
        let mesh = query.mesh;
        let free = !mesh.vertex_blocks(v, |t| query.access.open(t));
        let clampable = free && {
            let f = mesh.vertex(v).to_sim();
            let rho = query.radius + CORNER_SAFETY_MARGIN;
            obstacle_vertices_near(
                mesh,
                query.access,
                &mut self.segment,
                (f, f),
                rho,
                &mut self.near,
            );
            let rho_sq = rho * rho;
            self.near
                .iter()
                .any(|&u| mesh.vertex(u).to_sim().distance_sq(f) < rho_sq)
        };
        self.clampable[slot] =
            (self.generation << 2) | (u32::from(free) << 1) | u32::from(clampable);
        (free, clampable)
    }

    /// The portal `(left, right)` of mesh vertices, with whether each end bounds the funnel.
    fn bound_portal(&mut self, query: &Query<'_>, (left, right): (u32, u32)) -> BoundPortal {
        let (left_free, left_clampable) = self.classify(query, left);
        let (right_free, right_clampable) = self.classify(query, right);
        BoundPortal {
            left: query.mesh.vertex(left).to_sim(),
            right: query.mesh.vertex(right).to_sim(),
            left_bounds: !left_clampable,
            right_bounds: !right_clampable,
            left_vertex: left,
            right_vertex: right,
            left_sigma: if left_free { 0 } else { -1 },
            right_sigma: i32::from(!right_free),
        }
    }

    /// Fills `portals` with `entry` preceded by the portals of node `id`'s channel deeper than
    /// `apex_depth`, start first: what a funnel whose apex moved to `apex_depth` advances through
    /// again.
    fn reread_portals(
        &mut self,
        query: &Query<'_>,
        (id, apex_depth): (u32, u32),
        entry: BoundPortal,
        portals: &mut Vec<BoundPortal>,
    ) {
        portals.clear();
        portals.push(entry);
        let mut current = id;
        loop {
            let ancestor = self.nodes[current as usize];
            if ancestor.parent == NONE || ancestor.depth <= apex_depth {
                break;
            }
            let parent = self.nodes[ancestor.parent as usize];
            let tv = query.mesh.triangle_vertices(parent.triangle);
            let k = usize::from(ancestor.via);
            portals.push(self.bound_portal(query, (tv[prev(k)], tv[next(k)])));
            current = ancestor.parent;
        }
        portals.reverse();
    }

    /// The point funnel of a child of node `id` entered through the portal `(left, right)`: the
    /// node's funnel advanced by that portal. When the apex moves to a side set before it, the
    /// portals after the new apex are re-read from the node's ancestors and the funnel advanced
    /// through them.
    fn child_funnel(&mut self, query: &Query<'_>, id: u32, portal: (u32, u32)) -> PointFunnel {
        let node = self.nodes[id as usize];
        let depth = node.depth + 1;
        let mut funnel = node.funnel;
        let entry = self.bound_portal(query, portal);
        if funnel.advance(&[entry], depth) {
            return funnel;
        }
        let mut portals = std::mem::take(&mut self.bound_portals);
        loop {
            self.reread_portals(query, (id, funnel.apex_depth), entry, &mut portals);
            if funnel.advance(&portals, funnel.apex_depth + 1) {
                break;
            }
        }
        self.bound_portals = portals;
        funnel
    }

    /// The clearance funnel (D-1 of plan `2026-12-14-partial-knowledge-navigation`) of a child of
    /// node `id` entered through the portal `(left, right)` into `triangle`: the node's funnel
    /// advanced by that portal for circles of radius `r + CORNER_SAFETY_MARGIN` (the shrunk
    /// pull's), re-read from the ancestors when the apex moves before it as
    /// [`Self::child_funnel`] does, and its channel since the apex interned.
    fn child_clearance(
        &mut self,
        query: &Query<'_>,
        (id, triangle): (u32, u32),
        portal: (u32, u32),
    ) -> ClearanceFunnel {
        let node = self.nodes[id as usize];
        let rho = query.radius + CORNER_SAFETY_MARGIN;
        let mut funnel = node.clearance;
        let entry = self.bound_portal(query, portal);
        if !funnel.advance(&[entry], node.depth + 1, rho) {
            let mut portals = std::mem::take(&mut self.bound_portals);
            loop {
                self.reread_portals(query, (id, funnel.apex_depth), entry, &mut portals);
                if funnel.advance(&portals, funnel.apex_depth + 1, rho) {
                    break;
                }
            }
            self.bound_portals = portals;
        }
        funnel.since_apex = if (funnel.apex, funnel.apex_depth)
            == (node.clearance.apex, node.clearance.apex_depth)
        {
            self.intern_apex(node.clearance.since_apex, triangle)
        } else {
            self.since_apex((id, triangle), funnel.apex_depth)
        };
        funnel
    }

    /// The trie entry of the channel `parent` followed by `triangle`, added if new.
    fn intern_apex(&mut self, parent: u32, triangle: u32) -> u32 {
        let mut entry = self.apex_trie[parent as usize].first_child;
        while entry != NONE {
            let candidate = self.apex_trie[entry as usize];
            if candidate.triangle == triangle {
                return entry;
            }
            entry = candidate.next_sibling;
        }
        let id = u32::try_from(self.apex_trie.len()).unwrap_or(NONE);
        let first_child = self.apex_trie[parent as usize].first_child;
        self.apex_trie.push(ApexTrieEntry {
            triangle,
            first_child: NONE,
            next_sibling: first_child,
        });
        self.apex_trie[parent as usize].first_child = id;
        id
    }

    /// The interned channel since an apex at `apex_depth` of a child of node `id` in `triangle`:
    /// the triangles of the child's channel from the one entered through the apex's portal (at
    /// depth `apex_depth`) to `triangle`.
    fn since_apex(&mut self, (id, triangle): (u32, u32), apex_depth: u32) -> u32 {
        let mut triangles = std::mem::take(&mut self.apex_triangles);
        triangles.clear();
        triangles.push(triangle);
        let mut current = id;
        while current != NONE && self.nodes[current as usize].depth >= apex_depth {
            let node = self.nodes[current as usize];
            triangles.push(node.triangle);
            current = node.parent;
        }
        let mut entry = APEX_TRIE_ROOT;
        for &t in triangles.iter().rev() {
            entry = self.intern_apex(entry, t);
        }
        self.apex_triangles = triangles;
        entry
    }

    /// An admissible lower bound on the length of any route of this channel from the start to
    /// the edge `[a, b]` leaving node `id`, the largest of three: the straight distance from the
    /// start; for each of up to [`NAV_TA_STAR_BOUND_ANCESTORS`] ancestors, its bound at its entry
    /// edge `e` plus the distance from `e` to `[a, b]`; and the point funnel's path through the
    /// node's channel to its apex plus the distance from the apex to `[a, b]` (D-1 of plan
    /// `2026-11-20-tastar-budget`: every pull crosses the same portals, inside every end that
    /// bounds, so it is no shorter).
    fn lower_bound(&self, query: &Query<'_>, id: u32, a: SimVec2, b: SimVec2) -> SimScalar {
        let mut bound = point_segment_distance(query.start, a, b)
            .max(self.nodes[id as usize].funnel.bound_to(a, b));
        let mut current = id;
        for _ in 0..NAV_TA_STAR_BOUND_ANCESTORS {
            let node = self.nodes[current as usize];
            if node.parent == NONE {
                break;
            }
            let parent = self.nodes[node.parent as usize];
            let tv = query.mesh.triangle_vertices(parent.triangle);
            let k = usize::from(node.via);
            let (c, d) = (
                query.mesh.vertex(tv[next(k)]).to_sim(),
                query.mesh.vertex(tv[prev(k)]).to_sim(),
            );
            bound = bound.max(node.g + segment_distance(c, d, a, b));
            current = node.parent;
        }
        bound
    }

    /// Whether a disc at `point` reaches the edge `[a, b]` of its triangle: a straight sweep
    /// to one of five points of the edge that keep the disc's radius from both ends is clear
    /// (the nearest such point, the two ends of that range, its middle and its quarter points).
    ///
    /// Demyen's width test covers a triangle crossed from edge to edge; the start and goal
    /// triangles are crossed from or to a point instead, so they get this direct check. A start
    /// where the disc does not fit skips it (D-3: a wedged unit may always leave).
    fn reaches_edge(&mut self, query: &Query<'_>, point: SimVec2, a: SimVec2, b: SimVec2) -> bool {
        let d = b - a;
        let length = d.length();
        let reach = query.radius + SimScalar::from_raw(1 << 16);
        if length <= reach * 2 {
            let mid = (a + b) / 2;
            return segment_clear(
                query.mesh,
                query.access,
                &mut self.segment,
                point,
                mid,
                query.radius,
            );
        }
        let (low, high) = (reach, length - reach);
        let nearest = ((point - a).dot(d) / length).clamp(low, high);
        let span = high - low;
        [
            nearest,
            low,
            high,
            low + span / 2,
            low + span / 4,
            high - span / 4,
        ]
        .into_iter()
        .any(|along| {
            let target = a + d * (along / length);
            segment_clear(
                query.mesh,
                query.access,
                &mut self.segment,
                point,
                target,
                query.radius,
            )
        })
    }

    /// Whether every leg of `route` passes the segment predicate. Legs from a wedged start up to
    /// the first waypoint where the disc fits cannot; they are held to the predicate for the
    /// unit's centre only (D-3: a wedged unit may always work its way out; the movement layer
    /// holds them to the terrain).
    fn is_legal(&mut self, query: &Query<'_>, route: &FunnelRoute) -> bool {
        let mut wedged = !query.start_fits;
        for pair in route.waypoints.windows(2) {
            let clear = |scratch: &mut SegmentScratch, a, b, radius| {
                segment_clear(query.mesh, query.access, scratch, a, b, radius)
            };
            if wedged {
                wedged = !clear(&mut self.segment, pair[0], pair[0], query.radius);
            }
            // A wedged leg must still keep the unit's centre in open triangles.
            let radius = if wedged {
                SimScalar::ZERO
            } else {
                query.radius
            };
            if !clear(&mut self.segment, pair[0], pair[1], radius) {
                return false;
            }
        }
        true
    }

    /// Pulls the channel in `self.portals` again with [`PullStrategy::Pinned`] after the shrunk
    /// route `shrunk` failed the segment predicate; returns the pinned route when it is legal,
    /// else `shrunk`, and whether the returned route is legal.
    fn pinned_retry(
        &mut self,
        query: &Query<'_>,
        start_triangle: u32,
        shrunk: FunnelRoute,
    ) -> (FunnelRoute, bool) {
        let (s, g) = (
            query.mesh.triangle_vertices(start_triangle),
            query.mesh.triangle_vertices(query.goal_triangle),
        );
        let pinned = radius_funnel(
            query.mesh,
            (query.start, query.goal),
            &self.portals,
            &[s[0], s[1], s[2], g[0], g[1], g[2]],
            (
                query.radius + CORNER_SAFETY_MARGIN,
                Emission::Inscribed { dip: ARC_CHORD_DIP },
                PullStrategy::Pinned,
            ),
            &mut Obstacles {
                access: query.access,
                segment: &mut self.segment,
                scratch: &mut self.funnel,
            },
        );
        if self.is_legal(query, &pinned) {
            (pinned, true)
        } else {
            (shrunk, false)
        }
    }

    /// Pulls the channel in `self.portals` once more, shrunk then pinned, with the corner margin
    /// fitted to the channel (plan `2026-11-18-contour-footprints` Amendment 1) after the shrunk
    /// and pinned pulls at the full margin both failed the segment predicate. Returns the first
    /// legal route, else `failed`, and whether the returned route is legal. A channel with room
    /// for the full margin, or none to spare, is not pulled again.
    fn fitted_retry(
        &mut self,
        query: &Query<'_>,
        start_triangle: u32,
        failed: FunnelRoute,
    ) -> (FunnelRoute, bool) {
        let width = channel_width(query, &self.portals);
        let Some(margin) = fitted_margin(width, query.radius) else {
            return (failed, false);
        };
        let (s, g) = (
            query.mesh.triangle_vertices(start_triangle),
            query.mesh.triangle_vertices(query.goal_triangle),
        );
        for strategy in [PullStrategy::Shrunk, PullStrategy::Pinned] {
            let route = radius_funnel(
                query.mesh,
                (query.start, query.goal),
                &self.portals,
                &[s[0], s[1], s[2], g[0], g[1], g[2]],
                (
                    query.radius + margin,
                    Emission::Inscribed { dip: margin / 2 },
                    strategy,
                ),
                &mut Obstacles {
                    access: query.access,
                    segment: &mut self.segment,
                    scratch: &mut self.funnel,
                },
            );
            if self.is_legal(query, &route) {
                return (route, true);
            }
        }
        (failed, false)
    }

    /// Pulls the channel in `self.portals` a last time, shrunk then pinned, with no room to spare
    /// (plan `2026-11-19-funnel-fallbacks` D-2), after every pull with a margin failed the
    /// segment predicate: at `r + ZERO_ROOM_SLACK`, with arcs circumscribed and gate lines across
    /// pinches, and no candidate rounded that comes nearest a leg at the start or the goal.
    /// Returns the first legal route, else `failed`, and whether the returned route is legal.
    fn zero_room_retry(
        &mut self,
        query: &Query<'_>,
        start_triangle: u32,
        failed: FunnelRoute,
    ) -> (FunnelRoute, bool) {
        let (s, g) = (
            query.mesh.triangle_vertices(start_triangle),
            query.mesh.triangle_vertices(query.goal_triangle),
        );
        for strategy in [PullStrategy::Shrunk, PullStrategy::Pinned] {
            let route = radius_funnel(
                query.mesh,
                (query.start, query.goal),
                &self.portals,
                &[s[0], s[1], s[2], g[0], g[1], g[2]],
                (
                    query.radius + ZERO_ROOM_SLACK,
                    Emission::ZeroRoom {
                        radius: query.radius,
                    },
                    strategy,
                ),
                &mut Obstacles {
                    access: query.access,
                    segment: &mut self.segment,
                    scratch: &mut self.funnel,
                },
            );
            if self.is_legal(query, &route) {
                return (route, true);
            }
        }
        (failed, false)
    }

    /// The last attempt before the portal-midpoint fallback (plan `2026-11-20-tastar-budget`
    /// D-3): after every pull of the returned channel failed the segment predicate, TA* runs once
    /// more and takes only a channel whose inscribed pull is legal as the incumbent (S11: a
    /// channel that cannot yield a valid path is not considered). Returns that route and true, or
    /// `failed` and false with `self.portals` holding `failed`'s channel again for the fallback.
    fn legal_only_retry(
        &mut self,
        query: &Query<'_>,
        start_triangle: u32,
        failed: FunnelRoute,
    ) -> (FunnelRoute, bool) {
        let failed_portals = self.portals.clone();
        let legal_only = Query {
            legal_only: true,
            ..*query
        };
        if let (Some(route), _) = self.ta_star(&legal_only, start_triangle) {
            return (route, true);
        }
        self.portals = failed_portals;
        (failed, false)
    }

    /// The retries after TA*'s route `route` (legal or not, `legal`), in the module's fixed order:
    /// the pinned pull, the fitted retry, the zero-room retry, the legal-only search. Returns the
    /// route, whether it is legal, whether the zero-room retry produced it, and the strategy of
    /// the full-margin pull that produced it (`Shrunk` for TA*'s and the legal-only search's
    /// pulls, `Pinned` for the pinned retry; `None` for a fitted or zero-room route, or an
    /// illegal one), which is what rule `D-H8` may widen (§24.5 "Where").
    fn retry_chain(
        &mut self,
        query: &Query<'_>,
        start_triangle: u32,
        route: FunnelRoute,
        legal: bool,
    ) -> (FunnelRoute, bool, bool, Option<PullStrategy>) {
        if legal {
            return (route, true, false, Some(PullStrategy::Shrunk));
        }
        let (route, legal) = self.pinned_retry(query, start_triangle, route);
        if legal {
            return (route, true, false, Some(PullStrategy::Pinned));
        }
        let (route, legal) = self.fitted_retry(query, start_triangle, route);
        if legal {
            return (route, true, false, None);
        }
        let (route, legal) = self.zero_room_retry(query, start_triangle, route);
        if legal {
            return (route, true, true, None);
        }
        let (route, legal) = self.legal_only_retry(query, start_triangle, route);
        (route, legal, false, legal.then_some(PullStrategy::Shrunk))
    }

    /// Rule `D-H8` (plan `2026-11-28-unified-crowd-horizon` §24.5) on `route`, a legal route of
    /// a full-margin pull with `strategy` whose channel is in `self.portals`: each open corner is
    /// rounded at `r + m_j` with `m_j` at most `r · permille / 1000` world units. Returns the
    /// route with its anchors unchanged and its waypoints, length and departure re-emitted, and
    /// how many anchors were kept open; the route itself and 0 when no corner is open or every
    /// widening was given back.
    fn widen_open_corners(
        &mut self,
        query: &Query<'_>,
        (start_triangle, route): (u32, FunnelRoute),
        (strategy, permille): (PullStrategy, u16),
        restriction: Option<&LaneRestriction<'_>>,
    ) -> (FunnelRoute, u32) {
        let cap = SimScalar::from_raw(
            query.radius.raw().saturating_mul(i64::from(permille)) / i64::from(PERMILLE),
        );
        if cap <= CORNER_SAFETY_MARGIN || route.anchors.len() < 3 {
            return (route, 0);
        }
        let rho = query.radius + CORNER_SAFETY_MARGIN;
        let (s, g) = (
            query.mesh.triangle_vertices(start_triangle),
            query.mesh.triangle_vertices(query.goal_triangle),
        );
        let extra = [s[0], s[1], s[2], g[0], g[1], g[2]];
        // The buffers are moved out for the stage, so the helpers can borrow the search's other
        // buffers while they are read, and moved back with their capacity.
        let mut widen = std::mem::take(&mut *self.widen);
        pull_free_vertices(
            query.mesh,
            (&self.portals, &extra),
            (rho, query.access),
            (&mut widen.free, &mut widen.judged),
        );
        let widened = if self.corner_margins(query, &route.anchors, (rho, cap), &mut widen) {
            self.widened_route(
                query,
                &route.anchors,
                (strategy, rho, &extra),
                restriction,
                &mut widen,
            )
        } else {
            None
        };
        *self.widen = widen;
        match widened {
            Some((waypoints, departed, count)) => (
                FunnelRoute {
                    length: polyline_length(&waypoints),
                    anchors: route.anchors,
                    waypoints,
                    departed,
                },
                count,
            ),
            None => (route, 0),
        }
    }

    /// `D-H8`'s W1 to W3 (§24.4): fills `widen.runs` (each non-free vertex anchor's run, by the
    /// index of the run's first anchor) and `widen.margins` (each anchor's margin, the least of
    /// its run, `CORNER_SAFETY_MARGIN` where not open) for a route rounding at `rho = r +
    /// CORNER_SAFETY_MARGIN` with the largest margin `cap`; returns whether any anchor is open.
    fn corner_margins(
        &mut self,
        query: &Query<'_>,
        anchors: &[Anchor],
        (rho, cap): (SimScalar, SimScalar),
        widen: &mut WidenScratch,
    ) -> bool {
        let n = anchors.len();
        let reach = query.radius * 4 + cap * 2;
        widen.margins.clear();
        widen.margins.resize(n, CORNER_SAFETY_MARGIN);
        widen.runs.clear();
        widen.runs.resize(n, usize::MAX);
        for j in 1..n - 1 {
            let Anchor::Vertex(v, side) = anchors[j] else {
                continue;
            };
            if is_free(anchors[j], &widen.free) {
                continue;
            }
            widen.runs[j] = match anchors[j - 1] {
                Anchor::Vertex(_, before) if before == side && widen.runs[j - 1] != usize::MAX => {
                    widen.runs[j - 1]
                }
                _ => j,
            };
            let Some(u) = arc_middle_at(query.mesh, anchors, j, rho, &widen.free) else {
                continue;
            };
            let far = nearest_blocking_in_half_plane(
                query.mesh,
                query.access,
                &mut self.segment,
                (v, u),
                reach,
            );
            let spare = SimScalar::from_raw((far - query.radius * 4).raw().div_euclid(2));
            widen.margins[j] = cap.min(CORNER_SAFETY_MARGIN.max(spare));
        }
        for j in 1..n - 1 {
            let run = widen.runs[j];
            if run != usize::MAX {
                widen.margins[run] = widen.margins[run].min(widen.margins[j]);
            }
        }
        for j in 1..n - 1 {
            let run = widen.runs[j];
            if run != usize::MAX {
                widen.margins[j] = widen.margins[run];
            }
        }
        widen.margins.iter().any(|&m| m > CORNER_SAFETY_MARGIN)
    }

    /// `D-H8`'s W4 to W6: re-emits the route with each anchor's circle at `r + m_j` and validates
    /// it ([`Self::widening_fault`]); a fault gives the runs of the anchors it names back to
    /// `CORNER_SAFETY_MARGIN` and the route is emitted again. Each fault gives back at least one
    /// open run, so at most one round per run plus one is needed, the last with no run open.
    /// Returns the waypoints, the departure flag and the number of open anchors, or `None` when
    /// every run was given back.
    fn widened_route(
        &mut self,
        query: &Query<'_>,
        anchors: &[Anchor],
        (strategy, rho, extra): (PullStrategy, SimScalar, &[u32]),
        restriction: Option<&LaneRestriction<'_>>,
        widen: &mut WidenScratch,
    ) -> Option<(Vec<SimVec2>, bool, u32)> {
        let n = anchors.len();
        pull_items(&self.portals, (query.start, query.goal), &mut widen.items);
        let rounds = (1..n - 1).filter(|&j| widen.runs[j] == j).count() + 1;
        for _ in 0..rounds {
            let open = widen
                .margins
                .iter()
                .filter(|&&m| m > CORNER_SAFETY_MARGIN)
                .count();
            if open == 0 {
                return None;
            }
            widen.radii.clear();
            widen
                .radii
                .extend(widen.margins.iter().map(|&m| query.radius + m));
            match self.widening_fault(query, anchors, (strategy, rho, extra), restriction, widen) {
                Ok((points, departed)) => {
                    return Some((points, departed, u32::try_from(open).unwrap_or(u32::MAX)));
                }
                Err((first, last)) => {
                    for j in first..=last {
                        if widen.margins[j] > CORNER_SAFETY_MARGIN {
                            let run = widen.runs[j];
                            for k in 1..n - 1 {
                                if widen.runs[k] == run {
                                    widen.margins[k] = CORNER_SAFETY_MARGIN;
                                }
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// `D-H8`'s W4 and W5: emits the route at `widen.radii` and returns its waypoints and
    /// departure flag, or the first fault, in route order, as the range of anchor indices it
    /// involves: **V1** a tangent with a widened end that does not exist; **V2** a widened anchor
    /// that no longer turns with its side under `strategy`; **V3** a leg on or next to a widened
    /// arc that fails the segment predicate at `r` (the wedged-start rule of `is_legal`); **V4** a
    /// tangent leg with a widened end that comes strictly within `rho` of a vertex the route does
    /// not round; **V5** a lane-restricted route whose lane word changed (every anchor).
    fn widening_fault(
        &mut self,
        query: &Query<'_>,
        anchors: &[Anchor],
        (strategy, rho, extra): (PullStrategy, SimScalar, &[u32]),
        restriction: Option<&LaneRestriction<'_>>,
        widen: &mut WidenScratch,
    ) -> std::result::Result<(Vec<SimVec2>, bool), (usize, usize)> {
        let n = anchors.len();
        let WidenScratch {
            free,
            items,
            margins,
            radii,
            owners,
            ..
        } = widen;
        let radii = Radii::PerAnchor(radii);
        let widened = |j: usize| margins[j] > CORNER_SAFETY_MARGIN;
        let changed = |j: usize| (j.saturating_sub(1)..=(j + 1).min(n - 1)).any(widened);
        for j in 0..n - 1 {
            if (widened(j) || widened(j + 1))
                && !tangent_exists(query.mesh, anchors, j, radii, free)
            {
                return Err((j, j + 1));
            }
        }
        for j in 1..n - 1 {
            if widened(j) && !turns_with_side(query.mesh, anchors, j, (radii, strategy), free) {
                return Err((j, j));
            }
        }
        let (points, departed) = emit_waypoints(
            query.mesh,
            anchors,
            (radii, ARC_CHORD_DIP),
            free,
            Some(owners),
        );
        let mut wedged = !query.start_fits;
        for (i, pair) in points.windows(2).enumerate() {
            let clear = |segment: &mut SegmentScratch, a, b, radius| {
                segment_clear(query.mesh, query.access, segment, a, b, radius)
            };
            if wedged {
                wedged = !clear(&mut self.segment, pair[0], pair[0], query.radius);
            }
            let radius = if wedged {
                SimScalar::ZERO
            } else {
                query.radius
            };
            let (from, to) = (owners[i], owners[i + 1]);
            if (changed(from) || changed(to)) && !clear(&mut self.segment, pair[0], pair[1], radius)
            {
                return Err((from.saturating_sub(1), (to + 1).min(n - 1)));
            }
        }
        for j in 0..n - 1 {
            if (widened(j) || widened(j + 1))
                && !leg_keeps_clearance(
                    query.mesh,
                    (items, extra),
                    anchors,
                    (j, radii, rho),
                    free,
                    &mut Obstacles {
                        access: query.access,
                        segment: &mut self.segment,
                        scratch: &mut self.funnel,
                    },
                )
            {
                return Err((j, j + 1));
            }
        }
        if restriction.is_some_and(|lane| lane.cuts.word(&points) != *lane.word) {
            return Err((0, n - 1));
        }
        Ok((points, departed))
    }

    /// TA* without, then if its route is illegal with, the start and goal reach checks.
    /// Returns the route, whether it is legal, and the expansions spent; `self.portals` holds
    /// the returned route's channel.
    fn two_pass(&mut self, query: &Query<'_>, start: u32) -> (Option<FunnelRoute>, bool, u32) {
        let (first, spent) = self.ta_star(query, start);
        let Some(first) = first else {
            return (None, false, spent);
        };
        if self.is_legal(query, &first) {
            return (Some(first), true, spent);
        }
        let first_portals = self.portals.clone();
        let checked = Query {
            end_checks: true,
            ..*query
        };
        let (second, more) = self.ta_star(&checked, start);
        if let Some(second) = second {
            if self.is_legal(query, &second) {
                return (Some(second), true, spent + more);
            }
        }
        self.portals = first_portals;
        (Some(first), false, spent + more)
    }

    /// Starts a TA* pass: empties the search and pushes the start node.
    fn begin(&mut self, query: &Query<'_>, start_triangle: u32) {
        self.reset(query.mesh.triangle_count());
        self.begin_clampable(query.mesh.vertex_count());
        let since_apex = self.intern_apex(APEX_TRIE_ROOT, start_triangle);
        self.push(&Node {
            triangle: start_triangle,
            entry: NO_EDGE,
            via: NO_EDGE,
            parent: NONE,
            g: SimScalar::ZERO,
            h: query.start.distance(query.goal),
            word: WORD_ROOT,
            depth: 0,
            funnel: PointFunnel::at(query.start),
            clearance: ClearanceFunnel {
                since_apex,
                ..ClearanceFunnel::at(query.start)
            },
        });
    }

    /// The dominance rule and the ceiling at the pop of node `id` with bound `f` (D-2, D-3 of plan
    /// `2026-12-14-partial-knowledge-navigation`): whether the node is expanded. A dominated node
    /// is not. A node beyond the ceiling is not expanded and lowers `cut`, the least `f` the
    /// ceiling discarded. An expanded node is counted at its state and, unless it is the start,
    /// pinched or relaxed, joins its signature's front.
    ///
    /// A legal-only pass compares nothing (Amendment 2 part 1): dominance shows that a
    /// continuation of the dominator is no longer in clearance length, not that it is legal, and
    /// the pass ranks legality first. Only the ceiling bounds it. A relaxed node is compared but
    /// joins no front (part 2): its model leaves out a clampable end, so it is only a lower bound
    /// on its channel's length and proves nothing about another arrival's continuations.
    fn admit(&mut self, query: &Query<'_>, (f, id): (i64, u32), cut: &mut Option<i64>) -> bool {
        let node = self.nodes[id as usize];
        let state = 3 * node.triangle as usize + usize::from(node.entry.min(2));
        let group = self.fronts.group(state, node.word);
        let rho = query.radius + CORNER_SAFETY_MARGIN;
        let arrival = Arrival {
            length: node.clearance.length,
            arrival: node.clearance.arrival,
        };
        let signature = if node.parent == NONE || query.legal_only {
            None
        } else {
            node.clearance.signature(node.depth)
        };
        #[cfg(test)]
        let (signature, ceiling) = match self.test_arm {
            Some((dominance, ceiling)) => (signature.filter(|_| dominance), ceiling),
            None => (signature, NAV_TA_STAR_STATE_EXPANSIONS),
        };
        #[cfg(not(test))]
        let ceiling = NAV_TA_STAR_STATE_EXPANSIONS;
        if let Some(signature) = signature {
            if self.fronts.dominated(group, signature, arrival, rho) {
                return false;
            }
        }
        if self.fronts.expansions(group) >= ceiling {
            *cut = Some(cut.map_or(f, |least| least.min(f)));
            return false;
        }
        let front = signature.filter(|_| !node.clearance.relaxed);
        self.fronts.record(group, front, arrival, rho);
        true
    }

    /// Counts a pass whose ceiling discarded an arrival (`cut`, the least `f` discarded) in
    /// [`MeshSearch::ceiling_passes`], and in [`MeshSearch::uncertified`] unless its route is no
    /// longer than `cut` (D-3's certificate).
    fn certify(&mut self, cut: Option<i64>, route: Option<&FunnelRoute>) {
        let Some(cut) = cut else {
            return;
        };
        self.ceiling_passes += 1;
        if route.is_none_or(|route| route.length.raw() > cut) {
            self.uncertified += 1;
        }
    }

    /// TA*: returns the best funnel route found and its channel in `self.portals`, and the nodes
    /// expanded. It runs until no open node's `f` is below the best route's length (D-2 of plan
    /// `2026-11-20-tastar-budget`), at most `3 × NAV_TA_STAR_STATE_EXPANSIONS × T` expansions on a
    /// mesh of `T` triangles (per lane word for a restricted search, see the module invariants).
    fn ta_star(&mut self, query: &Query<'_>, start_triangle: u32) -> (Option<FunnelRoute>, u32) {
        let rho = query.radius + CORNER_SAFETY_MARGIN;
        let (s, g) = (
            query.mesh.triangle_vertices(start_triangle),
            query.mesh.triangle_vertices(query.goal_triangle),
        );
        let end_vertices = [s[0], s[1], s[2], g[0], g[1], g[2]];
        self.begin(query, start_triangle);
        let mut best: Option<(FunnelRoute, Vec<(u32, u32)>)> = None;
        let mut expansions = 0u32;
        let mut cut = None;
        while let Some(Reverse((f, _, id))) = self.open.pop() {
            // S11's termination (D-2): every open channel's bound is at least the incumbent's
            // length, so none can be shorter. The open list is left as it ends; `reset` clears it.
            if best
                .as_ref()
                .is_some_and(|(route, _)| f >= route.length.raw())
            {
                break;
            }
            let node = self.nodes[id as usize];
            // The root is a goal node too when start and goal share a triangle (B-259): its
            // channel has no portal, and the pull rounds the triangle's own vertices. It is still
            // expanded below, so channels that leave the triangle and come back compete with it.
            if node.triangle == query.goal_triangle {
                // D-5: a restricted search accepts a channel only when its word is the target.
                if let Some(lane) = query.lane {
                    let from = self.node_point(query, id);
                    if self.extend_word(lane.cuts, node.word, from, query.goal) != lane.target {
                        continue;
                    }
                }
                self.collect_portals(query.mesh, id);
                let route = radius_funnel(
                    query.mesh,
                    (query.start, query.goal),
                    &self.portals,
                    &end_vertices,
                    (
                        rho,
                        Emission::Inscribed { dip: ARC_CHORD_DIP },
                        PullStrategy::Shrunk,
                    ),
                    &mut Obstacles {
                        access: query.access,
                        segment: &mut self.segment,
                        scratch: &mut self.funnel,
                    },
                );
                // D-3: a legal-only search takes no channel whose pull is illegal, so such a
                // channel neither becomes the incumbent nor ends the search.
                let admitted = !query.legal_only || self.is_legal(query, &route);
                if admitted && best.as_ref().is_none_or(|(b, _)| route.length < b.length) {
                    best = Some((route, self.portals.clone()));
                }
                if node.parent != NONE {
                    continue;
                }
            }
            // Dominance, the ceiling and the legal-only deferral (plan
            // `2026-12-14-partial-knowledge-navigation` D-2 to D-4), per (state, word) in a restricted search so channels of different words are
            // never compared.
            if !self.admit(query, (f, id), &mut cut) {
                continue;
            }
            expansions += 1;
            self.expand(query, id);
        }
        self.certify(cut, best.as_ref().map(|(route, _)| route));
        match best {
            Some((route, portals)) => {
                self.portals = portals;
                (Some(route), expansions)
            }
            None => (None, expansions),
        }
    }
}

/// Validates the request's endpoints on the mesh; returns the start and goal triangles.
fn endpoints(
    mesh: &NavMesh,
    access: &Access<'_>,
    scratch: &mut SegmentScratch,
    request: &PathRequestWithVision<'_>,
) -> Result<(u32, u32)> {
    let start = mesh
        .locate(request.start)
        .filter(|&t| access.open(t))
        .ok_or(MapError::InvalidStart(request.start))?;
    let goal = mesh
        .locate(request.goal)
        .filter(|&t| access.open(t))
        .ok_or(MapError::InvalidGoal(request.goal))?;
    if !segment_clear(
        mesh,
        access,
        scratch,
        request.goal,
        request.goal,
        request.radius,
    ) {
        return Err(MapError::InvalidGoal(request.goal));
    }
    Ok((start, goal))
}

/// Finds a route on the mesh for a disc of `request.radius` (D-4 to D-7).
///
/// # Errors
/// [`MapError::InvalidStart`] when the start is off the map or in a triangle the request may not
/// enter; [`MapError::InvalidGoal`] likewise, or when a disc does not fit at the goal;
/// [`MapError::NoPathFound`] when no channel admits the disc.
pub fn find_route(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
) -> Result<MeshRoute> {
    route(mesh, search, map, request, None)
}

/// A lane restriction: the terrain's cuts, `K` of the current mesh, and the target word.
#[derive(Debug, Clone, Copy)]
pub struct LaneRestriction<'a> {
    /// The terrain's cuts (D-2).
    pub cuts: &'a LaneCuts,
    /// `K`: the largest number of cuts any edge of the mesh crosses
    /// ([`LaneCuts::max_edge_crossings`]).
    pub bound: u32,
    /// The lane word the route must have.
    pub word: &'a LaneWord,
}

/// Finds the route of [`find_route`] restricted to one lane (D-5 of plan
/// `2026-11-10-group-routing`): TA* whose nodes carry the lane word of their portal-midpoint
/// polyline, which accepts a channel only when its word is `lane.word`. Nodes whose word strays
/// more than `lane.bound` letters from every prefix of the target are pruned, and the visit cap
/// counts per (triangle, entry edge, word), which bounds the search's work as the cap bounds
/// [`find_route`]'s (the module's invariants). Everything else is [`find_route`]'s: S11's
/// anytime loop to the incumbent, both passes, the retries, the legal-only search, the legality
/// check and the fallback.
///
/// # Errors
/// As [`find_route`]; [`MapError::NoPathFound`] also when no channel of that lane admits the
/// disc (the lane is too narrow, or the word names no route between the endpoints).
pub fn find_route_in_lane(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    lane: &LaneRestriction<'_>,
) -> Result<MeshRoute> {
    route(mesh, search, map, request, Some(lane))
}

/// [`find_route`] and [`find_route_in_lane`].
fn route(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    restriction: Option<&LaneRestriction<'_>>,
) -> Result<MeshRoute> {
    let access = Access::new(mesh, map, request);
    let (start_triangle, goal_triangle) = endpoints(mesh, &access, &mut search.segment, request)?;
    let (start, goal) = (request.start, request.goal);
    let straight = |expansions| MeshRoute {
        waypoints: vec![start, goal],
        total_length: start.distance(goal),
        turns: Vec::new(),
        fallback: false,
        zero_room: false,
        expansions,
        departed: false,
        widened: 0,
    };
    let lane = restriction.map(|r| LaneQuery {
        cuts: r.cuts,
        target: search.lanes.begin(r.word),
        bound: r.bound,
    });
    let straight_in_lane = restriction.is_none_or(|r| r.cuts.word(&[start, goal]) == *r.word);
    // The straight leg is taken only when it passes the segment predicate, even inside one
    // triangle: a triangle's interior can lie within the disc's radius of an obstacle on its edge
    // or corner (B-259). Otherwise TA* searches, one-triangle requests included.
    if straight_in_lane
        && segment_clear(
            mesh,
            &access,
            &mut search.segment,
            start,
            goal,
            request.radius,
        )
    {
        search.portals.clear();
        return Ok(straight(0));
    }
    let query = Query {
        mesh,
        access: &access,
        start,
        goal,
        goal_triangle,
        radius: request.radius,
        start_fits: segment_clear(
            mesh,
            &access,
            &mut search.segment,
            start,
            start,
            request.radius,
        ),
        end_checks: false,
        lane,
        legal_only: false,
    };
    let (route, legal, expansions) = search.two_pass(&query, start_triangle);
    let route = route.ok_or(MapError::NoPathFound { start, goal })?;
    let (route, legal, zero_room, pull) = search.retry_chain(&query, start_triangle, route, legal);
    let (route, widened) = match (pull, search.corner_rule) {
        (
            Some(strategy),
            CornerRule::Open {
                per_radius_permille,
            },
        ) => search.widen_open_corners(
            &query,
            (start_triangle, route),
            (strategy, per_radius_permille),
            restriction,
        ),
        _ => (route, 0),
    };
    let turns = route
        .anchors
        .iter()
        .filter_map(|anchor| match *anchor {
            Anchor::Vertex(v, side) => Some((mesh.vertex(v), side)),
            Anchor::Point(_) | Anchor::Pass(..) => None,
        })
        .collect();
    let departed = legal && route.departed;
    let (waypoints, fallback) = if legal {
        (route.waypoints, false)
    } else {
        search.fallbacks += 1;
        (portal_midpoints(mesh, start, goal, &search.portals), true)
    };
    let total_length = polyline_length(&waypoints);
    Ok(MeshRoute {
        waypoints,
        total_length,
        turns,
        fallback,
        zero_room,
        expansions,
        departed,
        widened,
    })
}

/// The length of the polyline `points`: the sum of its legs, world units.
fn polyline_length(points: &[SimVec2]) -> SimScalar {
    let mut length = SimScalar::ZERO;
    for pair in points.windows(2) {
        length += pair[0].distance(pair[1]);
    }
    length
}

/// The narrowest width of the channel `portals`, in cells squared: the least distance between
/// an obstacle on its left and one on its right. Left obstacles are the portals' left vertices
/// that block the request (a free vertex bounds nothing, plan `2026-11-19-partial-knowledge-funnel`
/// D-5) and the blocking edges of channel triangles on the left; right obstacles likewise. The
/// triangle corner widths TA* tests (Demyen and Buro, D-4) can miss a pair that lies in two
/// different triangles, such as a structure's face across from a long wall edge (plan
/// `2026-11-18-contour-footprints` Amendment 1), so the retry measures the pairs themselves. The
/// result can only be smaller than the room the channel has, which makes the fitted margin
/// smaller, never larger. [`SquaredWidth::UNBOUNDED`] for a channel of at most one portal.
// PERFORMANCE RATIONALE:
// Why: The width is needed only after two funnel pulls have failed, which is rare.
// What: Compare every left obstacle with every right one, and find each channel triangle by a
// scan of the mesh, instead of keeping the search's triangle sequence.
// Trade-off: Quadratic in the channel's length and linear in the mesh on that rare path, for no
// extra state in the search.
fn channel_width(query: &Query<'_>, portals: &[(u32, u32)]) -> SquaredWidth {
    let mesh = query.mesh;
    if portals.len() < 2 {
        return SquaredWidth::UNBOUNDED;
    }
    let mut left_edges = Vec::new();
    let mut right_edges = Vec::new();
    for pair in portals.windows(2) {
        let ((l1, r1), (l2, r2)) = (pair[0], pair[1]);
        let shared_left = l1 == l2;
        let shared = if shared_left { l1 } else { r1 };
        let a = if shared_left { r1 } else { l1 };
        let b = if shared_left { r2 } else { l2 };
        let triangle = (0..mesh.triangle_count())
            .map(|t| u32::try_from(t).unwrap_or(NONE))
            .find(|&t| {
                let v = mesh.triangle_vertices(t);
                [shared, a, b].iter().all(|x| v.contains(x))
            });
        let Some(t) = triangle else {
            continue;
        };
        let corner = mesh
            .triangle_vertices(t)
            .iter()
            .position(|&v| v == shared)
            .unwrap_or(0);
        if mesh.edge_blocks(t, corner, |u| query.access.open(u)) {
            // The edge opposite the shared vertex lies on the channel's other side.
            let edge = (mesh.vertex(a), mesh.vertex(b));
            if shared_left {
                right_edges.push(edge);
            } else {
                left_edges.push(edge);
            }
        }
    }
    let obstacle = |v: u32| mesh.vertex_blocks(v, |u| query.access.open(u));
    let left: Vec<LatticePoint> = portals
        .iter()
        .filter(|&&(l, _)| obstacle(l))
        .map(|&(l, _)| mesh.vertex(l))
        .collect();
    let right: Vec<LatticePoint> = portals
        .iter()
        .filter(|&&(_, r)| obstacle(r))
        .map(|&(_, r)| mesh.vertex(r))
        .collect();
    let mut width = SquaredWidth::UNBOUNDED;
    for &l in &left {
        for &r in &right {
            width = width.min(lattice_distance_sq(l, r));
        }
        for &(u, v) in &right_edges {
            width = width.min(lattice_point_segment_width(l, u, v));
        }
    }
    for &r in &right {
        for &(u, v) in &left_edges {
            width = width.min(lattice_point_segment_width(r, u, v));
        }
    }
    width
}

/// The corner margin a channel of squared width `width` has room for, around a disc of
/// `radius`: `min(CORNER_SAFETY_MARGIN, (w - 2 radius) / 2)`, with `w` the width's square root
/// rounded down to the raw grid, so the margin can only be smaller than the room. `None` when the
/// full margin fits (the earlier pulls already used it) or no room is left.
fn fitted_margin(width: SquaredWidth, radius: SimScalar) -> Option<SimScalar> {
    if width.is_unbounded() {
        return None;
    }
    let (num, den) = width.parts();
    // `num < 2^62`, so `num * 2^64 < 2^126`: the width in raw units squared, floored.
    let squared_raw = (u128::from(num) << 64) / u128::from(den.max(1));
    let width_raw = i64::try_from(squared_raw.isqrt()).unwrap_or(i64::MAX);
    let spare = SimScalar::from_raw(width_raw) - radius * 2;
    let margin = spare / 2;
    (margin > SimScalar::ZERO && margin < CORNER_SAFETY_MARGIN).then_some(margin)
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

/// Collects every blocking mesh contact within `request.radius` of `p` into `out` without
/// allocating beyond `out`'s existing capacity.
pub fn blocking_contacts_within(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    p: SimVec2,
    out: &mut Vec<WallContact>,
) {
    out.clear();
    let access = Access::new(mesh, map, request);
    if access.is_all_known() && mesh.contact_free_near(map, p, request.radius) {
        return;
    }
    collect_blocking_contacts(mesh, &access, &mut search.segment, p, request.radius, out);
}

/// Unpruned fixed-point reference of [`blocking_contacts_within`], for tests and diagnostics.
#[must_use]
pub fn blocking_contacts_within_exhaustive(
    mesh: &NavMesh,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    p: SimVec2,
) -> Vec<WallContact> {
    let access = Access::new(mesh, map, request);
    collect_blocking_contacts_exhaustive(mesh, &access, p, request.radius)
}

/// Collects every blocking mesh edge segment within `request.radius` of `p` into `out` without
/// allocating beyond `out`'s existing capacity.
pub fn blocking_segments_within(
    mesh: &NavMesh,
    search: &mut MeshSearch,
    map: &GameMap,
    request: &PathRequestWithVision<'_>,
    p: SimVec2,
    out: &mut Vec<WallSegment>,
) {
    out.clear();
    let access = Access::new(mesh, map, request);
    if access.is_all_known() && mesh.contact_free_near(map, p, request.radius) {
        return;
    }
    collect_blocking_segments(mesh, &access, &mut search.segment, p, request.radius, out);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_format::MapFile;
    use crate::StructureFootprint;
    use sim_types::{EntityId, FootprintShape};

    /// A point of the plan's hand-checked channels, in world units.
    fn at(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// Portals `(left x, left y, right x, right y)` whose ends all bound, except `skipped`.
    fn portals_of(ends: &[(f64, f64, f64, f64)], skipped: Option<SimVec2>) -> Vec<BoundPortal> {
        ends.iter()
            .map(|&(lx, ly, rx, ry)| {
                let (left, right) = (at(lx, ly), at(rx, ry));
                BoundPortal {
                    left,
                    right,
                    left_bounds: Some(left) != skipped,
                    right_bounds: Some(right) != skipped,
                    left_vertex: NONE,
                    right_vertex: NONE,
                    left_sigma: -1,
                    right_sigma: 1,
                }
            })
            .collect()
    }

    /// The funnel after each of `portals` as the search keeps it: advanced by one portal per
    /// node, and through every portal after the apex again when the apex moves before it.
    fn funnels_by_node(start: SimVec2, portals: &[BoundPortal]) -> Vec<PointFunnel> {
        let mut funnel = PointFunnel::at(start);
        let mut out = vec![funnel];
        for depth in 1..=portals.len() {
            let first = depth - 1;
            if !funnel.advance(
                &portals[first..depth],
                u32::try_from(depth).unwrap_or(u32::MAX),
            ) {
                let from = funnel.apex_depth as usize;
                assert!(funnel.advance(&portals[from..depth], funnel.apex_depth + 1));
            }
            out.push(funnel);
        }
        out
    }

    /// The largest `g + h` the channel bound gives along `portals` from `start` to `goal`: at
    /// each node, the funnel's bound to the next portal (or to the goal) plus that edge's
    /// distance to the goal.
    fn largest_f(start: SimVec2, goal: SimVec2, portals: &[BoundPortal]) -> SimScalar {
        let funnels = funnels_by_node(start, portals);
        funnels
            .iter()
            .enumerate()
            .map(|(depth, funnel)| {
                let (a, b) = portals
                    .get(depth)
                    .map_or((goal, goal), |portal| (portal.right, portal.left));
                funnel.bound_to(a, b) + point_segment_distance(goal, a, b)
            })
            .max()
            .unwrap_or(SimScalar::ZERO)
    }

    /// T4 of plan `2026-11-20-tastar-budget` (whole squares layout 23 q 0, r 0.75, a route of
    /// 42.975): the start (42.5, 55.5) lies on the line of the first portal's ends. With
    /// Mononen's strict crossing tests the funnel collapses onto the portal's far end and the
    /// bound reaches 48.9, so the search would stop on a longer channel (46.128 was found); the
    /// inclusive tests keep every node's `g + h` at most the route's length.
    #[test]
    fn a_start_on_the_first_portal_line_does_not_inflate_the_bound() {
        let ends = [
            (45.0, 58.0, 36.0, 49.0),
            (45.0, 57.0, 36.0, 49.0),
            (45.0, 57.0, 37.0, 49.0),
            (45.0, 56.0, 37.0, 49.0),
            (45.0, 56.0, 38.0, 49.0),
            (45.0, 55.0, 38.0, 49.0),
            (45.0, 54.0, 38.0, 49.0),
            (45.0, 53.0, 38.0, 49.0),
            (45.0, 53.0, 38.0, 48.0),
            (47.0, 44.0, 38.0, 48.0),
            (47.0, 44.0, 38.0, 47.0),
            (47.0, 44.0, 38.0, 46.0),
            (47.0, 44.0, 38.0, 45.0),
            (47.0, 44.0, 38.0, 44.0),
            (47.0, 43.0, 38.0, 44.0),
            (48.0, 41.0, 38.0, 44.0),
            (34.0, 34.0, 38.0, 44.0),
            (34.0, 34.0, 37.0, 44.0),
            (34.0, 34.0, 36.0, 44.0),
            (34.0, 34.0, 35.0, 44.0),
            (34.0, 34.0, 34.0, 44.0),
            (34.0, 34.0, 33.0, 44.0),
            (34.0, 34.0, 30.0, 34.0),
            (34.0, 30.0, 30.0, 34.0),
            (34.0, 30.0, 30.0, 30.0),
            (40.0, 17.0, 30.0, 30.0),
            (40.0, 16.0, 30.0, 30.0),
        ];
        let (start, goal) = (at(42.5, 55.5), at(16.5, 28.5));
        let portals = portals_of(&ends, None);
        assert_eq!(
            (at(45.0, 58.0) - start).cross_2d(at(36.0, 49.0) - start),
            SimScalar::ZERO,
            "the start is not on the first portal's line"
        );
        let f = largest_f(start, goal, &portals);
        assert!(
            f <= SimScalar::from_num(42.975),
            "a bound of {} beyond 42.975",
            f.to_f32()
        );
    }

    /// One draw of the partial-knowledge layout corpus's generator (`SplitMix64`), below
    /// `bound`: the generator of `tests/support/layouts.rs`, which this module cannot include.
    fn layout_draw(state: &mut u64, bound: u64) -> u64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        z % bound
    }

    /// The corpus's footprints: `Place` size in cells, then the contour in quarter cells.
    const SHAPES: [(u8, u8, u16, u16, u16); 7] = [
        (5, 5, 10, 10, 6),
        (3, 3, 6, 6, 2),
        (3, 3, 6, 6, 3),
        (2, 2, 4, 4, 2),
        (2, 2, 2, 2, 1),
        (1, 1, 2, 2, 0),
        (3, 2, 6, 4, 2),
    ];

    /// The shipped terrain radii, in sixteenths of a cell.
    const RADII: [i64; 9] = [5, 6, 8, 9, 10, 12, 14, 15, 16];

    /// Knowledge of a corpus layout's structures.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Knowledge {
        /// Each structure known or not as a whole.
        Whole,
        /// Each cell known or not.
        PerCell,
        /// Every structure known.
        All,
    }

    /// The default arena, loaded from its shipped file.
    fn default_arena() -> std::result::Result<GameMap, String> {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/default_arena.scmap.ron");
        let file = MapFile::load(&path).map_err(|e| e.to_string())?;
        let document = file.decode().map_err(|e| e.to_string())?;
        document.to_game_map().map_err(|e| e.to_string())
    }

    /// One request of a corpus layout: start, goal, radius.
    type LayoutRequest = (SimVec2, SimVec2, SimScalar);

    /// A corpus layout: the map, the knowledge mask (`None`: all known) and its requests.
    type Layout = (GameMap, Option<Vec<bool>>, Vec<LayoutRequest>);

    /// Layout `number` of the corpus: the map with every structure, the knowledge mask (`None`
    /// when every structure is known) and the 16 requests in draw order.
    fn layout(
        number: u64,
        contours: bool,
        knowledge: Knowledge,
    ) -> std::result::Result<Layout, String> {
        let mut state = number.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5eed;
        let mut map = default_arena()?;
        let count = 2 + u32::try_from(number % 12).unwrap_or(0);
        let (mut placed, mut whole) = (0, Vec::new());
        for attempt in 0..count * 6 {
            if placed == count {
                break;
            }
            let (width, height, half_width_q, half_height_q, chamfer_q) =
                SHAPES[usize::try_from(layout_draw(&mut state, 7)).unwrap_or(0)];
            let cell = (
                u32::try_from(layout_draw(&mut state, u64::from(map.width() - 5))).unwrap_or(0),
                u32::try_from(layout_draw(&mut state, u64::from(map.height() - 5))).unwrap_or(0),
            );
            let is_known = layout_draw(&mut state, 2) == 0;
            let footprint = if contours {
                StructureFootprint {
                    width,
                    height,
                    shape: FootprintShape::Box {
                        half_width_q,
                        half_height_q,
                        chamfer_q,
                    },
                }
            } else {
                StructureFootprint::square(width, height)
            };
            if map
                .place_structure(EntityId(40_000 + attempt), cell, footprint)
                .is_ok()
            {
                placed += 1;
                whole.push((EntityId(40_000 + attempt), is_known));
            }
        }
        let width = map.width();
        let mut known = vec![false; (map.width() * map.height()) as usize];
        for (id, structure) in map.structures() {
            let is_known = whole.iter().any(|&(w, k)| w == *id && k);
            let (left, top) = structure.top_left;
            for y in top..top + u32::from(structure.height) {
                for x in left..left + u32::from(structure.width) {
                    known[(y * width + x) as usize] = if knowledge == Knowledge::PerCell {
                        layout_draw(&mut state, 2) == 0
                    } else {
                        is_known
                    };
                }
            }
        }
        let mut requests = Vec::new();
        for _ in 0..16 {
            let mut centre = || {
                let x = u32::try_from(layout_draw(&mut state, u64::from(map.width()))).unwrap_or(0);
                let y =
                    u32::try_from(layout_draw(&mut state, u64::from(map.height()))).unwrap_or(0);
                map.cell_to_world_center(x, y).map_err(|e| e.to_string())
            };
            let (start, goal) = (centre()?, centre()?);
            let sixteenths = RADII[usize::try_from(layout_draw(&mut state, 9)).unwrap_or(0)];
            requests.push((start, goal, SimScalar::from_raw(sixteenths << 28)));
        }
        let known = (knowledge != Knowledge::All).then_some(known);
        Ok((map, known, requests))
    }

    /// What [`audit_channels`] found over the channels of one search.
    #[derive(Default)]
    struct Audit {
        /// Channels that reached the goal with a legal pull.
        legal_channels: u32,
        /// Nodes on those channels whose `g + h` exceeds the pull's length: `(g + h, length)`.
        excess: Vec<(f32, f32)>,
        /// Nodes whose incremental funnel differs from the funnel recomputed from the start.
        diverged: u32,
        /// Nodes audited.
        nodes: u32,
        /// Nodes whose incremental clearance funnel differs from the one recomputed from the
        /// start through their channel (P-2 of plan `2026-12-14-partial-knowledge-navigation`).
        clearance_diverged: u32,
        /// Nodes whose clearance funnel has bent (its apex is a vertex).
        bent: u32,
        /// Nodes whose clearance funnel is covered at their depth.
        covered: u32,
        /// Nodes whose clearance funnel is pinched.
        pinched: u32,
        /// Nodes whose clearance funnel is relaxed (left out a clampable end, Amendment 2).
        relaxed: u32,
    }

    /// Runs TA*'s first pass for `request` as `route` sets it up and checks every node it
    /// pushed: its incremental funnel equals the funnel recomputed from the start through its
    /// channel (R-5), and on every channel that reaches the goal with a legal inscribed pull,
    /// every node's `g + h` is at most the pull's length (D-1's admissibility).
    fn audit_channels(
        mesh: &NavMesh,
        search: &mut MeshSearch,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
    ) -> Audit {
        let mut audit = Audit::default();
        first_pass(mesh, search, map, request, |search, query, _| {
            audit_search(search, query, request, &mut audit);
        });
        audit
    }

    /// Sets up `request`'s query as `route` does and runs `then` with the search, the query and
    /// the start triangle. Nothing runs for a request `route` answers without a search (an
    /// invalid endpoint, or a straight segment that passes the segment predicate).
    fn with_query(
        mesh: &NavMesh,
        search: &mut MeshSearch,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        then: impl FnOnce(&mut MeshSearch, &Query<'_>, u32),
    ) {
        let access = Access::new(mesh, map, request);
        let Ok((start_triangle, goal_triangle)) =
            endpoints(mesh, &access, &mut search.segment, request)
        else {
            return;
        };
        let (start, goal, radius) = (request.start, request.goal, request.radius);
        if segment_clear(mesh, &access, &mut search.segment, start, goal, radius) {
            return;
        }
        let query = Query {
            mesh,
            access: &access,
            start,
            goal,
            goal_triangle,
            radius,
            start_fits: segment_clear(mesh, &access, &mut search.segment, start, start, radius),
            end_checks: false,
            lane: None,
            legal_only: false,
        };
        then(search, &query, start_triangle);
    }

    /// Runs TA*'s first pass for `request` as `route` sets it up, then `then` with the search, the
    /// query and the pass's route (see [`with_query`]).
    fn first_pass(
        mesh: &NavMesh,
        search: &mut MeshSearch,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        then: impl FnOnce(&mut MeshSearch, &Query<'_>, Option<FunnelRoute>),
    ) {
        with_query(
            mesh,
            search,
            map,
            request,
            |search, query, start_triangle| {
                let (route, _) = search.ta_star(query, start_triangle);
                then(search, query, route);
            },
        );
    }

    /// The checks of [`audit_channels`] on the nodes of the search just run.
    fn audit_search(
        search: &mut MeshSearch,
        query: &Query<'_>,
        request: &PathRequestWithVision<'_>,
        audit: &mut Audit,
    ) {
        let (mesh, start, goal) = (query.mesh, query.start, query.goal);
        let (start_triangle, goal_triangle) = (search.nodes[0].triangle, query.goal_triangle);
        let (s, g) = (
            mesh.triangle_vertices(start_triangle),
            mesh.triangle_vertices(goal_triangle),
        );
        for id in 0..u32::try_from(search.nodes.len()).unwrap_or(0) {
            search.collect_portals(mesh, id);
            let channel = search.portals.clone();
            let portals: Vec<BoundPortal> = channel
                .iter()
                .map(|&portal| search.bound_portal(query, portal))
                .collect();
            let mut recomputed = PointFunnel::at(start);
            recomputed.advance(&portals, 1);
            let kept = search.nodes[id as usize].funnel;
            if (kept.apex, kept.length) != (recomputed.apex, recomputed.length) {
                audit.diverged += 1;
            }
            let node = search.nodes[id as usize];
            audit_clearance(search, query, (id, node), &portals, audit);
            if node.triangle != goal_triangle || node.parent == NONE {
                continue;
            }
            let route = radius_funnel(
                mesh,
                (start, goal),
                &channel,
                &[s[0], s[1], s[2], g[0], g[1], g[2]],
                (
                    request.radius + CORNER_SAFETY_MARGIN,
                    Emission::Inscribed { dip: ARC_CHORD_DIP },
                    PullStrategy::Shrunk,
                ),
                &mut Obstacles {
                    access: query.access,
                    segment: &mut search.segment,
                    scratch: &mut search.funnel,
                },
            );
            if !search.is_legal(query, &route) {
                continue;
            }
            audit.legal_channels += 1;
            let mut current = id;
            while current != NONE {
                let on = search.nodes[current as usize];
                if on.g + on.h > route.length {
                    audit
                        .excess
                        .push(((on.g + on.h).to_f32(), route.length.to_f32()));
                }
                current = on.parent;
            }
        }
    }

    /// P-2's check of node `id` (D-1 of plan `2026-12-14-partial-knowledge-navigation`): its
    /// incremental clearance funnel equals the one recomputed from the start through `portals`,
    /// its channel's portals, including the interned channel since the apex (re-interned from the
    /// node's triangles, which returns the same entry when the channel is already in the trie).
    fn audit_clearance(
        search: &mut MeshSearch,
        query: &Query<'_>,
        (id, node): (u32, Node),
        portals: &[BoundPortal],
        audit: &mut Audit,
    ) {
        let rho = query.radius + CORNER_SAFETY_MARGIN;
        let mut recomputed = ClearanceFunnel::at(query.start);
        assert!(
            recomputed.advance(portals, 1, rho),
            "the start apex never moves back"
        );
        recomputed.since_apex = if node.parent == NONE {
            search.intern_apex(APEX_TRIE_ROOT, node.triangle)
        } else {
            search.since_apex((node.parent, node.triangle), recomputed.apex_depth)
        };
        let kept = node.clearance;
        audit.nodes += 1;
        audit.clearance_diverged += u32::from(kept != recomputed);
        audit.bent += u32::from(kept.apex_key() != super::super::clearance::Apex::Start);
        audit.covered += u32::from(kept.covered(node.depth));
        audit.pinched += u32::from(kept.pinched);
        audit.relaxed += u32::from(kept.relaxed);
        if kept != recomputed && audit.clearance_diverged == 1 {
            eprintln!("node {id}: kept {kept:?}, recomputed {recomputed:?}");
        }
    }

    /// One of P-1's and P-2's maps (plan `2026-12-14-partial-knowledge-navigation` §7): a 24 × 24
    /// open map with 3 to 8 seeded structures of the corpus's shapes (contours for an odd
    /// `number`, full squares for an even one), each known as a whole or cell by cell (by
    /// `number / 2`'s parity), and 16 requests between seeded cell centres with shipped radii.
    fn small_layout(number: u64) -> std::result::Result<Layout, String> {
        let mut state = number.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x0d0e;
        let mut map = GameMap::new(24, 24, crate::MapCell::default_ground(crate::CliffLevel(0)))
            .map_err(|e| e.to_string())?;
        let count = 3 + u32::try_from(layout_draw(&mut state, 6)).unwrap_or(0);
        for attempt in 0..count * 6 {
            let (width, height, half_width_q, half_height_q, chamfer_q) =
                SHAPES[usize::try_from(layout_draw(&mut state, 7)).unwrap_or(0)];
            let cell = (
                u32::try_from(layout_draw(&mut state, 19)).unwrap_or(0),
                u32::try_from(layout_draw(&mut state, 19)).unwrap_or(0),
            );
            let footprint = if number % 2 == 1 {
                StructureFootprint {
                    width,
                    height,
                    shape: FootprintShape::Box {
                        half_width_q,
                        half_height_q,
                        chamfer_q,
                    },
                }
            } else {
                StructureFootprint::square(width, height)
            };
            // A refused placement (overlap, off the map) is a draw that places nothing.
            if map
                .place_structure(EntityId(50_000 + attempt), cell, footprint)
                .is_ok()
                && map.structures().len() == count as usize
            {
                break;
            }
        }
        let per_cell = (number / 2) % 2 == 1;
        let mut known = vec![false; 24 * 24];
        for structure in map.structures().values() {
            let whole = layout_draw(&mut state, 2) == 0;
            let (left, top) = structure.top_left;
            for y in top..top + u32::from(structure.height) {
                for x in left..left + u32::from(structure.width) {
                    known[(y * 24 + x) as usize] = if per_cell {
                        layout_draw(&mut state, 2) == 0
                    } else {
                        whole
                    };
                }
            }
        }
        let mut requests = Vec::new();
        for _ in 0..16 {
            let mut centre = || {
                let x = u32::try_from(layout_draw(&mut state, 24)).unwrap_or(0);
                let y = u32::try_from(layout_draw(&mut state, 24)).unwrap_or(0);
                map.cell_to_world_center(x, y).map_err(|e| e.to_string())
            };
            let (start, goal) = (centre()?, centre()?);
            let sixteenths = RADII[usize::try_from(layout_draw(&mut state, 9)).unwrap_or(0)];
            requests.push((start, goal, SimScalar::from_raw(sixteenths << 28)));
        }
        Ok((map, Some(known), requests))
    }

    /// P-2 of plan `2026-12-14-partial-knowledge-navigation` (D-1): on 64 of P-1's seeded small
    /// maps, every node TA*'s first pass pushes carries the clearance funnel recomputed from the
    /// start through its channel (apex, depth, arrival, `L`, sides, the channel since the apex,
    /// pinched; covered follows from them), and enough of them bend and are covered for the
    /// equality to test the funnel's steps.
    #[test]
    fn the_clearance_funnel_is_incremental() -> std::result::Result<(), String> {
        let mut total = Audit::default();
        for number in 0..64 {
            let (map, known, requests) = small_layout(number)?;
            let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
            let mut search = MeshSearch::default();
            for (start, goal, radius) in requests {
                let request = PathRequestWithVision {
                    start,
                    goal,
                    radius,
                    vision: None,
                    block_unexplored_ramps: false,
                    known_structures: known.as_deref(),
                    class: crate::TerrainClass::GROUND,
                };
                let audit = audit_channels(&mesh, &mut search, &map, &request);
                total.nodes += audit.nodes;
                total.clearance_diverged += audit.clearance_diverged;
                total.bent += audit.bent;
                total.covered += audit.covered;
                total.pinched += audit.pinched;
                total.relaxed += audit.relaxed;
            }
        }
        eprintln!(
            "{} nodes: {} bent, {} covered, {} pinched, {} relaxed, {} diverged",
            total.nodes,
            total.bent,
            total.covered,
            total.pinched,
            total.relaxed,
            total.clearance_diverged
        );
        assert_eq!(total.clearance_diverged, 0);
        assert!(total.nodes > 10_000, "only {} nodes", total.nodes);
        assert!(total.bent > total.nodes / 10, "only {} bent", total.bent);
        assert!(
            total.covered > total.nodes / 10,
            "only {} covered",
            total.covered
        );
        assert!(
            total.relaxed > 0 && total.relaxed < total.nodes,
            "the relaxed flag is not tested: {} of {} nodes",
            total.relaxed,
            total.nodes
        );
        Ok(())
    }

    /// P-1's per-state guard: the most expansions either arm makes at a state (the base's
    /// planning arm, the visit cap at its `u8` maximum).
    const P1_GUARD: u16 = 255;

    /// P-1's model length of node `id`'s channel (plan `2026-12-14-partial-knowledge-navigation`):
    /// the clearance funnel recomputed from the start through its portals and a last portal at the
    /// goal, to the goal; `None` when it is pinched.
    fn model_length(search: &mut MeshSearch, query: &Query<'_>, id: u32) -> Option<SimScalar> {
        search.collect_portals(query.mesh, id);
        let channel = search.portals.clone();
        let mut portals: Vec<BoundPortal> = channel
            .iter()
            .map(|&portal| search.bound_portal(query, portal))
            .collect();
        portals.push(BoundPortal {
            left: query.goal,
            right: query.goal,
            left_bounds: true,
            right_bounds: true,
            left_vertex: NONE,
            right_vertex: NONE,
            left_sigma: 0,
            right_sigma: 0,
        });
        let rho = query.radius + CORNER_SAFETY_MARGIN;
        let mut funnel = ClearanceFunnel::at(query.start);
        assert!(
            funnel.advance(&portals, 1, rho),
            "the start apex never moves back"
        );
        funnel.length_to(query.goal, rho)
    }

    /// TA* on P-1's model: the search of `ta_star` (the same start, children, dominance and
    /// ceiling), with each goal arrival's model length in place of its pull, and S11's termination
    /// on the least model length. `f` bounds the model length from below (the point funnel through
    /// the same portals). Returns the least model length of a channel that is not pinched, and the
    /// expansions, or `None` when the ceiling discarded an arrival.
    fn model_search(
        search: &mut MeshSearch,
        query: &Query<'_>,
        start_triangle: u32,
    ) -> Option<(Option<SimScalar>, u32)> {
        search.begin(query, start_triangle);
        let mut best: Option<SimScalar> = None;
        let mut expansions = 0;
        let mut cut = None;
        while let Some(Reverse((f, _, id))) = search.open.pop() {
            if best.is_some_and(|best| f >= best.raw()) {
                break;
            }
            let node = search.nodes[id as usize];
            if node.triangle == query.goal_triangle {
                if let Some(length) = model_length(search, query, id) {
                    best = Some(best.map_or(length, |best| best.min(length)));
                }
                if node.parent != NONE {
                    continue;
                }
            }
            if search.admit(query, (f, id), &mut cut) {
                expansions += 1;
                search.expand(query, id);
            }
        }
        cut.is_none().then_some((best, expansions))
    }

    /// P-1 of plan `2026-12-14-partial-knowledge-navigation` (D-2 is sound on the model): on 128 of
    /// the seeded small maps, the least model length (the clearance path of a channel that is not
    /// pinched) that TA* with dominance reaches equals that of the exhaustive search (no
    /// dominance), to one raw unit, request by request; and dominance prunes enough for the
    /// comparison to test it. Both arms run under one per-state guard of [`P1_GUARD`] expansions
    /// instead of the ceiling, so that the exhaustive arm ends where no channel to the goal is
    /// unpinched (it then searches every simple channel); a request on which the guard discards
    /// an arrival in either arm is not decided (reported, not asserted).
    #[test]
    fn dominance_keeps_the_least_clearance_channel() -> std::result::Result<(), String> {
        let (mut compared, mut differ, mut pruned_work, mut exhaustive_work) = (0u32, 0u32, 0, 0);
        let mut undecided = 0u32;
        for number in 0..128 {
            let (map, known, requests) = small_layout(number)?;
            let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
            let mut search = MeshSearch::default();
            for (start, goal, radius) in requests {
                let request = PathRequestWithVision {
                    start,
                    goal,
                    radius,
                    vision: None,
                    block_unexplored_ramps: false,
                    known_structures: known.as_deref(),
                    class: crate::TerrainClass::GROUND,
                };
                with_query(
                    &mesh,
                    &mut search,
                    &map,
                    &request,
                    |search, query, start| {
                        search.test_arm = Some((true, P1_GUARD));
                        let pruned = model_search(search, query, start);
                        search.test_arm = Some((false, P1_GUARD));
                        let exhaustive = model_search(search, query, start);
                        search.test_arm = None;
                        let (Some((pruned, work)), Some((exhaustive, all))) = (pruned, exhaustive)
                        else {
                            undecided += 1;
                            return;
                        };
                        pruned_work += work;
                        exhaustive_work += all;
                        compared += 1;
                        let close = match (pruned, exhaustive) {
                            (Some(a), Some(b)) => (a.raw() - b.raw()).abs() <= 1,
                            (a, b) => a.is_none() && b.is_none(),
                        };
                        if !close {
                            differ += 1;
                            eprintln!(
                                "map {number}: {start:?} -> {goal:?} r {}: dominance {pruned:?}, \
                             exhaustive {exhaustive:?}",
                                radius.to_f32()
                            );
                        }
                    },
                );
            }
        }
        eprintln!(
            "{compared} decided requests: {differ} differ, {undecided} undecided; {pruned_work} \
             expansions with dominance, {exhaustive_work} without"
        );
        assert_eq!(differ, 0);
        assert!(compared > 500, "only {compared} requests searched");
        assert!(
            pruned_work < exhaustive_work,
            "dominance pruned nothing ({pruned_work} of {exhaustive_work})"
        );
        Ok(())
    }

    /// Amendment 2 part 1 of plan `2026-12-14-partial-knowledge-navigation`: the legal-only pass
    /// applies no dominance. On 64 of the seeded small maps, a legal-only pass with the rule on
    /// expands exactly the nodes of the same pass with the rule off, and reaches the same least
    /// model length, while the first pass of the same requests prunes (so the maps exercise the
    /// rule).
    #[test]
    fn the_legal_only_pass_compares_nothing() -> std::result::Result<(), String> {
        let (mut searched, mut first_pruned) = (0u32, 0u32);
        for number in 0..64 {
            let (map, known, requests) = small_layout(number)?;
            let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
            let mut search = MeshSearch::default();
            for (start, goal, radius) in requests {
                let request = PathRequestWithVision {
                    start,
                    goal,
                    radius,
                    vision: None,
                    block_unexplored_ramps: false,
                    known_structures: known.as_deref(),
                    class: crate::TerrainClass::GROUND,
                };
                let mut outcome: Option<std::result::Result<bool, String>> = None;
                with_query(
                    &mesh,
                    &mut search,
                    &map,
                    &request,
                    |search, query, start| {
                        let arm = |search: &mut MeshSearch, query: &Query<'_>, rule| {
                            search.test_arm = Some((rule, P1_GUARD));
                            let result = model_search(search, query, start);
                            search.test_arm = None;
                            result
                        };
                        let first = (arm(search, query, true), arm(search, query, false));
                        let legal_only = Query {
                            legal_only: true,
                            ..*query
                        };
                        let (with_rule, without) = (
                            arm(search, &legal_only, true),
                            arm(search, &legal_only, false),
                        );
                        outcome = Some(if with_rule == without {
                            Ok(matches!(first, (Some((_, a)), Some((_, b))) if a < b))
                        } else {
                            Err(format!(
                                "map {number}: {start:?} -> {goal:?}: legal-only {with_rule:?} \
                                 with the rule, {without:?} without"
                            ))
                        });
                    },
                );
                if let Some(outcome) = outcome {
                    searched += 1;
                    first_pruned += u32::from(outcome?);
                }
            }
        }
        eprintln!("{searched} searched requests, the first pass pruned on {first_pruned}");
        assert!(searched > 250, "only {searched} requests searched");
        assert!(first_pruned > 0, "the rule pruned no first pass");
        Ok(())
    }

    /// The per-state half of P-12 of plan `2026-12-14-partial-knowledge-navigation`: on a 24 × 24
    /// map with a 16 × 16 footprint of unknown 1 × 1 structures (the known 2 × 2 block in its
    /// middle), every request across the footprint expands no (triangle, entry edge) state more
    /// than [`NAV_TA_STAR_STATE_EXPANSIONS`] times in a pass.
    #[test]
    fn no_state_exceeds_the_ceiling() -> std::result::Result<(), String> {
        let mut map = GameMap::new(24, 24, crate::MapCell::default_ground(crate::CliffLevel(0)))
            .map_err(|e| e.to_string())?;
        let mut known = vec![false; 24 * 24];
        for y in 4..20 {
            for x in 4..20 {
                map.place_structure(
                    EntityId(60_000 + y * 24 + x),
                    (x, y),
                    StructureFootprint::square(1, 1),
                )
                .map_err(|e| e.to_string())?;
                known[(y * 24 + x) as usize] = (11..=12).contains(&x) && (11..=12).contains(&y);
            }
        }
        let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
        let mut search = MeshSearch::default();
        let (mut searched, mut most) = (0, 0);
        for radius in [SimScalar::HALF, SimScalar::ONE] {
            for a in 4..20 {
                let centre = |x, y| map.cell_to_world_center(x, y).map_err(|e| e.to_string());
                for (start, goal) in [
                    (centre(2, a)?, centre(21, 23 - a)?),
                    (centre(a, 2)?, centre(23 - a, 21)?),
                ] {
                    let request = PathRequestWithVision {
                        start,
                        goal,
                        radius,
                        vision: None,
                        block_unexplored_ramps: false,
                        known_structures: Some(&known),
                        class: crate::TerrainClass::GROUND,
                    };
                    first_pass(&mesh, &mut search, &map, &request, |search, _, _| {
                        searched += 1;
                        most = most.max(search.fronts.most_expansions());
                    });
                }
            }
        }
        eprintln!("{searched} searched requests, at most {most} expansions at a state");
        assert_eq!(
            searched, 64,
            "a request across the centre took its straight leg"
        );
        assert!(most <= NAV_TA_STAR_STATE_EXPANSIONS);
        assert!(most > 1, "no state was reached twice");
        Ok(())
    }

    /// D-1's geometry on a hand-built channel (plan `2026-12-14-partial-knowledge-navigation`): a
    /// path from the origin east past the corner C (10, 0), clockwise, and south past the corner D
    /// (10, −10), clockwise, with free ends opposite. Advanced through the portals and a last
    /// portal at the goal (0, −12), the funnel bends at C, then at D, and its `L` is the tangent
    /// from the origin to C's circle, `√(100 − ρ²)`, plus the arc on C from the tangent's
    /// direction to straight south, `ρ (π/2 + asin(ρ / 10))`, plus the straight 10 to D's circle;
    /// it meets D's circle heading south. One binary angle unit of arc is `ρ · 9.6 × 10⁻⁵`.
    #[test]
    fn the_clearance_funnel_rounds_two_corners() {
        let rho = SimScalar::ONE;
        let end = |(x, y): (f64, f64), vertex: u32, free: bool| (at(x, y), vertex, free);
        let portal = |l: (SimVec2, u32, bool), r: (SimVec2, u32, bool)| BoundPortal {
            left: l.0,
            right: r.0,
            left_bounds: true,
            right_bounds: true,
            left_vertex: l.1,
            right_vertex: r.1,
            left_sigma: if l.2 { 0 } else { -1 },
            right_sigma: i32::from(!r.2),
        };
        let (c, d) = (end((10.0, 0.0), 1, false), end((10.0, -10.0), 2, false));
        let goal = end((0.0, -12.0), 9, true);
        let portals = [
            portal(end((10.0, 5.0), 3, true), c),
            portal(end((15.0, -5.0), 4, true), c),
            portal(end((15.0, -10.0), 5, true), d),
            portal(end((10.0, -15.0), 6, true), d),
            portal(goal, goal),
        ];
        let mut funnel = ClearanceFunnel::at(at(0.0, 0.0));
        for depth in 1..=portals.len() {
            let at_depth = u32::try_from(depth).unwrap_or(u32::MAX);
            if !funnel.advance(&portals[depth - 1..depth], at_depth, rho) {
                let from = funnel.apex_depth as usize;
                assert!(funnel.advance(&portals[from..depth], funnel.apex_depth + 1, rho));
            }
        }
        assert!(!funnel.pinched);
        assert_eq!(
            (funnel.apex.vertex, funnel.apex.sigma),
            (2, 1),
            "{funnel:?}"
        );
        assert_eq!(funnel.apex_depth, 4);
        let r = 1.0_f64;
        let expected =
            (100.0 - r * r).sqrt() + r * (std::f64::consts::FRAC_PI_2 + (r / 10.0).asin()) + 10.0;
        let error = (f64::from(funnel.length.to_f32()) - expected).abs();
        assert!(
            error < 1e-3,
            "L {} against {expected}",
            funnel.length.to_f32()
        );
        assert!(
            (funnel.arrival - at(0.0, -1.0)).length() < SimScalar::from_num(1e-4),
            "arrival {:?}",
            funnel.arrival
        );
    }

    /// T5 of plan `2026-11-20-tastar-budget` (per-cell squares layout 142 q 0, r 1.0, a route of
    /// 34.324): the free vertex (26, 26) is 1.0 from the known corner (25, 26), within `rho`
    /// 1.05, so the radius funnel clamps that portal end outwards and the route passes beyond it
    /// (x 26.42 at y 26). The channel bound gives that end no side, and no node of any channel
    /// with a legal pull bounds the route above its length.
    #[test]
    fn a_clamped_free_end_bounds_nothing() -> std::result::Result<(), String> {
        let (map, known, requests) = layout(142, false, Knowledge::PerCell)?;
        let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
        let (start, goal, radius) = requests[0];
        assert_eq!(
            (start, goal, radius),
            (at(21.5, 20.5), at(40.5, 48.5), SimScalar::ONE),
            "layout 142 q 0 is not the plan's request"
        );
        let request = PathRequestWithVision {
            start,
            goal,
            radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: known.as_deref(),
            class: crate::TerrainClass::GROUND,
        };
        let mut search = MeshSearch::default();
        let route = find_route(&mesh, &mut search, &map, &request).map_err(|e| e.to_string())?;
        assert!(!route.fallback);
        // The clamped end is a portal end of the route's channel, and clampable.
        let access = Access::new(&mesh, &map, &request);
        let query = Query {
            mesh: &mesh,
            access: &access,
            start,
            goal,
            goal_triangle: 0,
            radius,
            start_fits: true,
            end_checks: false,
            lane: None,
            legal_only: false,
        };
        search.begin_clampable(mesh.vertex_count());
        let channel = search.portals.clone();
        let clamped = at(26.0, 26.0);
        let portals: Vec<BoundPortal> = channel
            .iter()
            .map(|&portal| search.bound_portal(&query, portal))
            .collect();
        assert!(
            portals
                .iter()
                .any(|p| (p.right == clamped && !p.right_bounds)
                    || (p.left == clamped && !p.left_bounds)),
            "(26, 26) is not a clampable end of the channel"
        );
        let f = largest_f(start, goal, &portals);
        assert!(
            f <= route.total_length,
            "the channel bound {} exceeds the route's {}",
            f.to_f32(),
            route.total_length.to_f32()
        );
        let audit = audit_channels(&mesh, &mut search, &map, &request);
        assert!(audit.legal_channels > 0);
        assert!(audit.excess.is_empty(), "{:?}", audit.excess);
        Ok(())
    }

    /// D-2 of plan `2026-11-20-tastar-budget` on T1 (whole squares layout 25 q 11) and T7 (113
    /// q 1): after the first route the search runs until every open node's `f` is at least the
    /// best route's length (S11's termination). On `main` the budget of 256 pops after the first
    /// route ended both with open channels bounded below the route; with D-1, T1 ends on its own
    /// after 29 expansions, while T7 still ran into the budget, so T7 is what holds D-2.
    #[test]
    fn the_search_ends_on_the_incumbent() -> std::result::Result<(), String> {
        for (number, q) in [(25, 11), (113, 1)] {
            let (map, known, requests) = layout(number, false, Knowledge::Whole)?;
            let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
            let (start, goal, radius) = requests[q];
            let request = PathRequestWithVision {
                start,
                goal,
                radius,
                vision: None,
                block_unexplored_ramps: false,
                known_structures: known.as_deref(),
                class: crate::TerrainClass::GROUND,
            };
            let mut search = MeshSearch::default();
            let mut routed = false;
            first_pass(&mesh, &mut search, &map, &request, |search, _, route| {
                let Some(route) = route else {
                    return;
                };
                routed = true;
                let below: Vec<f32> = search
                    .open
                    .iter()
                    .filter(|Reverse((f, _, _))| *f < route.length.raw())
                    .map(|Reverse((f, _, _))| SimScalar::from_raw(*f).to_f32())
                    .collect();
                assert!(
                    below.is_empty(),
                    "layout {number} q {q}: the search ended with {} open channels below the \
                     route's {}: {below:?}",
                    below.len(),
                    route.length.to_f32()
                );
            });
            assert!(routed, "layout {number} q {q} is routed by a search");
        }
        Ok(())
    }

    /// D-1 of plan `2026-11-20-tastar-budget`: over the four partial-knowledge layout corpora at
    /// test size (40 layouts each: squares and contours, knowledge per structure and per cell)
    /// and the all-known corpus, no node on a channel with a legal pull bounds the route above
    /// the pull's length, and every node's incremental funnel is the funnel recomputed from the
    /// start.
    #[test]
    fn channel_bounds_never_exceed_a_legal_pull() -> std::result::Result<(), String> {
        let corpora = [
            (false, Knowledge::Whole),
            (true, Knowledge::Whole),
            (false, Knowledge::PerCell),
            (true, Knowledge::PerCell),
            (false, Knowledge::All),
        ];
        let mut search = MeshSearch::default();
        let (mut channels, mut excess, mut diverged) = (0u32, Vec::new(), 0u32);
        for (contours, knowledge) in corpora {
            for number in 0..40 {
                let (map, known, requests) = layout(number, contours, knowledge)?;
                let mesh = NavMesh::build(&map).map_err(|e| e.to_string())?;
                for (start, goal, radius) in requests {
                    let request = PathRequestWithVision {
                        start,
                        goal,
                        radius,
                        vision: None,
                        block_unexplored_ramps: false,
                        known_structures: known.as_deref(),
                        class: crate::TerrainClass::GROUND,
                    };
                    let audit = audit_channels(&mesh, &mut search, &map, &request);
                    channels += audit.legal_channels;
                    diverged += audit.diverged;
                    excess.extend(audit.excess.iter().map(|&e| (number, contours, e)));
                }
            }
        }
        eprintln!(
            "{channels} legal channels audited, {} excess, {diverged} diverged",
            excess.len()
        );
        assert!(channels > 1_000, "only {channels} channels audited");
        assert!(excess.is_empty(), "bounds beyond a legal pull: {excess:?}");
        assert_eq!(
            diverged, 0,
            "incremental funnels that differ from the recomputed"
        );
        Ok(())
    }

    /// Amendment 1: the fitted margin is half the spare width, floored to the raw grid, and only
    /// when it is positive and below the full margin.
    #[test]
    fn the_fitted_margin_is_half_the_spare_width() {
        let cell = SquaredWidth::whole(1);
        let spare = SimScalar::from_raw(CORNER_SAFETY_MARGIN.raw() / 4);
        let radius = (SimScalar::ONE - spare) / 2;
        let margin = fitted_margin(cell, radius);
        assert_eq!(margin, Some((SimScalar::ONE - radius * 2) / 2));
        // The radius was halved with rounding down, so the spare is at most one raw unit more.
        assert!(margin.is_some_and(|m| m * 2 <= spare + SimScalar::EPSILON && m > SimScalar::ZERO));
        // Room for the full margin: no retry.
        let roomy = (SimScalar::ONE - CORNER_SAFETY_MARGIN * 2) / 2;
        assert_eq!(fitted_margin(cell, roomy), None);
        // No room at all, or an unbounded channel: no retry.
        assert_eq!(fitted_margin(cell, SimScalar::HALF), None);
        assert_eq!(
            fitted_margin(SquaredWidth::UNBOUNDED, SimScalar::HALF),
            None
        );
    }

    /// A flat 30 × 30 map with the cells of each `(x0, y0, x1, y1)` (inclusive) blocked.
    fn blocked_map(blocks: &[(u32, u32, u32, u32)]) -> std::result::Result<GameMap, String> {
        let mut map = GameMap::new(30, 30, crate::MapCell::default_ground(crate::CliffLevel(1)))
            .map_err(|e| e.to_string())?;
        for &(x0, y0, x1, y1) in blocks {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    map.cell_mut(x, y).map_err(|e| e.to_string())?.flags =
                        crate::CellFlags::empty();
                }
            }
        }
        Ok(map)
    }

    /// The chicane of the validation tests: a one-cell wall up from the bottom edge to `y = 15`
    /// at `x = 10`, and one down from the top edge to `y = 12` at `x = 16`. A route from
    /// `(5, 5)` to `(25, 25)` rounds the first wall's tip `(11, 15)` on its right and the
    /// second's tip `(16, 12)` on its left.
    fn chicane() -> std::result::Result<GameMap, String> {
        blocked_map(&[(10, 0, 10, 14), (16, 12, 16, 29)])
    }

    /// What [`forced_widening`] returns: the route's anchors, the first round's fault (`Ok` when
    /// the widened route validates, else the anchor range it names) and the stage's result.
    type ForcedWidening = (
        Vec<Anchor>,
        std::result::Result<(), (usize, usize)>,
        Option<(Vec<SimVec2>, bool, u32)>,
    );

    /// Runs `D-H8`'s stage on the full-margin route from `start` to `goal` for a disc of
    /// `radius`: the margins `corner_margins` gives under the shipped cap (`r / 2`), then changed
    /// by `force` (given the anchors), as `widen_open_corners` would use them, and returns the
    /// anchors, the first round's fault (`Ok` when the widened route validates) and the stage's
    /// result.
    fn forced_widening(
        map: &GameMap,
        (start, goal, radius): (SimVec2, SimVec2, SimScalar),
        restriction: Option<&LaneRestriction<'_>>,
        force: impl Fn(&[Anchor], &mut [SimScalar]),
    ) -> std::result::Result<ForcedWidening, String> {
        let mesh = NavMesh::build(map).map_err(|e| e.to_string())?;
        let request = PathRequestWithVision {
            start,
            goal,
            radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: None,
            class: crate::TerrainClass::GROUND,
        };
        let access = Access::new(&mesh, map, &request);
        let mut search = MeshSearch::default();
        let (start_triangle, goal_triangle) =
            endpoints(&mesh, &access, &mut search.segment, &request).map_err(|e| e.to_string())?;
        let query = Query {
            mesh: &mesh,
            access: &access,
            start,
            goal,
            goal_triangle,
            radius,
            start_fits: true,
            end_checks: false,
            lane: None,
            legal_only: false,
        };
        let (route, legal, _) = search.two_pass(&query, start_triangle);
        let route = route.ok_or("no channel")?;
        let (route, _, _, pull) = search.retry_chain(&query, start_triangle, route, legal);
        let strategy = pull.ok_or("not a full-margin route")?;
        let rho = radius + CORNER_SAFETY_MARGIN;
        let (s, g) = (
            mesh.triangle_vertices(start_triangle),
            mesh.triangle_vertices(goal_triangle),
        );
        let extra = [s[0], s[1], s[2], g[0], g[1], g[2]];
        let mut widen = std::mem::take(&mut *search.widen);
        pull_free_vertices(
            &mesh,
            (&search.portals, &extra),
            (rho, &access),
            (&mut widen.free, &mut widen.judged),
        );
        // The shipped rule's cap: half the radius (500 permille).
        search.corner_margins(&query, &route.anchors, (rho, radius / 2), &mut widen);
        force(&route.anchors, &mut widen.margins);
        widen.radii.clear();
        widen
            .radii
            .extend(widen.margins.iter().map(|&m| radius + m));
        pull_items(&search.portals, (start, goal), &mut widen.items);
        let fault = search
            .widening_fault(
                &query,
                &route.anchors,
                (strategy, rho, &extra),
                restriction,
                &mut widen,
            )
            .map(|_| ());
        let result = search.widened_route(
            &query,
            &route.anchors,
            (strategy, rho, &extra),
            restriction,
            &mut widen,
        );
        Ok((route.anchors, fault, result))
    }

    /// The chicane's request: a disc of radius 0.375 from `(5, 5)` to `(25, 25)`.
    fn chicane_request() -> (SimVec2, SimVec2, SimScalar) {
        (at(5.0, 5.0), at(25.0, 25.0), SimScalar::from_num(0.375))
    }

    /// The chicane's anchors: the start, the first wall's tip `(10, 15)`, `(11, 15)` on the
    /// right, the second's `(16, 12)`, `(17, 12)` on the left, the goal. Both tips are open
    /// (nothing across within `4r + r`), so `D-H8` widens both runs to `r / 2` and validates.
    #[test]
    fn d_h8_the_chicane_widens_both_tips() -> std::result::Result<(), String> {
        let (anchors, fault, result) =
            forced_widening(&chicane()?, chicane_request(), None, |_, _| {})?;
        let sides: Vec<Option<Side>> = anchors
            .iter()
            .map(|a| match *a {
                Anchor::Vertex(_, side) => Some(side),
                Anchor::Point(_) | Anchor::Pass(..) => None,
            })
            .collect();
        assert_eq!(
            sides,
            [
                None,
                Some(Side::Right),
                Some(Side::Right),
                Some(Side::Left),
                Some(Side::Left),
                None
            ]
        );
        assert_eq!(fault, Ok(()));
        assert_eq!(result.map(|(_, _, open)| open), Some(4));
        Ok(())
    }

    /// §24.9 test 6, V1: with both runs forced to a margin of 2.6 (no rule chooses one; the
    /// check is the subject) the circles of `(11, 15)` and `(16, 12)`, `√34 ≈ 5.83` apart and
    /// rounded on opposite sides, overlap: their tangent does not exist, the first fault names
    /// that pair, and the stage gives both runs back (the pull's own route).
    #[test]
    fn d_h8_v1_a_tangent_that_does_not_exist_gives_its_runs_back() -> std::result::Result<(), String>
    {
        let margin = SimScalar::from_num(2.6);
        let (anchors, fault, result) =
            forced_widening(&chicane()?, chicane_request(), None, |_, margins| {
                margins[1..5].fill(margin);
            })?;
        let radius = chicane_request().2 + margin;
        let radii = [radius; 6];
        let mesh = NavMesh::build(&chicane()?).map_err(|e| e.to_string())?;
        assert!(!tangent_exists(
            &mesh,
            &anchors,
            2,
            Radii::PerAnchor(&radii),
            &[]
        ));
        assert_eq!(fault, Err((2, 3)));
        assert_eq!(result, None);
        Ok(())
    }

    /// §24.9 test 6, V2: with anchor 1 alone forced to a margin of 1.0 (unequal margins inside a
    /// run, which the rule never assigns; the check is the subject) its run partner, anchor 2,
    /// no longer turns with its side: the fault names anchor 2 alone (only V2 names a single
    /// anchor), that run is given back and the second wall's run stays widened.
    #[test]
    fn d_h8_v2_an_anchor_that_stops_turning_gives_its_run_back() -> std::result::Result<(), String>
    {
        let (_, fault, result) =
            forced_widening(&chicane()?, chicane_request(), None, |_, margins| {
                margins[1] = SimScalar::ONE;
            })?;
        assert_eq!(fault, Err((2, 2)));
        assert_eq!(result.map(|(_, _, open)| open), Some(2));
        Ok(())
    }

    /// §24.9 test 6, V5: a lane-restricted route whose widened polyline carries another word
    /// than the lane's is given back whole. The chicane's terrain has no cuts (both walls touch
    /// the border), so its routes carry the empty word, and a lane word of one letter stands for
    /// a widening that changed the word.
    #[test]
    fn d_h8_v5_a_changed_lane_word_gives_every_run_back() -> std::result::Result<(), String> {
        let map = chicane()?;
        let cuts = LaneCuts::build(&map);
        let word = LaneWord::from_letters(&[1]);
        let lane = LaneRestriction {
            cuts: &cuts,
            bound: 0,
            word: &word,
        };
        let (anchors, fault, result) =
            forced_widening(&map, chicane_request(), Some(&lane), |_, _| {})?;
        assert_eq!(fault, Err((0, anchors.len() - 1)));
        assert_eq!(result, None);
        let (_, fault, _) = forced_widening(&map, chicane_request(), None, |_, _| {})?;
        assert_eq!(fault, Ok(()));
        Ok(())
    }
}
