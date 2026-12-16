//! Demyen and Buro's radius funnel over a triangle channel (plan D-6).
//!
//! # Responsibility
//! Turns a channel of portals (mesh edges in travel order) into the shortest route a disc of
//! radius `r` takes through it, as tangents between circles of radius `r + CORNER_SAFETY_MARGIN`
//! centred on the channel vertices it turns around; then replaces each arc by waypoints that keep
//! the route outside its circle.
//!
//! # How it fits
//! `search.rs` calls [`radius_funnel`] on every channel that reaches the goal (TA*'s incumbent)
//! and on the final channel. The waypoints are then checked with the segment predicate.
//!
//! # Invariants
//! - The funnel is the Simple Stupid Funnel (Mononen) with every point replaced by an anchor: the
//!   start, the goal, or a channel vertex with the side on which the route passes it. Directions
//!   from the apex are tangent directions, so the comparisons are those of S11's modified funnel.
//! - All arithmetic is Q32.32 with `SimScalar::sqrt`; no float (charter §3.1).
//! - Each arc becomes waypoints on its circle: its two tangent points and the points of the arc
//!   halved until every chord keeps at least `r + margin - dip` from the vertex it turns around
//!   (plan Amendment 2), where the dip is half the margin ([`ARC_CHORD_DIP`] at the full margin).
//!   The polyline is therefore never longer than the tangent-and-arc route, and every leg keeps
//!   at least `r + margin / 2` from the vertices it rounds.
//! - **A start inside the circle of the first vertex it rounds** (plan
//!   `2026-12-03-movement-work-on-solver` Amendment 3, D-A3) leaves along the tangent of its own
//!   circle about that vertex, not along the radius: straight to the arc's leave point when that
//!   point lies in the band the tangent keeps, else along the tangent to the circle and on round
//!   the arc ([`depart_from_inside`]). The first leg never comes nearer the vertex than the start,
//!   its direction is continuous in the start position, and the route is never longer.
//! - The refinement's candidates are the channel's portal vertices, the start and goal triangles'
//!   vertices, and every obstacle vertex within `r + margin` of the leg under test, found by a
//!   flood around the leg (plan `2026-11-19-funnel-fallbacks` D-3): a structure corner beyond an
//!   edge of the start or goal triangle bounds the route as much as the channel's own vertices.
//! - The margin is [`CORNER_SAFETY_MARGIN`], except in the search's fitted retry (plan
//!   `2026-11-18-contour-footprints` Amendment 1): a channel narrower than the disc plus two
//!   margins is pulled once more with the margin it has room for, `(w_min - 2r) / 2`.
//! - The search's last retry, the zero-room retry (plan `2026-11-19-funnel-fallbacks` D-2), pulls
//!   at `r + ZERO_ROOM_SLACK` and emits each arc circumscribed ([`Emission::ZeroRoom`]): legs
//!   tangent to the circle, corners outside it, and a **gate line** halfway across every pinch
//!   closer than `r + rho`, followed for at least [`gate_run`] on each side of its touch point.
//!   An axis-aligned gate is exact: its waypoints get the gate's coordinate by assignment.
//! - **Free vertices are points** (plan `2026-11-19-partial-knowledge-funnel` D-1, D-4): a portal
//!   or end-triangle vertex at which no edge blocks the request (`NavMesh::vertex_blocks` false,
//!   such as a corner of a structure the request does not know) bounds nothing. It has no circle:
//!   its offset sign is zero, a tangent touches the vertex itself, the shrunk pull does not move a
//!   portal's free end, the emission gives the vertex once with no arc, and the refinement never
//!   inserts it. TA*'s width test already treats such a corner as unbounded (`width_at`).
//! - **Except inside an obstacle's clearance** (D-2, D-3): a free portal end closer than `rho` to
//!   an obstacle vertex is clamped along its portal's line to the nearest point at least `rho`
//!   from every such vertex, an [`Anchor::Pass`], which gives way to the circle it lies on (a
//!   clamped point next to a vertex the route rounds on the same side, and on that vertex's
//!   circle, is implied by that circle and is dropped, Amendment 3); and a free vertex closer than
//!   `rho` to an
//!   obstacle vertex of the channel that is not its partner across a portal, and that lies under
//!   that obstacle vertex's arc (Amendment 2: strictly obtuse to every blocking edge there), keeps
//!   its circle, as a corner of that obstacle's clearance.
//! - **Per-anchor radii** (rule `D-H8`, plan `2026-11-28-unified-crowd-horizon` §24.5): the pull
//!   always uses one radius; only the search's re-emission of a finished pull gives each anchor
//!   its own circle ([`Radii::PerAnchor`]). Tangents between circles of different radii are the
//!   same closed form with signed radii (`k = σ_b ρ_b − σ_a ρ_a`, [`tangent_between`]), and equal
//!   radii reproduce the uniform tangent bit for bit, so a re-emission with every radius at
//!   `r + CORNER_SAFETY_MARGIN` is the pull's own emission. Each arc then keeps its own floor
//!   `ρ_j − dip`.
//! - **The refinement closes its cycles** (plan `2026-12-16-refine-cycle-closure` D-1, D-2;
//!   B-289). One round of [`refine`] is a pure function of the anchor list, so every trajectory is
//!   eventually periodic, and a channel with no taut string over its candidate discs (an end
//!   inside a candidate's circle, or two candidates on opposite sides closer than `2ρ`) has no
//!   reachable fixed point: its trajectory cycles. A cycle is closed at its first repeated
//!   well-turned list. The cycle's well-turned list with the shortest route under the pull's own
//!   emission is kept, the insertion that list made is barred at that exact list, and the
//!   refinement goes on in a new epoch. A pull that never repeats a list is refined exactly as
//!   before closure existed. The round bound applies per epoch and only caps cost: closures add
//!   distinct bars from a finite set, so the refinement ends without it (Theorem T). Bound hits,
//!   closures and the longest epoch are counted in [`FunnelScratch`], diagnostics no route reads.

use sim_types::{SimScalar, SimVec2};

use super::predicates::{point_segment_distance_sq, QPoint, Q_BITS};
use super::segment::{
    blocking_features_near, obstacle_vertices_near, radius_q, segment_clear, NearFeature,
    SegmentScratch,
};
use super::{Access, NavMesh};
use crate::pathfinding::CORNER_SAFETY_MARGIN;

/// The side of the route on which a channel vertex lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// The vertex is on the walker's left: the route rounds it counter-clockwise.
    Left,
    /// The vertex is on the walker's right: the route rounds it clockwise.
    Right,
}

/// A point the funnel route passes: an endpoint, a channel vertex rounded on one side, or the
/// point a free portal end was clamped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// The start or the goal, in world units.
    Point(SimVec2),
    /// Mesh vertex index and the side on which the route passes it.
    Vertex(u32, Side),
    /// A point the route passes that is not an endpoint, in world units, and the side of the
    /// portal end it replaced (`Left` for a portal's left end): a free portal end clamped out of
    /// an obstacle's clearance (plan `2026-11-19-partial-knowledge-funnel` D-2). It has no circle.
    /// It counts as an end only for the refinement's exemption of a vertex approached at a leg's
    /// end (Amendment 1), never for the emission or the route's turns. It gives way to the circle
    /// it lies on (Amendment 3): next to a non-free vertex the route rounds on the same side, and
    /// within `rho + 2 CLAMP_PAD` of it, the refinement drops it, as that circle implies it.
    Pass(SimVec2, Side),
}

/// A route through a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunnelRoute {
    /// Start, then the vertices the route turns around, then the goal.
    pub anchors: Vec<Anchor>,
    /// Polyline waypoints in world units, start first and goal last.
    pub waypoints: Vec<SimVec2>,
    /// Sum of the polyline's leg lengths, in world units.
    pub length: SimScalar,
    /// Whether the route's first leg is a D-A3 departure ([`depart_from_inside`]): the start
    /// lies inside the rounding circle of the first vertex the route rounds. A diagnostic, read
    /// by callers that report it; it never changes the waypoints.
    pub departed: bool,
}

/// One tangent between two anchors.
#[derive(Debug, Clone, Copy)]
struct Tangent {
    /// Unit direction of travel.
    direction: SimVec2,
    /// Where the tangent leaves the first anchor's circle.
    from: SimVec2,
    /// Where it touches the second anchor's circle.
    to: SimVec2,
}

fn perp(v: SimVec2) -> SimVec2 {
    SimVec2::new(-v.y, v.x)
}

fn centre(mesh: &NavMesh, anchor: Anchor) -> SimVec2 {
    match anchor {
        Anchor::Point(p) | Anchor::Pass(p, _) => p,
        Anchor::Vertex(v, _) => mesh.vertex(v).to_sim(),
    }
}

/// Whether `anchor` is a free vertex of the pull: one in `free`, the pull's sorted list of the
/// channel vertices that block nothing for the request (D-1).
pub(crate) fn is_free(anchor: Anchor, free: &[u32]) -> bool {
    matches!(anchor, Anchor::Vertex(v, _) if free.binary_search(&v).is_ok())
}

/// Offset sign of the route from an anchor's centre, along the left normal of travel: zero for
/// a point, a clamped point and a free vertex (`free`, D-1), which the route passes as points.
fn sigma(anchor: Anchor, free: &[u32]) -> i32 {
    match anchor {
        Anchor::Point(_) | Anchor::Pass(..) => 0,
        Anchor::Vertex(..) if is_free(anchor, free) => 0,
        Anchor::Vertex(_, Side::Left) => -1,
        Anchor::Vertex(_, Side::Right) => 1,
    }
}

/// The tangent from `from`'s circle to `to`'s circle, both of radius `rho` (points and the free
/// vertices in `free` have none).
///
/// With `d` the centre difference and `k = (sigma_to - sigma_from) rho`, the unit direction is
/// `(L d + k perp(d)) / |d|^2` with `L = sqrt(|d|^2 - k^2)`; a degenerate pair (one circle within
/// reach of the other) gets `L = 0`, the direction perpendicular to `d`.
fn tangent(mesh: &NavMesh, (from, to): (Anchor, Anchor), rho: SimScalar, free: &[u32]) -> Tangent {
    tangent_radii(mesh, (from, rho), (to, rho), free)
}

/// [`tangent`] from `from`'s circle of radius `rho_from` to `to`'s circle of radius `rho_to`
/// (rule `D-H8`'s per-anchor radii, plan `2026-11-28-unified-crowd-horizon` §24.5 W4).
fn tangent_radii(
    mesh: &NavMesh,
    (from, rho_from): (Anchor, SimScalar),
    (to, rho_to): (Anchor, SimScalar),
    free: &[u32],
) -> Tangent {
    tangent_between(
        (centre(mesh, from), sigma(from, free), rho_from),
        (centre(mesh, to), sigma(to, free), rho_to),
    )
}

/// The tangent between the circle of radius `ra` about `a` and that of radius `rb` about `b`,
/// with offset signs `sa` and `sb` (see [`sigma`]); world units.
///
/// The signed radii make it one closed form for every side combination: with `d = b − a` and
/// `k = sb·rb − sa·ra`, the unit direction is `(L d + k perp(d)) / |d|²` with
/// `L = sqrt(|d|² − k²)`, and the tangent points are `a + n·sa·ra` and `b + n·sb·rb` for the
/// left normal `n` of the direction. A degenerate pair (`|d|² ≤ k²`, one circle within reach of
/// the other) gets `L = 0`, the direction perpendicular to `d`. Equal radii `ρ` give
/// `k = ρ (sb − sa)` exactly, the uniform funnel's tangent bit for bit.
fn tangent_between(
    (a, sa, ra): (SimVec2, i32, SimScalar),
    (b, sb, rb): (SimVec2, i32, SimScalar),
) -> Tangent {
    let d = b - a;
    let k = rb * sb - ra * sa;
    let length_sq = d.length_sq();
    let l = (length_sq - k * k)
        .max(SimScalar::ZERO)
        .sqrt()
        .unwrap_or(SimScalar::ZERO);
    let direction = (d * l + perp(d) * k).normalize_or_zero();
    let normal = perp(direction);
    Tangent {
        direction,
        from: a + normal * (ra * sa),
        to: b + normal * (rb * sb),
    }
}

/// The rounding radii of an emission, in world units: one radius for every anchor (every pull),
/// or one per anchor (rule `D-H8`'s re-emission, plan `2026-11-28-unified-crowd-horizon` §24.5).
/// A point, a clamped point and a free vertex have no circle, so their entry is never read as a
/// radius (their offset sign is zero).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Radii<'a> {
    /// Every anchor's circle has this radius.
    Uniform(SimScalar),
    /// Anchor `j`'s circle has radius `radii[j]`; the slice is as long as the anchors.
    PerAnchor(&'a [SimScalar]),
}

impl Radii<'_> {
    /// The radius of anchor `j`'s circle.
    fn at(self, j: usize) -> SimScalar {
        match self {
            Self::Uniform(rho) => rho,
            Self::PerAnchor(radii) => radii[j],
        }
    }
}

/// The tangent leg from `anchors[j]` to `anchors[j + 1]` under `radii`.
fn leg(mesh: &NavMesh, anchors: &[Anchor], j: usize, radii: Radii<'_>, free: &[u32]) -> Tangent {
    tangent_radii(
        mesh,
        (anchors[j], radii.at(j)),
        (anchors[j + 1], radii.at(j + 1)),
        free,
    )
}

/// Reusable buffers of the funnel's refinement (plan `2026-11-19-funnel-fallbacks` D-3) and of
/// the zero-room emission (D-2).
#[derive(Debug, Default)]
pub struct FunnelScratch {
    /// The obstacle vertices near the leg under test.
    near: Vec<u32>,
    /// The distinct vertices outside the channel and its end triangles that the refinement has
    /// inserted, in index order; each widens its round bound.
    outside: Vec<u32>,
    /// Whether every candidate, not only an outside one, is skipped when it comes nearest a leg
    /// at the start or the goal (D-2.2: set for the zero-room pulls).
    exempt_all: bool,
    /// The features near the vertex whose arc is being emitted (D-2.3).
    features: Vec<NearFeature>,
    /// The lines of the arc being emitted (D-2.4).
    lines: Vec<ArcLine>,
    /// Indices, in the route's waypoints, of the gate runs' ends (Amendment 1).
    run_ends: Vec<usize>,
    /// Which waypoints the zero-room route keeps after its unneeded run ends are dropped.
    keep: Vec<bool>,
    /// The free vertices of the current pull (plan `2026-11-19-partial-knowledge-funnel` D-1):
    /// the portal and end-triangle vertices at which no edge blocks the request, sorted by index.
    free: Vec<u32>,
    /// The free list before D-3 took the clearance corners out of it, against which each free
    /// vertex is judged.
    judged: Vec<u32>,
    /// The obstacle points closer than `rho` to the free portal end being clamped (D-2).
    discs: Vec<SimVec2>,
    /// The clamp's candidate offsets along the portal's line (D-2).
    exits: Vec<SimScalar>,
    /// Pulls whose refinement stopped at its round bound rather than on a converged list, since
    /// the scratch was built (plan `2026-12-16-refine-cycle-closure` D-3): a diagnostic that no
    /// route reads, never hashed.
    pub(crate) bound_hits: u64,
    /// Cycles the refinement closed since the scratch was built (D-3): a diagnostic that no
    /// route reads, never hashed.
    pub(crate) closures: u64,
    /// The most rounds of any one epoch of any pull since the scratch was built (D-3): the
    /// rounds from a pull's start, or from its last closure, to its end or its next closure. A
    /// diagnostic that no route reads, never hashed.
    pub(crate) longest_epoch: u64,
    /// The refinement's epoch history and bars (D-1, D-4), cleared per pull and reused.
    cycles: Cycles,
    /// The vertices barred at the refinement's current list, cleared per round and reused.
    barred: Vec<u32>,
    /// The waypoints of a list the cycle selection measures (D-4), reused.
    measured: Vec<SimVec2>,
    /// The tangent legs of the list being emitted, reused by every emission of a pull.
    tangents: Vec<Tangent>,
    /// Every cycle closed since the scratch was built, for the unit tests of cycle closure only.
    #[cfg(test)]
    closed: Vec<ClosedCycle>,
}

/// A cycle the refinement closed (D-1), as the unit tests read it.
#[cfg(test)]
#[derive(Debug, Clone)]
struct ClosedCycle {
    /// The cycle's well-turned lists, in the order the history met them.
    lists: Vec<Vec<Anchor>>,
    /// The list kept, `A*`.
    kept: Vec<Anchor>,
    /// The vertex barred at `A*`, `v*`.
    barred: u32,
}

/// A list stored in an arena of [`Cycles`]: the anchors at `[at, at + len)` and the vertex
/// inserted on that list (a history entry) or barred at it (a bar).
#[derive(Debug, Clone, Copy)]
struct StoredList {
    /// Where the list starts in its arena.
    at: usize,
    /// The list's anchor count.
    len: usize,
    /// The mesh vertex inserted on the list, or barred at it.
    vertex: u32,
}

/// The state of cycle closure for one pull (plan `2026-12-16-refine-cycle-closure` D-1, D-4): the
/// epoch's history `H` of well-turned lists with the vertex each inserted, and the pull's bars,
/// each list stored in a flat arena so the buffers are reused from pull to pull.
// PERFORMANCE RATIONALE:
// Why: Every well-turned round of every pull asks whether its list was met before in the epoch,
// and which vertices are barred at it.
// What: Lists live back to back in two flat arenas with a (start, length, vertex) entry each, and
// a lookup compares the length first and the anchors only on equal lengths, with no hash.
// Trade-off: A linear scan of the epoch's entries (at most the per-epoch bound, a handful on a
// converging pull) and of the pull's bars, instead of a hash index whose upkeep would cost more
// than the scans it saves on lists this short.
#[derive(Debug, Default)]
struct Cycles {
    /// The anchors of every history entry, back to back.
    history: Vec<Anchor>,
    /// The epoch's history `H`, in round order.
    entries: Vec<StoredList>,
    /// The anchors of every barred list, back to back.
    barred: Vec<Anchor>,
    /// The pull's bars.
    bars: Vec<StoredList>,
}

impl Cycles {
    /// Forgets the history and the bars: a new pull begins.
    fn clear(&mut self) {
        self.history.clear();
        self.entries.clear();
        self.barred.clear();
        self.bars.clear();
    }

    /// The list of history entry `k`.
    fn list(&self, k: usize) -> &[Anchor] {
        let StoredList { at, len, .. } = self.entries[k];
        &self.history[at..at + len]
    }

    /// The index of the history entry whose list equals `anchors`, anchor for anchor, if any.
    fn entry_of(&self, anchors: &[Anchor]) -> Option<usize> {
        (0..self.entries.len())
            .find(|&k| self.entries[k].len == anchors.len() && self.list(k) == anchors)
    }

    /// Appends `anchors` to the history, with the vertex `vertex` inserted on it.
    fn record(&mut self, anchors: &[Anchor], vertex: u32) {
        let at = self.history.len();
        self.history.extend_from_slice(anchors);
        self.entries.push(StoredList {
            at,
            len: anchors.len(),
            vertex,
        });
    }

    /// Fills `out` (cleared first) with the vertices barred at exactly the list `anchors`.
    fn barred_at(&self, anchors: &[Anchor], out: &mut Vec<u32>) {
        out.clear();
        out.extend(
            self.bars
                .iter()
                .filter(|bar| {
                    bar.len == anchors.len() && &self.barred[bar.at..bar.at + bar.len] == anchors
                })
                .map(|bar| bar.vertex),
        );
    }

    /// Bars the vertex history entry `k` inserted at that entry's list, and empties the
    /// history: a new epoch begins.
    fn bar_and_restart(&mut self, k: usize) {
        let StoredList { at, len, vertex } = self.entries[k];
        let barred_at = self.barred.len();
        self.barred.extend_from_slice(&self.history[at..at + len]);
        self.bars.push(StoredList {
            at: barred_at,
            len,
            vertex,
        });
        self.history.clear();
        self.entries.clear();
    }
}

/// How the funnel turns each rounded vertex's arc into waypoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Emission {
    /// Waypoints on the circle of `rho`, its chords dipping at most `dip` inside it (D-6,
    /// Amendment 2 of the pathfinding plan): every pull but the zero-room retry.
    Inscribed {
        /// How far a chord may dip inside the circle, in world units.
        dip: SimScalar,
    },
    /// The zero-room retry's circumscribed arcs with gate lines (plan
    /// `2026-11-19-funnel-fallbacks` D-2), for a disc of `radius` world units.
    ZeroRoom {
        /// The disc's radius, in world units: pinches are measured against `radius + rho`.
        radius: SimScalar,
    },
}

/// The zero-room retry's rounding slack `ε`, in world units: the retry pulls at `r + ε`
/// (plan `2026-11-19-funnel-fallbacks` D-2.1).
///
/// Derived, not tuned: 16 steps of the segment predicate's Q16 grid, `2⁻¹²`. A leg tangent to
/// the circle of `r + ε` loses at most two grid steps to the predicate (its ends floored to the
/// grid, the radius rounded up) and a few raw units to `SimScalar::sqrt`, so it still keeps `r`
/// from the vertex; `zero_room_legs_keep_the_disc_radius` checks this for every shipped radius.
pub const ZERO_ROOM_SLACK: SimScalar = SimScalar::from_raw(16 << (32 - Q_BITS));

/// A request's obstacles, from which the refinement draws the obstacle vertices near a leg
/// (plan `2026-11-19-funnel-fallbacks` D-3).
pub(crate) struct Obstacles<'a, 'b> {
    /// The triangles the request may enter.
    pub access: &'a Access<'b>,
    /// The flood state of the segment predicate, reused.
    pub segment: &'a mut SegmentScratch,
    /// The refinement's own buffers.
    pub scratch: &'a mut FunnelScratch,
}

/// How the funnel orders the turns before making them exact for circles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullStrategy {
    /// Pull a point through the portals shrunk by `rho` at both ends: robust where circles
    /// overlap the apex. The search uses it for every channel.
    Shrunk,
    /// Pull a point through the portals' own vertices, and keep a turn of more than a half turn
    /// that the vertices bend with the side (a route wrapping the end of a thin wall). Used only
    /// when the shrunk route fails the segment predicate (plan Amendment 2): shrinking a fan's
    /// shared vertex towards each portal's other end makes it orbit its circle, and an apex
    /// beside that circle then sees the funnel's side sweep past it.
    Pinned,
}

/// Runs the radius funnel through `portals` (`(left, right)` vertex indices in travel order).
///
/// `rho` is the unit's radius plus its corner margin ([`crate::CORNER_SAFETY_MARGIN`], the
/// fitted margin of the fitted retry, or [`ZERO_ROOM_SLACK`] in the zero-room retry), and
/// `emission` how arcs become waypoints: inscribed with half the margin as their chords' dip, or
/// circumscribed with gates. `extra` lists the vertices of the start and goal triangles, which
/// bound the route but belong to no portal; `obstacles` gives the refinement every other obstacle
/// vertex near a leg (D-3). The free vertices among the portal and end-triangle vertices are
/// found once per call and pulled as points (plan `2026-11-19-partial-knowledge-funnel` D-1).
#[must_use]
pub(crate) fn radius_funnel(
    mesh: &NavMesh,
    (start, goal): (SimVec2, SimVec2),
    portals: &[(u32, u32)],
    extra: &[u32],
    (rho, emission, strategy): (SimScalar, Emission, PullStrategy),
    obstacles: &mut Obstacles<'_, '_>,
) -> FunnelRoute {
    let mut items: Vec<(Anchor, Anchor)> = Vec::with_capacity(portals.len() + 2);
    pull_items(portals, (start, goal), &mut items);
    obstacles.scratch.exempt_all = matches!(emission, Emission::ZeroRoom { .. });
    // The list is moved out of the scratch for the pull, so the helpers can read it while the
    // refinement borrows the rest of the scratch, and moved back with its capacity.
    let mut free = std::mem::take(&mut obstacles.scratch.free);
    free_vertices(mesh, (portals, extra), obstacles.access, &mut free);
    keep_clearance_corners(
        mesh,
        (portals, extra),
        (rho, obstacles.access),
        (&mut free, &mut obstacles.scratch.judged),
    );
    let anchors = string_pull(
        mesh,
        (&items, extra),
        (rho, strategy, emission),
        &free,
        obstacles,
    );
    let mut waypoints = Vec::new();
    let mut tangents = std::mem::take(&mut obstacles.scratch.tangents);
    let departed = emit(
        mesh,
        &anchors,
        (rho, emission),
        &free,
        obstacles,
        (&mut waypoints, &mut tangents),
    );
    obstacles.scratch.tangents = tangents;
    obstacles.scratch.free = free;
    let length = polyline_length(&waypoints);
    FunnelRoute {
        anchors,
        waypoints,
        length,
        departed,
    }
}

/// The pull's emission of `anchors` at the padded radius `rho` (plan
/// `2026-12-16-refine-cycle-closure` D-1): the waypoints, written into `points` (cleared first),
/// and whether the first leg is a D-A3 departure. `tangents` is a reused buffer. Both
/// [`radius_funnel`] and the refinement's cycle selection emit through it, so the length the
/// selection compares is exactly the length of the route the pull returns on that list.
fn emit(
    mesh: &NavMesh,
    anchors: &[Anchor],
    (rho, emission): (SimScalar, Emission),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
    (points, tangents): (&mut Vec<SimVec2>, &mut Vec<Tangent>),
) -> bool {
    match emission {
        Emission::Inscribed { dip } => emit_waypoints_into(
            mesh,
            anchors,
            (Radii::Uniform(rho), dip),
            free,
            None,
            (points, tangents),
        ),
        Emission::ZeroRoom { radius } => {
            emit_zero_room(
                mesh,
                anchors,
                (rho, radius),
                free,
                obstacles,
                (points, tangents),
            );
            false
        }
    }
}

/// The sum of the leg lengths of the polyline `points`, in world units, summed in order (the
/// length [`FunnelRoute::length`] reports).
fn polyline_length(points: &[SimVec2]) -> SimScalar {
    let mut length = SimScalar::ZERO;
    for pair in points.windows(2) {
        length += pair[0].distance(pair[1]);
    }
    length
}

/// Fills `items` (cleared first) with the pull's items: the start, each portal as its left and
/// right ends (`(left, right)` vertex indices in travel order), and the goal.
pub(crate) fn pull_items(
    portals: &[(u32, u32)],
    (start, goal): (SimVec2, SimVec2),
    items: &mut Vec<(Anchor, Anchor)>,
) {
    items.clear();
    items.push((Anchor::Point(start), Anchor::Point(start)));
    items.extend(portals.iter().map(|&(l, r)| {
        (
            Anchor::Vertex(l, Side::Left),
            Anchor::Vertex(r, Side::Right),
        )
    }));
    items.push((Anchor::Point(goal), Anchor::Point(goal)));
}

/// The free vertices of a pull of `portals` with end-triangle vertices `extra` at `rho` (D-1,
/// D-3), into `free`, sorted, exactly as [`radius_funnel`] computes them: [`free_vertices`], then
/// [`keep_clearance_corners`] (`judged` is its buffer).
pub(crate) fn pull_free_vertices(
    mesh: &NavMesh,
    (portals, extra): (&[(u32, u32)], &[u32]),
    (rho, access): (SimScalar, &Access<'_>),
    (free, judged): (&mut Vec<u32>, &mut Vec<u32>),
) {
    free_vertices(mesh, (portals, extra), access, free);
    keep_clearance_corners(mesh, (portals, extra), (rho, access), (free, judged));
}

/// Fills `free` with the free vertices among the `portals`' ends and the end-triangle vertices
/// `extra` (D-1): those at which no edge blocks the request, sorted by index and distinct.
// PERFORMANCE RATIONALE:
// Why: Every pull asks, for each of its anchors and candidates, whether that vertex is free, and
// the answer is a fan walk round the vertex (`NavMesh::vertex_blocks`).
// What: The distinct channel vertices are walked once per pull into a sorted list that the
// helpers search by bisection, instead of a flag per mesh vertex or a walk per question.
// Trade-off: A lookup costs a binary search over a few dozen entries instead of an index, for no
// mesh-sized array to clear on every pull.
fn free_vertices(
    mesh: &NavMesh,
    (portals, extra): (&[(u32, u32)], &[u32]),
    access: &Access<'_>,
    free: &mut Vec<u32>,
) {
    free.clear();
    free.extend(
        portals
            .iter()
            .flat_map(|&(l, r)| [l, r])
            .chain(extra.iter().copied()),
    );
    free.sort_unstable();
    free.dedup();
    let open = |t: u32| access.open(t);
    free.retain(|&v| !mesh.vertex_blocks(v, open));
}

/// Takes out of `free` every free vertex `v` closer than `rho` to an obstacle vertex `O` of the
/// channel (a portal or end-triangle vertex not in `free`) that is not its partner across a
/// portal and under whose arc `v` lies (plan `2026-11-19-partial-knowledge-funnel` D-3 as amended
/// by Amendment 2, [`NavMesh::arc_covers`]: `v - O` strictly obtuse to every edge at `O` that
/// blocks the request, under `access`). Such a vertex is a corner of that obstacle's clearance,
/// where the route must turn round `O`'s arc, and keeps its circle as on an all-known channel. A
/// free vertex beside a blocking edge at `O` stays a point: the clearance there is the edge's
/// straight offset line, which the refinement and the clamp already respect, and a circle would be
/// a wall the map does not have (B-255). A free vertex whose partner across some portal is an
/// obstacle vertex at most `rho` away stays free, and that portal end is clamped (D-2). Distances
/// are compared exactly, on squares. Every free vertex is judged against the list as it was
/// (`judged`), so the rule does not cascade.
// PERFORMANCE RATIONALE:
// Why: The rule asks, for each free vertex, about every obstacle vertex of the channel, and the
// arc test is a fan walk round the obstacle vertex.
// What: A scan of the channel's portals and end-triangle vertices per free vertex, with no
// spatial index and no list of obstacle vertices (they are the channel vertices not in `judged`);
// the fan walk runs only for an obstacle vertex already within `rho`, with no cache, as a pull
// asks it a few times at most.
// Trade-off: Quadratic in the channel's length (a few dozen portals) on pulls whose channel has a
// free vertex; an all-known channel has none and returns at once.
fn keep_clearance_corners(
    mesh: &NavMesh,
    (portals, extra): (&[(u32, u32)], &[u32]),
    (rho, access): (SimScalar, &Access<'_>),
    (free, judged): (&mut Vec<u32>, &mut Vec<u32>),
) {
    if free.is_empty() {
        return;
    }
    judged.clear();
    judged.extend_from_slice(free);
    let rho_sq = rho * rho;
    let open = |t: u32| access.open(t);
    let distance_sq = |a: u32, b: u32| mesh.vertex(a).to_sim().distance_sq(mesh.vertex(b).to_sim());
    let obstacle = |o: u32| judged.binary_search(&o).is_err();
    free.retain(|&v| {
        let partner_near = portals.iter().any(|&(l, r)| {
            let partner = if l == v {
                r
            } else if r == v {
                l
            } else {
                return false;
            };
            obstacle(partner) && distance_sq(partner, v) <= rho_sq
        });
        partner_near
            || !portals
                .iter()
                .flat_map(|&(l, r)| [l, r])
                .chain(extra.iter().copied())
                .any(|o| {
                    obstacle(o)
                        && distance_sq(o, v) < rho_sq
                        && mesh.arc_covers(o, mesh.vertex(v), open)
                })
    });
}

/// How far, in world units, the clamp (D-2) moves a free portal end beyond the exact edge of an
/// obstacle's clearance disc: one raw unit of `2⁻²⁴`.
///
/// Derived, not tuned: the exit offset `t₀ ± √(rho² − d²)` and the point `F + t u` are computed
/// in Q32.32 with a rounded unit direction `u`, which together lose at most a few dozen raw units
/// of `2⁻³²` for offsets of a few world units. `2⁻²⁴` is 256 raw units, so the point clears every
/// disc after rounding; `the_clamp_clears_every_disc` checks this for every shipped radius.
pub const CLAMP_PAD: SimScalar = SimScalar::from_raw(1 << 8);

/// The point a free portal end `f` is clamped to (D-2): on the line through `f` along the unit
/// direction `u`, at the candidate offset `t` of least `|t|` such that the point is at least
/// `rho` from every point of `discs`. `None` when no candidate clears them, or when `discs` is
/// empty.
///
/// The candidates are the two exits of each disc, `t₀ ± (√(rho² − d²) + CLAMP_PAD)` with `t₀` the
/// offset of the disc's centre along the line and `d` its distance from the line. Zero is no
/// candidate: every disc holds `f`, its centre being closer than `rho`. Of candidates with equal
/// `|t|`, the earlier disc in `discs` comes first (the caller lists them by vertex index), and of
/// one disc's two exits the positive one (beyond `f`, away from the portal's other end): a stable
/// sort of the exits in that order. Distances are compared exactly, on squares.
fn clamp(
    f: SimVec2,
    u: SimVec2,
    rho: SimScalar,
    (discs, exits): (&[SimVec2], &mut Vec<SimScalar>),
) -> Option<SimVec2> {
    let rho_sq = rho * rho;
    exits.clear();
    for &q in discs {
        let t0 = (q - f).dot(u);
        let foot = f + u * t0;
        let half = (rho_sq - foot.distance_sq(q))
            .max(SimScalar::ZERO)
            .sqrt()
            .unwrap_or(SimScalar::ZERO)
            + CLAMP_PAD;
        exits.push(t0 + half);
        exits.push(t0 - half);
    }
    exits.sort_by_key(|&t| t.abs());
    exits
        .iter()
        .map(|&t| f + u * t)
        .find(|&p| discs.iter().all(|&q| q.distance_sq(p) >= rho_sq))
}

/// The point the free end `f` of a portal whose other end is `other` is clamped to (D-2): `None`
/// when no obstacle vertex lies closer than `rho` to `f`, else [`clamp`] along the portal's line,
/// away from `other`, against those obstacle vertices (the segment predicate's flood round the
/// point `f`, `obstacle_vertices_near`).
fn clamp_free_end(
    mesh: &NavMesh,
    (f, other): (SimVec2, SimVec2),
    rho: SimScalar,
    obstacles: &mut Obstacles<'_, '_>,
) -> Option<SimVec2> {
    let scratch = &mut *obstacles.scratch;
    obstacle_vertices_near(
        mesh,
        obstacles.access,
        obstacles.segment,
        (f, f),
        rho,
        &mut scratch.near,
    );
    let rho_sq = rho * rho;
    scratch.discs.clear();
    scratch.discs.extend(
        scratch
            .near
            .iter()
            .map(|&v| mesh.vertex(v).to_sim())
            .filter(|q| q.distance_sq(f) < rho_sq),
    );
    let u = (f - other).normalize_or_zero();
    if scratch.discs.is_empty() || u == SimVec2::ZERO {
        return None;
    }
    clamp(f, u, rho, (&scratch.discs, &mut scratch.exits))
}

/// Moves the obstacle ends of a portal inwards by `rho` (`rounded`: whether each end is rounded
/// by a circle; a free end, D-1, imposes nothing).
///
/// Two rounded ends move inwards by `rho` each, and a portal no longer than `2 rho` shrinks to
/// its midpoint. With one rounded end, the point `rho` from it along the portal replaces it, and
/// replaces the free end too when the portal is no longer than `rho`: the disc cannot pass
/// between the two. With none, the portal is unchanged.
fn shrink(a: SimVec2, b: SimVec2, rho: SimScalar, rounded: (bool, bool)) -> (SimVec2, SimVec2) {
    let d = b - a;
    let length = d.length();
    match rounded {
        (true, true) => {
            if length <= rho * 2 {
                let mid = (a + b) / 2;
                return (mid, mid);
            }
            let step = d * (rho / length);
            (a + step, b - step)
        }
        (false, false) => (a, b),
        _ if length == SimScalar::ZERO => (a, b),
        (true, false) => {
            let p = a + d * (rho / length);
            (p, if length <= rho { p } else { b })
        }
        (false, true) => {
            let p = b - d * (rho / length);
            (if length <= rho { p } else { a }, p)
        }
    }
}

fn triarea2(a: SimVec2, b: SimVec2, c: SimVec2) -> SimScalar {
    (b - a).cross_2d(c - a)
}

/// The route's turning anchors through the channel `items` (start and goal included).
///
/// Step 1 pulls a point through the portals shrunk by `rho` (Mononen's Simple Stupid Funnel),
/// which orders the turns robustly even where circles overlap the apex. A free portal end inside
/// an obstacle's clearance is first clamped out of it (D-2), in both strategies, and becomes an
/// [`Anchor::Pass`]. Step 2 makes the turns exact for circles: a turn that bends against its side
/// is dropped, and a candidate vertex closer than `rho` to a tangent leg is inserted, until
/// neither happens, closing every cycle it enters ([`refine`]); `emission` is the pull's, by which
/// a cycle's lists are measured.
fn string_pull(
    mesh: &NavMesh,
    (items, extra): (&[(Anchor, Anchor)], &[u32]),
    (rho, strategy, emission): (SimScalar, PullStrategy, Emission),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
) -> Vec<Anchor> {
    let mut points: Vec<(SimVec2, SimVec2)> = items
        .iter()
        .map(|&(l, r)| match (l, strategy) {
            (Anchor::Point(p), _) => (p, p),
            (_, PullStrategy::Shrunk) => shrink(
                centre(mesh, l),
                centre(mesh, r),
                rho,
                (!is_free(l, free), !is_free(r, free)),
            ),
            (_, PullStrategy::Pinned) => (centre(mesh, l), centre(mesh, r)),
        })
        .collect();
    // The items as pulled: borrowed unless a free end is clamped.
    let mut pulled = std::borrow::Cow::Borrowed(items);
    for k in 1..items.len().saturating_sub(1) {
        let (l, r) = items[k];
        for (left_end, me, other) in [(true, l, r), (false, r, l)] {
            if !is_free(me, free) {
                continue;
            }
            let ends = (centre(mesh, me), centre(mesh, other));
            let Some(p) = clamp_free_end(mesh, ends, rho, obstacles) else {
                continue;
            };
            let item = &mut pulled.to_mut()[k];
            if left_end {
                points[k].0 = p;
                item.0 = Anchor::Pass(p, Side::Left);
            } else {
                points[k].1 = p;
                item.1 = Anchor::Pass(p, Side::Right);
            }
        }
    }
    let items: &[(Anchor, Anchor)] = &pulled;
    let mut path = vec![items[0].0];
    let (mut apex, mut left, mut right) = (points[0].0, points[0].0, points[0].1);
    let (mut left_i, mut right_i) = (0, 0);
    let mut i = 1;
    let mut guard = 0usize;
    let limit = 4 * items.len() * items.len() + 16;
    while i < items.len() && guard < limit {
        guard += 1;
        let (pl, pr) = points[i];
        if triarea2(apex, right, pr) >= SimScalar::ZERO {
            if apex == right || triarea2(apex, left, pr) < SimScalar::ZERO {
                right = pr;
                right_i = i;
            } else {
                apex = left;
                path.push(items[left_i].0);
                (right, right_i) = (apex, left_i);
                i = left_i + 1;
                continue;
            }
        }
        if triarea2(apex, left, pl) <= SimScalar::ZERO {
            if apex == left || triarea2(apex, right, pl) > SimScalar::ZERO {
                left = pl;
                left_i = i;
            } else {
                apex = right;
                path.push(items[right_i].1);
                (left, left_i) = (apex, right_i);
                i = right_i + 1;
                continue;
            }
        }
        i += 1;
    }
    path.push(items[items.len() - 1].0);
    path.dedup();
    refine(
        mesh,
        (items, extra),
        path,
        (rho, strategy, emission),
        free,
        obstacles,
    )
}

/// Whether `turn` (a cross product of travel directions) bends in the sense `side` requires.
fn bends_with(side: Side, turn: SimScalar) -> bool {
    match side {
        Side::Left => turn >= SimScalar::ZERO,
        Side::Right => turn <= SimScalar::ZERO,
    }
}

/// Whether the route turns at anchor `j` in the sense its side requires.
///
/// A route that wraps the end of a thin wall turns there by more than a half turn, and the
/// cross product of its tangent directions then has the other sign. Under
/// [`PullStrategy::Pinned`] such a turn is kept when it reverses the direction of travel and
/// still bends with the side when the anchors are taken as points (Mononen's test). The tangents
/// are taken between the circles of `radii` (one radius in every pull; per anchor in `D-H8`'s
/// validation V2).
pub(crate) fn turns_with_side(
    mesh: &NavMesh,
    anchors: &[Anchor],
    j: usize,
    (radii, strategy): (Radii<'_>, PullStrategy),
    free: &[u32],
) -> bool {
    let Anchor::Vertex(_, side) = anchors[j] else {
        return true;
    };
    let incoming = leg(mesh, anchors, j - 1, radii, free).direction;
    let outgoing = leg(mesh, anchors, j, radii, free).direction;
    if bends_with(side, incoming.cross_2d(outgoing)) {
        return true;
    }
    if strategy == PullStrategy::Shrunk {
        return false;
    }
    let (a, c, b) = (
        centre(mesh, anchors[j - 1]),
        centre(mesh, anchors[j]),
        centre(mesh, anchors[j + 1]),
    );
    incoming.dot(outgoing) < SimScalar::ZERO && bends_with(side, (c - a).cross_2d(b - c))
}

/// Distance from `p` to the segment `[a, b]`.
fn distance_to_segment(p: SimVec2, a: SimVec2, b: SimVec2) -> SimScalar {
    let d = b - a;
    let length_sq = d.length_sq();
    if length_sq == SimScalar::ZERO {
        return p.distance(a);
    }
    let t = ((p - a).dot(d) / length_sq).clamp(SimScalar::ZERO, SimScalar::ONE);
    p.distance(a + d * t)
}

/// The candidate vertex deepest inside `rho` of the tangent leg from `anchors[j]` to
/// `anchors[j + 1]` between the circles of `radii` (`rho` itself in every pull; per anchor in
/// `D-H8`'s validation V4, which still asks for `rho`, the uniform clearance), if any, and
/// whether it is an obstacle vertex outside the channel and its end triangles (D-3). The
/// candidates are, in this order, the portal vertices, the start and goal triangles' vertices,
/// and the obstacle vertices near the leg; of equally deep ones the first wins, so a vertex of the channel keeps its portal side. A free vertex (`free`) is no
/// candidate: it bounds nothing, and the segment predicate judges the leg (plan
/// `2026-11-19-partial-knowledge-funnel` D-4). Nor is a vertex in `barred`, the vertices cycle
/// closure barred at `anchors` (plan `2026-12-16-refine-cycle-closure` D-1 (C-b)), so the result
/// is the leg's deepest candidate that is not barred.
fn deepest_violation(
    mesh: &NavMesh,
    (items, extra): (&[(Anchor, Anchor)], &[u32]),
    anchors: &[Anchor],
    (j, radii, rho): (usize, Radii<'_>, SimScalar),
    (free, barred): (&[u32], &[u32]),
    obstacles: &mut Obstacles<'_, '_>,
) -> Option<(Anchor, bool)> {
    let leg = leg(mesh, anchors, j, radii, free);
    obstacle_vertices_near(
        mesh,
        obstacles.access,
        obstacles.segment,
        (leg.from, leg.to),
        rho,
        &mut obstacles.scratch.near,
    );
    let rounded = |v: u32| {
        anchors
            .iter()
            .any(|a| matches!(*a, Anchor::Vertex(w, _) if w == v))
    };
    // The start and goal triangles' own vertices and the obstacle vertices near the leg are in
    // no portal; their side is the side of the leg they lie on.
    let side_of = |v: u32| {
        if leg.direction.cross_2d(mesh.vertex(v).to_sim() - leg.from) > SimScalar::ZERO {
            Side::Left
        } else {
            Side::Right
        }
    };
    let channel = 2 * (items.len() - 2) + extra.len();
    let candidates = items[1..items.len() - 1]
        .iter()
        .flat_map(|&(l, r)| [l, r])
        .chain(extra.iter().map(|&v| Anchor::Vertex(v, side_of(v))))
        .chain(
            obstacles
                .scratch
                .near
                .iter()
                .map(|&v| Anchor::Vertex(v, side_of(v))),
        );
    let mut worst: Option<(SimScalar, Anchor, bool)> = None;
    for (index, candidate) in candidates.enumerate() {
        let Anchor::Vertex(v, _) = candidate else {
            continue;
        };
        if rounded(v) || free.binary_search(&v).is_ok() || barred.contains(&v) {
            continue;
        }
        let p = centre(mesh, candidate);
        let distance = distance_to_segment(p, leg.from, leg.to);
        let outside = index >= channel;
        if (outside || obstacles.scratch.exempt_all)
            && approached_at_an_end(p, distance, (anchors[j], anchors[j + 1]))
        {
            continue;
        }
        // A hair inside the circle is rounding, not a collision.
        if distance + SimScalar::from_raw(1 << 12) < rho
            && worst.is_none_or(|(d, _, _)| distance < d)
        {
            worst = Some((distance, candidate, outside));
        }
    }
    worst.map(|(_, anchor, outside)| (anchor, outside))
}

/// Whether a vertex at `p`, `distance` from a leg, comes nearest the leg at one of its ends that
/// is the start or the goal (`ends`, the leg's two anchors). The disc stands at that point
/// already, fitting or wedged, so the approach is not the leg's to fix, and rounding the vertex
/// would only circle it (plan `2026-11-19-funnel-fallbacks` D-2.2, for every candidate of the
/// zero-room pulls; applied to the obstacle vertices of D-3 in every pull, evidence WP2). A
/// clamped point ([`Anchor::Pass`]) counts as such an end here, and only here: the route passes
/// it as a point (plan `2026-11-19-partial-knowledge-funnel` Amendment 1).
fn approached_at_an_end(p: SimVec2, distance: SimScalar, ends: (Anchor, Anchor)) -> bool {
    [ends.0, ends.1].into_iter().any(
        |end| matches!(end, Anchor::Point(q) | Anchor::Pass(q, _) if p.distance(q) <= distance),
    )
}

/// The first clamped point of `anchors` implied by the circle beside it (plan
/// `2026-11-19-partial-knowledge-funnel` Amendment 3): an [`Anchor::Pass`] at index `j` next to
/// an `Anchor::Vertex(O, s)` with the clamped point's own side `s`, `O` not in `free`, and the
/// point within `rho + 2 CLAMP_PAD` of `O`, on exact squares. The clamp puts the point at
/// `rho + CLAMP_PAD` from the centre of the disc it exits, rounded by less than one more
/// [`CLAMP_PAD`], so a point on `O`'s circle passes the test. The route rounding `O` on side `s`
/// keeps `rho` from `O` and passes `O` on that side, which is all the point encodes; as a point
/// anchor it would only turn `O`'s arc into a chord or add a kink out of it.
fn implied_pass(mesh: &NavMesh, anchors: &[Anchor], rho: SimScalar, free: &[u32]) -> Option<usize> {
    let reach = rho + CLAMP_PAD + CLAMP_PAD;
    let reach_sq = reach * reach;
    (1..anchors.len().saturating_sub(1)).find(|&j| {
        let Anchor::Pass(p, side) = anchors[j] else {
            return false;
        };
        [anchors[j - 1], anchors[j + 1]]
            .into_iter()
            .any(|neighbour| {
                matches!(neighbour, Anchor::Vertex(o, s) if s == side
                && free.binary_search(&o).is_err()
                && mesh.vertex(o).to_sim().distance_sq(p) <= reach_sq)
            })
    })
}

/// Step 2 of [`string_pull`]: drops clamped points implied by the circle beside them
/// ([`implied_pass`], Amendment 3), drops turns against their side and inserts violated vertices,
/// closing every cycle it enters (plan `2026-12-16-refine-cycle-closure` D-1, D-2; B-289).
///
/// One round `R` on the list `A` makes the first of these changes that applies:
/// 1. the first implied clamped point is dropped;
/// 2. else the first anchor that turns against its side is dropped;
/// 3. else `A` is **well-turned**, and:
///    - **(C-a) closure:** if `A` equals, anchor for anchor, a list of the epoch's history `H`,
///      the entries from that one to the last are the cycle's well-turned lists. The list becomes
///      the one of them, `A*`, that is least by the key of [`close_cycle`] (the length of its route
///      under the pull's `emission`, then its anchor count, then [`canonical_order`]); the vertex
///      `v*` that `A*`'s entry inserted is barred at exactly `A*`; `H` is emptied, which starts a
///      new epoch;
///    - **(C-b) insertion:** else the legs are scanned in order and each leg's candidates deepest
///      first, ties to the earlier candidate ([`deepest_violation`]); the first candidate not
///      barred at `A` is inserted, and `A` is appended to `H` with it;
///    - **(C-c) convergence:** else (no violation, or every one barred) `A` is returned.
///
/// `R` is a pure function of `A`, so every trajectory is eventually periodic. A fixed point is a
/// taut string over the candidate discs, and none is reachable when, for a candidate that is not
/// exempt, an end lies inside its circle (E1, a wedged start) or two candidates on opposite sides
/// are closer than `2ρ` (E2, a pinch): each list then fails a test, without the circle a leg
/// violates it and with it a degenerate tangent turns it against its side, and the pull cycles.
/// With no bar the insertion is the deepest violation of the first violated leg, so a pull that
/// never repeats a list is refined exactly as before closure existed. Bars and `H` last one pull.
///
/// **The round bound applies per epoch** (D-2): at most `4 (items + outside) + 8` rounds since the
/// pull began or since its last closure, where `outside` counts the distinct vertices outside the
/// channel and its end triangles inserted so far (D-3). A pull at the bound returns its current
/// list and is counted in [`FunnelScratch`]'s `bound_hits`. The bound caps cost; it is not what
/// ends the loop. **Theorem T:** every closure adds a bar `(A*, v*)` that was not present (`A*`'s
/// entry inserted `v*`, so it was unbarred at `A*`), bars are pairs from the finite set of
/// reachable lists and the finite candidate pool, so a pull makes finitely many closures, and
/// between closures an epoch lasts at most the bound's rounds.
// PERFORMANCE RATIONALE:
// Why: Each round must first drop a clamped point that the circle beside it implies (Amendment 3).
// What: One pass over the anchors per round, which finds nothing at once on a pull without an
// `Anchor::Pass` (every all-known pull), with no list of clamped points kept beside the anchors.
// Trade-off: A linear scan per round of a few dozen anchors, instead of bookkeeping that would
// have to follow every insertion and removal.
fn refine(
    mesh: &NavMesh,
    (items, extra): (&[(Anchor, Anchor)], &[u32]),
    mut anchors: Vec<Anchor>,
    (rho, strategy, emission): (SimScalar, PullStrategy, Emission),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
) -> Vec<Anchor> {
    obstacles.scratch.outside.clear();
    // The history and the barred list are moved out of the scratch for the pull, so the
    // selection's emission can borrow the rest of the scratch, and moved back with their capacity.
    let mut cycles = std::mem::take(&mut obstacles.scratch.cycles);
    let mut barred = std::mem::take(&mut obstacles.scratch.barred);
    cycles.clear();
    let (mut round, mut longest, mut converged) = (0, 0, false);
    while round < 4 * (items.len() + obstacles.scratch.outside.len()) + 8 {
        round += 1;
        if let Some(j) = implied_pass(mesh, &anchors, rho, free) {
            anchors.remove(j);
            continue;
        }
        if let Some(j) = (1..anchors.len().saturating_sub(1))
            .find(|&j| !turns_with_side(mesh, &anchors, j, (Radii::Uniform(rho), strategy), free))
        {
            anchors.remove(j);
            continue;
        }
        if let Some(k) = cycles.entry_of(&anchors) {
            close_cycle(
                mesh,
                (&mut cycles, k),
                (rho, emission),
                free,
                obstacles,
                &mut anchors,
            );
            longest = longest.max(round);
            round = 0;
            continue;
        }
        cycles.barred_at(&anchors, &mut barred);
        let Some((j, (vertex, outside))) = first_violation(
            mesh,
            (items, extra),
            &anchors,
            rho,
            (free, &barred),
            obstacles,
        ) else {
            converged = true;
            break;
        };
        if let Anchor::Vertex(v, _) = vertex {
            if outside {
                let known = &mut obstacles.scratch.outside;
                if let Err(at) = known.binary_search(&v) {
                    known.insert(at, v);
                }
            }
            cycles.record(&anchors, v);
        }
        anchors.insert(j + 1, vertex);
    }
    barred.clear();
    let scratch = &mut *obstacles.scratch;
    scratch.cycles = cycles;
    scratch.barred = barred;
    scratch.longest_epoch = scratch
        .longest_epoch
        .max(u64::try_from(longest.max(round)).unwrap_or(u64::MAX));
    scratch.bound_hits += u64::from(!converged);
    anchors
}

/// (C-b) of [`refine`]: the first leg `j` of `anchors`, in order, with a violating candidate not
/// in `barred`, and that leg's deepest such candidate with whether it lies outside the channel
/// ([`deepest_violation`]); `None` when no leg has one.
fn first_violation(
    mesh: &NavMesh,
    (items, extra): (&[(Anchor, Anchor)], &[u32]),
    anchors: &[Anchor],
    rho: SimScalar,
    (free, barred): (&[u32], &[u32]),
    obstacles: &mut Obstacles<'_, '_>,
) -> Option<(usize, (Anchor, bool))> {
    (0..anchors.len() - 1).find_map(|j| {
        deepest_violation(
            mesh,
            (items, extra),
            anchors,
            (j, Radii::Uniform(rho), rho),
            (free, barred),
            obstacles,
        )
        .map(|found| (j, found))
    })
}

/// (C-a) of [`refine`] (plan `2026-12-16-refine-cycle-closure` D-1): closes the cycle whose
/// well-turned lists are the history entries from `k` to the last. The list kept, `A*`, is the
/// least by a lexicographic key that is a function of the list alone, so `A*` does not depend on
/// where the trajectory entered the cycle:
/// 1. the length of the route the pull's `emission` makes of the list at `rho`
///    ([`emitted_length`]; not computed when the cycle has one well-turned list);
/// 2. the anchor count;
/// 3. [`canonical_order`].
///
/// `anchors` becomes `A*`, the vertex `A*`'s entry inserted is barred at `A*`, the history is
/// emptied, and the closure is counted.
fn close_cycle(
    mesh: &NavMesh,
    (cycles, k): (&mut Cycles, usize),
    (rho, emission): (SimScalar, Emission),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
    anchors: &mut Vec<Anchor>,
) {
    let last = cycles.entries.len();
    let mut kept = k;
    if last - k > 1 {
        let mut best = emitted_length(mesh, cycles.list(k), (rho, emission), free, obstacles);
        for entry in k + 1..last {
            let length = emitted_length(mesh, cycles.list(entry), (rho, emission), free, obstacles);
            let (list, held) = (cycles.list(entry), cycles.list(kept));
            let order = (length, list.len())
                .cmp(&(best, held.len()))
                .then_with(|| canonical_order(list, held));
            if order == std::cmp::Ordering::Less {
                (kept, best) = (entry, length);
            }
        }
    }
    anchors.clear();
    anchors.extend_from_slice(cycles.list(kept));
    #[cfg(test)]
    obstacles.scratch.closed.push(ClosedCycle {
        lists: (k..last).map(|e| cycles.list(e).to_vec()).collect(),
        kept: anchors.clone(),
        barred: cycles.entries[kept].vertex,
    });
    cycles.bar_and_restart(kept);
    obstacles.scratch.closures += 1;
}

/// Key 1 of the cycle selection (D-1): the length, in world units, of the route the pull's
/// `emission` makes of `anchors` at the padded radius `rho` ([`emit`]), that is the
/// [`FunnelRoute::length`] [`radius_funnel`] returns had its refinement ended on `anchors`. The
/// waypoints are written into the scratch's reused buffer (D-4).
fn emitted_length(
    mesh: &NavMesh,
    anchors: &[Anchor],
    (rho, emission): (SimScalar, Emission),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
) -> SimScalar {
    let mut points = std::mem::take(&mut obstacles.scratch.measured);
    let mut tangents = std::mem::take(&mut obstacles.scratch.tangents);
    emit(
        mesh,
        anchors,
        (rho, emission),
        free,
        obstacles,
        (&mut points, &mut tangents),
    );
    let length = polyline_length(&points);
    obstacles.scratch.measured = points;
    obstacles.scratch.tangents = tangents;
    length
}

/// Key 3 of the cycle selection (D-1): the canonical order of two anchor lists, compared anchor
/// by anchor ([`anchor_order`]), the shorter first when one is a prefix of the other.
fn canonical_order(a: &[Anchor], b: &[Anchor]) -> std::cmp::Ordering {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| anchor_order(x, y))
        .find(|order| order.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// The canonical order of two anchors (D-1, key 3): a point before a clamped point before a
/// vertex; points by raw `(x, y)`, clamped points by raw `(x, y)` and then side, vertices by
/// index and then side, with `Left` before `Right`. Raw Q32.32 only, no float.
fn anchor_order(a: Anchor, b: Anchor) -> std::cmp::Ordering {
    let side = |s: Side| u8::from(s == Side::Right);
    let kind = |a: Anchor| match a {
        Anchor::Point(_) => 0_u8,
        Anchor::Pass(..) => 1,
        Anchor::Vertex(..) => 2,
    };
    match (a, b) {
        (Anchor::Point(p), Anchor::Point(q)) => (p.x.raw(), p.y.raw()).cmp(&(q.x.raw(), q.y.raw())),
        (Anchor::Pass(p, s), Anchor::Pass(q, t)) => {
            (p.x.raw(), p.y.raw(), side(s)).cmp(&(q.x.raw(), q.y.raw(), side(t)))
        }
        (Anchor::Vertex(v, s), Anchor::Vertex(w, t)) => (v, side(s)).cmp(&(w, side(t))),
        _ => kind(a).cmp(&kind(b)),
    }
}

/// How far a leg between two arc waypoints may dip inside the circle of `r + margin`, in world
/// units: half of [`CORNER_SAFETY_MARGIN`], so every leg keeps at least `r + margin / 2` from the
/// vertex it turns around.
pub const ARC_CHORD_DIP: SimScalar = SimScalar::from_raw(CORNER_SAFETY_MARGIN.raw() / 2);

/// Bisection depth bound of one arc: at most `2^ARC_MAX_DEPTH` legs per rounded vertex.
const ARC_MAX_DEPTH: u32 = 6;

/// Smallest `|a + b|^2` treated as two opposite directions when bisecting an arc.
const OPPOSITE_SUM_SQ: SimScalar = SimScalar::from_raw(1 << 20);

/// The unit direction halfway along the arc from `a` to `b` in the sense `arc_sign` (+1
/// counter-clockwise, -1 clockwise); both are unit vectors from the circle's centre.
fn arc_middle(a: SimVec2, b: SimVec2, arc_sign: i32) -> SimVec2 {
    let sum = a + b;
    if sum.length_sq() <= OPPOSITE_SUM_SQ {
        return perp(a) * arc_sign;
    }
    let bisector = sum.normalize_or_zero();
    if a.cross_2d(b) * arc_sign >= SimScalar::ZERO {
        bisector
    } else {
        -bisector
    }
}

/// Pushes the waypoints strictly inside the arc from `a` to `b` (unit directions from `c`, in
/// the sense `arc_sign`), on the circle of radius `rho`: the arc is halved until every chord
/// keeps at least `floor` from `c`, at most [`ARC_MAX_DEPTH`] times.
fn arc_points(
    (c, rho, floor): (SimVec2, SimScalar, SimScalar),
    (a, b): (SimVec2, SimVec2),
    arc_sign: i32,
    depth: u32,
    out: &mut Vec<SimVec2>,
) {
    // The chord from `a` to `b` keeps `rho |a + b| / 2` from the centre when the arc is at most
    // a half turn; compared on squares.
    let short = a.cross_2d(b) * arc_sign >= SimScalar::ZERO;
    let sum = a + b;
    if depth >= ARC_MAX_DEPTH || (short && sum.length_sq() * rho * rho >= floor * floor * 4) {
        return;
    }
    let m = arc_middle(a, b, arc_sign);
    arc_points((c, rho, floor), (a, m), arc_sign, depth + 1, out);
    out.push(c + m * rho);
    arc_points((c, rho, floor), (m, b), arc_sign, depth + 1, out);
}

/// Replaces each rounded vertex's arc by waypoints on its circle (D-6, Amendment 2): the two
/// tangent points and, between them, the points of the arc halved until every chord keeps at
/// least `rho - dip` from the vertex. The polyline is then never longer than the
/// tangent-and-arc route and dips at most `dip` inside its circle. A free vertex (`free`, D-1) has
/// no circle: it is emitted once, as itself. Returns the waypoints and whether the first leg is a
/// D-A3 departure ([`depart_from_inside`]).
///
/// `radii` gives each vertex's circle: one `rho` in every pull, one per anchor in rule `D-H8`'s
/// re-emission (plan `2026-11-28-unified-crowd-horizon` §24.5 W4), each arc then keeping its own
/// `rho_j - dip`. `owners`, when given, is cleared and receives, in step with the waypoints, the
/// index of the anchor each belongs to: 0 for the start, the last index for the goal, `j` for a
/// tangent or arc point of anchor `j`.
pub(crate) fn emit_waypoints(
    mesh: &NavMesh,
    anchors: &[Anchor],
    (radii, dip): (Radii<'_>, SimScalar),
    free: &[u32],
    owners: Option<&mut Vec<usize>>,
) -> (Vec<SimVec2>, bool) {
    let (mut points, mut tangents) = (Vec::new(), Vec::new());
    let departed = emit_waypoints_into(
        mesh,
        anchors,
        (radii, dip),
        free,
        owners,
        (&mut points, &mut tangents),
    );
    (points, departed)
}

/// [`emit_waypoints`] into `points` (cleared first), with `tangents` a reused buffer of the
/// list's tangent legs; returns whether the first leg is a D-A3 departure.
fn emit_waypoints_into(
    mesh: &NavMesh,
    anchors: &[Anchor],
    (radii, dip): (Radii<'_>, SimScalar),
    free: &[u32],
    mut owners: Option<&mut Vec<usize>>,
    (points, tangents): (&mut Vec<SimVec2>, &mut Vec<Tangent>),
) -> bool {
    tangents.clear();
    tangents
        .extend((0..anchors.len().saturating_sub(1)).map(|j| leg(mesh, anchors, j, radii, free)));
    points.clear();
    points.push(centre(mesh, anchors[0]));
    let mut departed = false;
    if let Some(owners) = owners.as_deref_mut() {
        owners.clear();
    }
    own(owners.as_deref_mut(), points.len(), 0);
    for j in 1..anchors.len().saturating_sub(1) {
        emit_anchor(
            mesh,
            (anchors, j),
            (radii, dip),
            (free, tangents),
            (points, &mut departed),
        );
        own(owners.as_deref_mut(), points.len(), j);
    }
    points.push(centre(mesh, anchors[anchors.len() - 1]));
    own(owners.as_deref_mut(), points.len(), anchors.len() - 1);
    match owners {
        Some(owners) => dedup_with_owners(points, owners),
        None => points.dedup(),
    }
    departed
}

/// Pushes the waypoints of anchor `j` of [`emit_waypoints`]: a point, a clamped point and a free
/// vertex as themselves; a vertex's tangent points and arc on its circle of `radii.at(j)`, or the
/// D-A3 departure when `j` is the first anchor after the start and the start lies inside that
/// circle (which sets `departed`).
fn emit_anchor(
    mesh: &NavMesh,
    (anchors, j): (&[Anchor], usize),
    (radii, dip): (Radii<'_>, SimScalar),
    (free, tangents): (&[u32], &[Tangent]),
    (points, departed): (&mut Vec<SimVec2>, &mut bool),
) {
    let c = centre(mesh, anchors[j]);
    let Anchor::Vertex(_, side) = anchors[j] else {
        points.push(c);
        return;
    };
    if is_free(anchors[j], free) {
        points.push(c);
        return;
    }
    let rho = radii.at(j);
    let floor = rho - dip;
    let (enter, leave) = (tangents[j - 1].to, tangents[j].from);
    let arc_sign = if side == Side::Left { 1 } else { -1 };
    let n_out = (leave - c).normalize_or_zero();
    if let (1, Anchor::Point(start)) = (j, anchors[0]) {
        let departure = Departure {
            start,
            centre: c,
            rho,
            floor,
            n_out,
            arc_sign,
        };
        if depart_from_inside(&departure, points) {
            *departed = true;
            points.push(leave);
            return;
        }
    }
    points.push(enter);
    let n_in = (enter - c).normalize_or_zero();
    if n_in != SimVec2::ZERO && n_out != SimVec2::ZERO {
        arc_points((c, rho, floor), (n_in, n_out), arc_sign, 0, points);
    }
    points.push(leave);
}

/// Gives the waypoints pushed since `owners` was last filled (up to `len`) the owner `j`.
fn own(owners: Option<&mut Vec<usize>>, len: usize, j: usize) {
    if let Some(owners) = owners {
        owners.resize(len, j);
    }
}

/// [`Vec::dedup`] of `points` with `owners` kept in step: of a run of equal consecutive points the
/// first is kept, with its owner.
fn dedup_with_owners(points: &mut Vec<SimVec2>, owners: &mut Vec<usize>) {
    let mut kept = 0;
    for i in 0..points.len() {
        if kept > 0 && points[i] == points[kept - 1] {
            continue;
        }
        points[kept] = points[i];
        owners[kept] = owners[i];
        kept += 1;
    }
    points.truncate(kept);
    owners.truncate(kept);
}

/// The first rounded vertex of a route whose start may lie inside its circle (D-A3): the start
/// and the vertex `centre` in world units, the circle's radius `rho` and chord `floor`, the unit
/// normal `n_out` at which the arc leaves, and the arc's sense (`1` counter-clockwise, `-1`
/// clockwise).
struct Departure {
    start: SimVec2,
    centre: SimVec2,
    rho: SimScalar,
    floor: SimScalar,
    n_out: SimVec2,
    arc_sign: i32,
}

/// Whether `start` lies strictly inside the circle of radius `rho` about `c` (`0 < d < rho`) and
/// behind the arc's leave normal `n_out` by less than a half turn in the arc's sense `arc_sign`:
/// the start of a D-A3 departure ([`depart_from_inside`]). Returns `d` and the start's unit
/// direction from `c`.
fn start_inside(
    start: SimVec2,
    (c, rho): (SimVec2, SimScalar),
    n_out: SimVec2,
    arc_sign: i32,
) -> Option<(SimScalar, SimVec2)> {
    let away = start - c;
    let d = away.length();
    if d >= rho || d == SimScalar::ZERO || n_out == SimVec2::ZERO {
        return None;
    }
    let n_s = away.normalize_or_zero();
    if n_s == SimVec2::ZERO || n_s.cross_2d(n_out) * arc_sign <= SimScalar::ZERO {
        return None;
    }
    Some((d, n_s))
}

/// D-A3 (plan `2026-12-03-movement-work-on-solver` Amendment 3): the departure of a start that
/// lies strictly inside the circle of the first vertex it rounds, `0 < d < rho` with `d` its
/// distance from the vertex, and behind the arc's leave point by less than a half turn.
///
/// Today's tangent from such a start is degenerate: it runs along the radius, so the route would
/// begin with a leg straight out to the circle and then turn about 90° onto the arc. Instead the
/// route leaves along the tangent of the start's own circle, `T = perp(n_s) · σ`:
/// - **straight to the leave point** when that point lies in the band the tangent line keeps,
///   `(L − c) · n_s ≥ d`: nothing is pushed, and the caller pushes the leave point;
/// - **otherwise along `T`** to where it meets the circle, `P₁ = S + T · sqrt(rho² − d²)`, then
///   round the arc from `P₁` to the leave point with [`arc_points`] and the same floor.
///
/// Every point of the first leg is at least `d` from the vertex, so the clearance the start has
/// never drops; the direction of the first leg tends to the ordinary tangent as `d → rho`; and
/// the tangent-and-arc is never longer than the radial leg and arc it replaces. Returns whether
/// the departure applied; when it did not, nothing was pushed and the caller emits the arc as
/// before.
fn depart_from_inside(departure: &Departure, points: &mut Vec<SimVec2>) -> bool {
    let Departure {
        start,
        centre: c,
        rho,
        floor,
        n_out,
        arc_sign,
    } = *departure;
    let Some((d, n_s)) = start_inside(start, (c, rho), n_out, arc_sign) else {
        return false;
    };
    if (n_out * rho).dot(n_s) >= d {
        return true;
    }
    let Ok(run) = (rho * rho - d * d).sqrt() else {
        return false;
    };
    let p1 = start + perp(n_s) * (run * arc_sign);
    let n1 = (p1 - c).normalize_or_zero();
    if n1 == SimVec2::ZERO {
        return false;
    }
    points.push(p1);
    arc_points((c, rho, floor), (n1, n_out), arc_sign, 0, points);
    true
}

/// Rule `D-H8`'s W1 (plan `2026-11-28-unified-crowd-horizon` §24.4): the unit direction `u` from
/// anchor `j`'s vertex to the middle of the arc the base emission at `rho` takes round it, or
/// `None` when anchor `j` is not a vertex with a circle (a point, a clamped point, a free vertex)
/// or the arc's ends are degenerate.
///
/// `n_in` and `n_out` are the unit directions to the arc's tangent points at `rho`; for a D-A3
/// departure ([`start_inside`]) `n_in` is the start's own direction. `u` is [`arc_middle`] of the
/// two in the arc's sense, so the open half-plane `{p : (p − v) · u > 0}` is where the route
/// passes the corner, and the corner's own walls lie behind it.
pub(crate) fn arc_middle_at(
    mesh: &NavMesh,
    anchors: &[Anchor],
    j: usize,
    rho: SimScalar,
    free: &[u32],
) -> Option<SimVec2> {
    let Anchor::Vertex(_, side) = anchors[j] else {
        return None;
    };
    if is_free(anchors[j], free) || j == 0 || j + 1 >= anchors.len() {
        return None;
    }
    let c = centre(mesh, anchors[j]);
    let radii = Radii::Uniform(rho);
    let enter = leg(mesh, anchors, j - 1, radii, free).to;
    let leave = leg(mesh, anchors, j, radii, free).from;
    let arc_sign = if side == Side::Left { 1 } else { -1 };
    let n_out = (leave - c).normalize_or_zero();
    let departure = match (j, anchors[0]) {
        (1, Anchor::Point(start)) => start_inside(start, (c, rho), n_out, arc_sign),
        _ => None,
    };
    let n_in = departure.map_or_else(|| (enter - c).normalize_or_zero(), |(_, n_s)| n_s);
    if n_in == SimVec2::ZERO || n_out == SimVec2::ZERO {
        return None;
    }
    Some(arc_middle(n_in, n_out, arc_sign))
}

/// Rule `D-H8`'s V1: whether the tangent from `anchors[j]`'s circle to `anchors[j + 1]`'s under
/// `radii` exists, `|d|² > k²` with `k = σ_b ρ_b − σ_a ρ_a` (one circle not within reach of the
/// other; [`tangent_between`] otherwise degenerates to the perpendicular).
pub(crate) fn tangent_exists(
    mesh: &NavMesh,
    anchors: &[Anchor],
    j: usize,
    radii: Radii<'_>,
    free: &[u32],
) -> bool {
    let (a, b) = (anchors[j], anchors[j + 1]);
    let d = centre(mesh, b) - centre(mesh, a);
    let k = radii.at(j + 1) * sigma(b, free) - radii.at(j) * sigma(a, free);
    d.length_sq() > k * k
}

/// Rule `D-H8`'s V4: whether the tangent leg from `anchors[j]` to `anchors[j + 1]` under `radii`
/// keeps `rho` (the uniform `r + CORNER_SAFETY_MARGIN`) from every candidate vertex the route does
/// not round: [`deepest_violation`]'s test at `rho`, with its end exemptions as in an inscribed
/// pull. `items` and `extra` are the pull's ([`pull_items`]; the start and goal triangles'
/// vertices).
pub(crate) fn leg_keeps_clearance(
    mesh: &NavMesh,
    (items, extra): (&[(Anchor, Anchor)], &[u32]),
    anchors: &[Anchor],
    (j, radii, rho): (usize, Radii<'_>, SimScalar),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
) -> bool {
    obstacles.scratch.exempt_all = false;
    deepest_violation(
        mesh,
        (items, extra),
        anchors,
        (j, radii, rho),
        (free, &[]),
        obstacles,
    )
    .is_none()
}

/// The finest step of a zero-room arc, as a fraction of a turn: `1 / 2^ZERO_ROOM_ARC_SPLITS`
/// (plan `2026-11-19-funnel-fallbacks` Amendment 2).
const ZERO_ROOM_ARC_SPLITS: u32 = 5;

/// `cos(2π / 32)` floored to the raw grid: the zero-room emission bisects any step between two
/// consecutive arc lines wider than a thirty-second of a turn (D-2.4 as Amendment 2 sets it).
// PERFORMANCE RATIONALE:
// Why: A circumscribed polygon whose sides each span an angle `θ` is `tan(θ/2) / (θ/2)` times
// the arc it replaces, so a route that rounds many corners in a row is longer than the exact
// route by that factor: 1.0548 for an eighth of a turn, 1.0130 for a sixteenth, 1.0032 for a
// thirty-second. The oracle bound the routes are held to is 1.01.
// What: The step is the largest power-of-two fraction of a turn whose factor is at most 1.01,
// a thirty-second (`zero_room_arc_step_is_the_largest_within_the_oracle_bound` computes it), and
// a lookup constant instead of a cosine computed at run time.
// Trade-off: Up to 32 lines per full turn of arc instead of 8, in the zero-room retry only (the
// other pulls emit inscribed arcs and never reach this code), which runs in no measured battle.
const ZERO_ROOM_ARC_STEP_COS: SimScalar = SimScalar::from_raw(4_212_440_703);

/// Bound on the bisections and on the redundancy passes of one circumscribed arc: a full turn
/// at the finest step needs 32 lines and 31 bisections, with gates besides.
const ARC_MAX_LINES: usize = 4 << ZERO_ROOM_ARC_SPLITS;

/// The tolerance within which a gate's normal counts as the arc's end normal: a gate
/// exactly at an end of the arc is kept, not lost to the rounding of `diamond`.
const ARC_ANGLE_TOLERANCE: SimScalar = SimScalar::from_raw(1 << 12);

/// The run of a gate line (plan `2026-11-19-funnel-fallbacks` D-2.5): how far, in world units,
/// the zero-room route follows a gate on each side of its touch point before a neighbouring
/// leg may leave it, for a disc of `radius`.
///
/// A neighbouring leg reaches the gate line at most `ε` ([`ZERO_ROOM_SLACK`]) off it. Leaving the
/// gate `s` from the touch point, it stays `sqrt(r² + s²) - ε ≈ r + s² / 2r - ε` from the feature
/// across, which is at least `r` when `s ≥ sqrt(2 r ε)`. The run is that bound rounded up to a
/// power of two, `2^⌈log₂ √(2rε)⌉`, so the run's points are exact: 2⁻⁵ for `r = 1`, 2⁻⁶ for
/// `r = 0.5`.
#[must_use]
pub fn gate_run(radius: SimScalar) -> SimScalar {
    let need = radius * 2 * ZERO_ROOM_SLACK;
    let mut run = SimScalar::from_raw(1);
    // At most 63 doublings reach the largest raw value; the square of a run of 2^-16 world
    // units or more is exact.
    for _ in 0..63 {
        if run * run >= need {
            break;
        }
        run = run * 2;
    }
    run
}

/// The fixed coordinate of an axis-aligned gate line, which its waypoints take exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateAxis {
    /// The line `x = c`.
    X(SimScalar),
    /// The line `y = c`.
    Y(SimScalar),
    /// A gate across a diagonal pinch: its points are not snapped (plan §9).
    Diagonal,
}

/// One line of a circumscribed arc: the boundary of the half-plane `(x - c) · normal <= offset`
/// round the arc's vertex `c` (D-2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArcLine {
    /// Diamond angle of the normal from the arc's first normal, in the arc's sense, in [0, 4).
    angle: SimScalar,
    /// Unit normal, pointing away from `c`.
    normal: SimVec2,
    /// Distance of the line from `c`, in world units.
    offset: SimScalar,
    /// Order among lines of equal angle and offset (D-4): tangents and bisectors 0, gates their
    /// feature's index plus one.
    order: u32,
    /// For a gate line, its axis; `None` for a tangent or a bisector.
    gate: Option<GateAxis>,
    /// For a gate line, the feature across the pinch, in world units (the origin otherwise).
    feature: SimVec2,
}

/// A monotone stand-in for the angle from `a` to `b` in the sense `arc_sign`, in [0, 4): the
/// diamond angle of `b` in the frame of `a`, linear in each quarter turn. Both are unit vectors.
fn diamond(a: SimVec2, b: SimVec2, arc_sign: i32) -> SimScalar {
    let x = a.dot(b);
    let y = a.cross_2d(b) * arc_sign;
    let one = SimScalar::ONE;
    if y >= SimScalar::ZERO {
        if x >= SimScalar::ZERO {
            if x + y == SimScalar::ZERO {
                SimScalar::ZERO
            } else {
                y / (x + y)
            }
        } else {
            one - x / (y - x)
        }
    } else if x < SimScalar::ZERO {
        one * 2 - y / (-x - y)
    } else {
        one * 3 + x / (x - y)
    }
}

/// The point, relative to the arc's vertex, where the lines `x · a = ha` and `x · b = hb` meet;
/// `None` for parallel lines, or when the point lies beyond the fixed-point range.
fn line_meet(a: SimVec2, ha: SimScalar, b: SimVec2, hb: SimScalar) -> Option<SimVec2> {
    let cross = a.cross_2d(b);
    if cross == SimScalar::ZERO {
        return None;
    }
    let x = perp(a) * hb - perp(b) * ha;
    Some(SimVec2::new(
        x.x.checked_div(cross)?,
        x.y.checked_div(cross)?,
    ))
}

/// The gate line of the vertex `c` against the feature point `f` (D-2.3): normal towards `f`,
/// offset half the distance. An axis-aligned pair gets an exact normal, offset and axis, so its
/// waypoints are exact; `None` when `f` is `c`.
fn gate_line(c: SimVec2, f: SimVec2, order: u32) -> Option<ArcLine> {
    let w = f - c;
    let (normal, offset, axis) = if w.y == SimScalar::ZERO && w.x != SimScalar::ZERO {
        let sign = w.x.signum();
        (
            SimVec2::new(sign, SimScalar::ZERO),
            w.x.abs() / 2,
            GateAxis::X(c.x + w.x / 2),
        )
    } else if w.x == SimScalar::ZERO && w.y != SimScalar::ZERO {
        let sign = w.y.signum();
        (
            SimVec2::new(SimScalar::ZERO, sign),
            w.y.abs() / 2,
            GateAxis::Y(c.y + w.y / 2),
        )
    } else {
        let length = w.length();
        if length == SimScalar::ZERO {
            return None;
        }
        (w / length, length / 2, GateAxis::Diagonal)
    };
    Some(ArcLine {
        angle: SimScalar::ZERO,
        normal,
        offset,
        order,
        gate: Some(axis),
        feature: f,
    })
}

/// Fills `lines` with the circumscribed arc of the vertex `c` from the unit normal `n_in` to
/// `n_out` in the sense `arc_sign` (D-2.4): its two tangent lines at `rho`, the gate line of
/// every feature whose normal lies in the arc, and bisecting lines at `rho` wherever two
/// consecutive normals are more than a thirty-second of a turn apart (Amendment 2), in angular
/// order. Of lines with
/// one normal the nearest is kept.
fn arc_lines(
    (c, rho): (SimVec2, SimScalar),
    (n_in, n_out, arc_sign): (SimVec2, SimVec2, i32),
    features: &[NearFeature],
    lines: &mut Vec<ArcLine>,
) {
    lines.clear();
    let total = diamond(n_in, n_out, arc_sign);
    let tangent_line = |angle, normal| ArcLine {
        angle,
        normal,
        offset: rho,
        order: 0,
        gate: None,
        feature: SimVec2::ZERO,
    };
    lines.push(tangent_line(SimScalar::ZERO, n_in));
    if n_out != n_in {
        lines.push(tangent_line(total, n_out));
    }
    for (order, feature) in (1_u32..).zip(features) {
        let Some(mut gate) = gate_line(c, feature.point, order) else {
            continue;
        };
        let mut angle = diamond(n_in, gate.normal, arc_sign);
        if angle >= SimScalar::from_i32(4) - ARC_ANGLE_TOLERANCE {
            angle = SimScalar::ZERO;
        }
        if angle <= total + ARC_ANGLE_TOLERANCE {
            gate.angle = angle.min(total);
            lines.push(gate);
        }
    }
    lines.sort_unstable_by_key(|l| (l.angle, l.offset, l.order));
    lines.dedup_by(|later, kept| {
        if later.normal != kept.normal {
            return false;
        }
        if later.offset < kept.offset {
            *kept = ArcLine {
                angle: kept.angle,
                ..*later
            };
        }
        true
    });
    let mut k = 0;
    for _ in 0..ARC_MAX_LINES {
        if k + 1 >= lines.len() {
            break;
        }
        let (a, b) = (lines[k].normal, lines[k + 1].normal);
        let short = a.cross_2d(b) * arc_sign >= SimScalar::ZERO;
        if short && a.dot(b) >= ZERO_ROOM_ARC_STEP_COS {
            k += 1;
            continue;
        }
        let m = arc_middle(a, b, arc_sign);
        lines.insert(k + 1, tangent_line(diamond(n_in, m, arc_sign), m));
    }
}

/// Drops every inner line of a circumscribed arc that its neighbours' meeting point already
/// satisfies (D-2.4), until none is left to drop.
fn drop_redundant_lines(lines: &mut Vec<ArcLine>, arc_sign: i32) {
    for _ in 0..ARC_MAX_LINES {
        let mut changed = false;
        let mut i = 1;
        while i + 1 < lines.len() {
            let (a, b) = (lines[i - 1], lines[i + 1]);
            let short = a.normal.cross_2d(b.normal) * arc_sign > SimScalar::ZERO;
            let covered = line_meet(a.normal, a.offset, b.normal, b.offset)
                .is_some_and(|x| x.dot(lines[i].normal) <= lines[i].offset);
            if short && covered {
                lines.remove(i);
                changed = true;
            } else {
                i += 1;
            }
        }
        if !changed {
            break;
        }
    }
}

/// `p` moved onto `line` when it is an axis-aligned gate: its fixed coordinate is assigned.
fn snap(mut p: SimVec2, line: &ArcLine) -> SimVec2 {
    match line.gate {
        Some(GateAxis::X(x)) => p.x = x,
        Some(GateAxis::Y(y)) => p.y = y,
        Some(GateAxis::Diagonal) | None => {}
    }
    p
}

/// Whether a leg that leaves (or reaches) a gate at `x` in the unit direction `direction`
/// passes within `radius` of the gate's `feature`, under the segment predicate's own exact Q16
/// test (plan `2026-11-19-funnel-fallbacks` Amendment 1).
///
/// The leg is taken `4 radius` long: `x` lies at most a run from the gate's touch point, so it is
/// less than `radius + rho` plus a run from the feature, and no point of the leg farther than
/// that plus `radius` from `x` can come within `radius` of it. A longer leg than the real one can
/// only ask for a run where none was needed, never drop a needed one.
fn leg_needs_run(x: SimVec2, direction: SimVec2, feature: SimVec2, radius: SimScalar) -> bool {
    let far = x + direction * (radius * 4);
    let q = QPoint::from_sim;
    point_segment_distance_sq(q(feature), q(x), q(far)).is_below(radius_q(radius))
}

/// Pushes the waypoints of one circumscribed arc round `c` (D-2.4 and D-2.5): the meeting
/// points of consecutive lines, and on each gate its run's two ends unless a meeting point
/// lies farther along it. A meeting point within a gate's run of its touch point is replaced by
/// the run's end only when the neighbouring leg through it would pass within `radius` of the
/// gate's feature (Amendment 1): elsewhere the meeting point is kept and the route walks no run
/// it does not need. `ends` describes the anchor before and the one after: whether it is a point
/// within the circle, whose side of a gate keeps no run end (the route reaches the point
/// directly), and the point itself when it is the start or the goal. A start or goal lying on
/// the gate next to its tangent line is where that line meets the gate: the meeting point is the
/// point itself, not its rounded image, which could lie a hair beyond it (D-2.5).
fn emit_arc(
    c: SimVec2,
    lines: &[ArcLine],
    (run, radius, arc_sign): (SimScalar, SimScalar, i32),
    ends: [(bool, Option<SimVec2>); 2],
    (out, run_ends): (&mut Vec<SimVec2>, &mut Vec<usize>),
) {
    let n = lines.len();
    if n == 1 && lines[0].gate.is_none() {
        out.push(c + lines[0].normal * lines[0].offset);
        return;
    }
    // A start or goal on an axis gate beside its own tangent line (the first or the last).
    let on_gate = |point: Option<SimVec2>, gate: &ArcLine| {
        point.filter(|&p| {
            matches!(gate.gate, Some(GateAxis::X(_) | GateAxis::Y(_))) && snap(p, gate) == p
        })
    };
    let meet = |i: usize| {
        let (a, b) = (&lines[i], &lines[i + 1]);
        let end = if i == 0 {
            on_gate(ends[0].1, b)
        } else if i + 2 == n {
            on_gate(ends[1].1, a)
        } else {
            None
        };
        end.or_else(|| {
            line_meet(a.normal, a.offset, b.normal, b.offset).map(|x| snap(snap(c + x, a), b))
        })
    };
    // Signed position of `p` along line `i` from its touch point, in the arc's sense.
    let along = |i: usize, p: SimVec2| {
        let (u, h) = (lines[i].normal, lines[i].offset);
        (p - c - u * h).dot(perp(u) * arc_sign)
    };
    let run_end = |i: usize, sign: i32| {
        let (u, h) = (lines[i].normal, lines[i].offset);
        snap(c + u * h + perp(u) * (run * (arc_sign * sign)), &lines[i])
    };
    let is_gate = |i: usize| lines[i].gate.is_some();
    // The direction of travel along line `i`, in the arc's sense.
    let forward = |i: usize| perp(lines[i].normal) * arc_sign;
    // Whether gate `i` keeps its meeting point with the line before it: the point lies before
    // the run, or the leg arriving along that line keeps `radius` from the gate's feature.
    let entry_kept = |i: usize| {
        i > 0
            && meet(i - 1).is_some_and(|x| {
                along(i, x) < -run || !leg_needs_run(x, -forward(i - 1), lines[i].feature, radius)
            })
    };
    // Likewise its meeting point with the line after it, and the leg leaving along that line.
    let exit_kept = |i: usize| {
        i + 1 < n
            && meet(i).is_some_and(|x| {
                along(i, x) > run || !leg_needs_run(x, forward(i + 1), lines[i].feature, radius)
            })
    };
    for i in 0..n {
        if i > 0 {
            if let Some(x) = meet(i - 1) {
                let absorbed =
                    (is_gate(i - 1) && !exit_kept(i - 1)) || (is_gate(i) && !entry_kept(i));
                if !absorbed {
                    out.push(x);
                }
            }
        }
        if is_gate(i) {
            let entry_reached = i == 0 && ends[0].0;
            if !entry_kept(i) && !entry_reached {
                run_ends.push(out.len());
                out.push(run_end(i, -1));
            }
            let exit_kept = exit_kept(i);
            let exit_reached = i + 1 == n && ends[1].0;
            if !exit_kept && !exit_reached {
                run_ends.push(out.len());
                out.push(run_end(i, 1));
            }
        }
    }
}

/// The zero-room retry's waypoints (plan `2026-11-19-funnel-fallbacks` D-2): each rounded
/// vertex's arc is emitted circumscribed at `rho`, with a gate line across every pinch closer
/// than `radius + rho` whose normal lies in the arc.
///
/// A point anchor within `rho` of the vertex gives its end of the arc the direction to the
/// point, since the tangent from a point inside the circle is degenerate. A free vertex (`free`,
/// D-1) has no circle and no gate: it is emitted once, as itself. The waypoints are written into
/// `points` (cleared first); `tangents` is a reused buffer of the list's tangent legs.
fn emit_zero_room(
    mesh: &NavMesh,
    anchors: &[Anchor],
    (rho, radius): (SimScalar, SimScalar),
    free: &[u32],
    obstacles: &mut Obstacles<'_, '_>,
    (points, tangents): (&mut Vec<SimVec2>, &mut Vec<Tangent>),
) {
    tangents.clear();
    tangents.extend(
        anchors
            .windows(2)
            .map(|pair| tangent(mesh, (pair[0], pair[1]), rho, free)),
    );
    let run = gate_run(radius);
    points.clear();
    points.push(centre(mesh, anchors[0]));
    for j in 1..anchors.len().saturating_sub(1) {
        let c = centre(mesh, anchors[j]);
        let Anchor::Vertex(v, side) = anchors[j] else {
            points.push(c);
            continue;
        };
        if is_free(anchors[j], free) {
            points.push(c);
            continue;
        }
        let inside = |a: Anchor| match a {
            Anchor::Point(p) if p.distance(c) < rho => Some(p),
            _ => None,
        };
        let (before, after) = (inside(anchors[j - 1]), inside(anchors[j + 1]));
        let point_of = |a: Anchor| match a {
            Anchor::Point(p) => Some(p),
            Anchor::Vertex(..) | Anchor::Pass(..) => None,
        };
        let n_in = (before.unwrap_or(tangents[j - 1].to) - c).normalize_or_zero();
        let n_out = (after.unwrap_or(tangents[j].from) - c).normalize_or_zero();
        if n_in == SimVec2::ZERO || n_out == SimVec2::ZERO {
            points.push(tangents[j - 1].to);
            continue;
        }
        let arc_sign = if side == Side::Left { 1 } else { -1 };
        let scratch = &mut *obstacles.scratch;
        blocking_features_near(
            mesh,
            obstacles.access,
            obstacles.segment,
            (v, radius + rho),
            &mut scratch.features,
        );
        arc_lines(
            (c, rho),
            (n_in, n_out, arc_sign),
            &scratch.features,
            &mut scratch.lines,
        );
        drop_redundant_lines(&mut scratch.lines, arc_sign);
        emit_arc(
            c,
            &scratch.lines,
            (run, radius, arc_sign),
            [
                (before.is_some(), point_of(anchors[j - 1])),
                (after.is_some(), point_of(anchors[j + 1])),
            ],
            (&mut *points, &mut scratch.run_ends),
        );
    }
    points.push(centre(mesh, anchors[anchors.len() - 1]));
    drop_unneeded_runs(mesh, obstacles, radius, points);
    drop_rounding_beside_the_ends(points);
    points.dedup();
}

/// Drops every inner waypoint closer than [`ZERO_ROOM_SLACK`] to the start or the goal. Such a
/// point is a meeting point of a line through that end, computed with rounding: it can lie a hair
/// beyond the end, towards the obstacle the disc touches there, where the end itself fits. The
/// route goes to the end directly instead.
fn drop_rounding_beside_the_ends(points: &mut Vec<SimVec2>) {
    let (Some(&start), Some(&goal)) = (points.first(), points.last()) else {
        return;
    };
    let last = points.len() - 1;
    let slack_sq = ZERO_ROOM_SLACK * ZERO_ROOM_SLACK;
    let mut index = 0;
    points.retain(|&p| {
        index += 1;
        let inner = index > 1 && index - 1 < last;
        !inner || (p.distance_sq(start) >= slack_sq && p.distance_sq(goal) >= slack_sq)
    });
}

/// Drops, in route order, each gate run's end whose neighbouring waypoints are joined by a leg
/// the segment predicate passes for the disc of `radius` (plan `2026-11-19-funnel-fallbacks`
/// Amendment 1): a gate is followed for its run only where the leg leaving it would otherwise
/// pass within `r` of an obstacle. Two arcs that share a gate (a pinch between two rounded
/// vertices) each add a run end on their side of the touch point; the route then walks the
/// union of the two runs once, not forth and back.
fn drop_unneeded_runs(
    mesh: &NavMesh,
    obstacles: &mut Obstacles<'_, '_>,
    radius: SimScalar,
    points: &mut Vec<SimVec2>,
) {
    let scratch = &mut *obstacles.scratch;
    scratch.keep.clear();
    scratch.keep.resize(points.len(), true);
    for &k in &scratch.run_ends {
        let Some(before) = (0..k).rev().find(|&i| scratch.keep[i]) else {
            continue;
        };
        let Some(&after) = points.get(k + 1) else {
            continue;
        };
        if segment_clear(
            mesh,
            obstacles.access,
            obstacles.segment,
            points[before],
            after,
            radius,
        ) {
            scratch.keep[k] = false;
        }
    }
    let mut index = 0;
    points.retain(|_| {
        index += 1;
        scratch.keep[index - 1]
    });
    scratch.run_ends.clear();
}

/// Waypoints through the midpoints of the portals: the fallback when a funnel leg fails the
/// segment predicate (D-6).
#[must_use]
pub fn portal_midpoints(
    mesh: &NavMesh,
    start: SimVec2,
    goal: SimVec2,
    portals: &[(u32, u32)],
) -> Vec<SimVec2> {
    let mut points = Vec::with_capacity(portals.len() + 2);
    points.push(start);
    for &(l, r) in portals {
        points.push((mesh.vertex(l).to_sim() + mesh.vertex(r).to_sim()) / 2);
    }
    points.push(goal);
    points.dedup();
    points
}

/// The unit travel direction of the tangent between two anchors, exposed for tests. Every vertex
/// anchor is taken as rounded by its circle of `rho`, as for a request that knows every structure.
#[must_use]
pub fn tangent_direction(mesh: &NavMesh, from: Anchor, to: Anchor, rho: SimScalar) -> SimVec2 {
    tangent(mesh, (from, to), rho, &[]).direction
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "tests: a seeded map that does not build is a failed test"
)]
mod tests {
    use super::*;
    use crate::navmesh::predicates::LatticePoint;
    use crate::navmesh::segment::NearFeature;

    fn unit(degrees: f64) -> SimVec2 {
        let radians = degrees.to_radians();
        SimVec2::new(
            SimScalar::from_num(radians.cos()),
            SimScalar::from_num(radians.sin()),
        )
        .normalize_or_zero()
    }

    /// Every emitted arc point lies on the circle, and every chord between consecutive points
    /// (tangent points included) keeps at least `rho - ARC_CHORD_DIP` from the centre, for
    /// small turns, a right angle, a half turn and a wrap beyond it, in both senses.
    /// D-A3's departure: a start inside the circle, behind the leave point, leaves along its own
    /// tangent (case 2, a tangent point on the circle, then the arc) or straight to the leave point
    /// (case 1, nothing pushed); a start on or outside the circle, or ahead of the leave point,
    /// is left to the ordinary emission (nothing pushed, `false`).
    #[test]
    fn a_start_inside_the_circle_departs_along_its_own_tangent() {
        let c = SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10));
        let rho = SimScalar::from_num(0.55);
        let floor = rho - ARC_CHORD_DIP;
        let at = |degrees: f64, d: f64| c + unit(degrees) * SimScalar::from_num(d);
        let departure = |start: SimVec2, leave_degrees: f64| Departure {
            start,
            centre: c,
            rho,
            floor,
            n_out: unit(leave_degrees),
            arc_sign: 1,
        };
        // Case 2: 0.525 from the vertex at 200°, leaving at 300° counter-clockwise.
        let start = at(200.0, 0.525);
        let mut points = Vec::new();
        assert!(depart_from_inside(&departure(start, 300.0), &mut points));
        let first = points
            .first()
            .copied()
            .expect("invariant: case 2 pushes P1");
        let tolerance = SimScalar::from_raw(1 << 16);
        assert!(
            (first.distance(c) - rho).abs() <= tolerance,
            "{first:?} off the circle"
        );
        let tangent = perp(unit(200.0));
        let leg = first - start;
        assert!(
            leg.cross_2d(tangent).abs() <= tolerance,
            "{leg:?} not along the tangent"
        );
        assert!(
            leg.dot(tangent) > SimScalar::ZERO,
            "{leg:?} leaves backwards"
        );
        // Case 1: the leave point at 210° lies in the band the tangent keeps.
        let mut points = Vec::new();
        assert!(depart_from_inside(&departure(start, 210.0), &mut points));
        assert!(
            points.is_empty(),
            "case 1 goes straight to the leave point: {points:?}"
        );
        // Just outside the circle, well outside it, at the vertex, or ahead of the leave point:
        // not applied.
        for (start, leave) in [
            (at(200.0, 0.56), 300.0),
            (at(200.0, 0.8), 300.0),
            (c, 300.0),
            (at(200.0, 0.525), 150.0),
        ] {
            let mut points = Vec::new();
            assert!(!depart_from_inside(&departure(start, leave), &mut points));
            assert_eq!(points, []);
        }
    }

    #[test]
    fn arc_points_stay_on_the_circle_and_chords_keep_the_floor() {
        let c = SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(7));
        let rho = SimScalar::from_num(0.55);
        let floor = rho - ARC_CHORD_DIP;
        let tolerance = SimScalar::from_raw(1 << 16);
        for (from, sweep) in [(0.0, 10.0), (30.0, 90.0), (-90.0, 180.0), (45.0, 250.0)] {
            for arc_sign in [1, -1] {
                let a = unit(from);
                let b = unit(from + sweep * f64::from(arc_sign));
                let mut points = vec![c + a * rho];
                arc_points((c, rho, floor), (a, b), arc_sign, 0, &mut points);
                points.push(c + b * rho);
                for &p in &points {
                    assert!(
                        (p.distance(c) - rho).abs() <= tolerance,
                        "{p:?} off the circle"
                    );
                }
                for pair in points.windows(2) {
                    let middle = (pair[0] + pair[1]) / 2;
                    assert!(
                        middle.distance(c) + tolerance >= floor,
                        "sweep {sweep} sense {arc_sign}: chord {pair:?} dips below the floor"
                    );
                    // Consecutive points advance in the arc's sense.
                    let turn = (pair[0] - c).cross_2d(pair[1] - c) * arc_sign;
                    assert!(turn >= SimScalar::ZERO, "sweep {sweep}: {pair:?} goes back");
                }
                let pieces = points.len() - 1;
                assert!(pieces <= 1 << ARC_MAX_DEPTH, "{pieces} pieces");
            }
        }
    }

    /// The predicate's verdict on the disc of `radius` swept along `[a, b]` against the point
    /// `p`: whether it keeps `radius` (rounded up to the Q16 grid, the ends floored to it).
    fn keeps(p: SimVec2, (a, b): (SimVec2, SimVec2), radius: SimScalar) -> bool {
        use super::super::predicates::{point_segment_distance_sq, QPoint};
        use super::super::segment::radius_q;
        let q = |v: SimVec2| QPoint::from_sim(v);
        !point_segment_distance_sq(q(p), q(a), q(b)).is_below(radius_q(radius))
    }

    /// The shipped terrain radii, in sixteenths of a world unit.
    const SHIPPED_RADII: [i64; 9] = [5, 6, 8, 9, 10, 12, 14, 15, 16];

    /// D-2.1: legs tangent to the circles of `r + ZERO_ROOM_SLACK` keep `r` from the vertices
    /// they are tangent to under the segment predicate, for every shipped radius and sixteen
    /// directions (the eight axis and diagonal classes, and each turned by 20 degrees): from a
    /// point to a vertex on either side, and between two vertices on the same and on opposite
    /// sides.
    #[test]
    fn zero_room_legs_keep_the_disc_radius() {
        let c = SimVec2::new(SimScalar::from_num(20), SimScalar::from_num(20));
        for sixteenths in SHIPPED_RADII {
            let radius = SimScalar::from_raw(sixteenths << 28);
            let rho = radius + ZERO_ROOM_SLACK;
            for class in 0..8 {
                for turn in [0.0, 20.0] {
                    let direction = unit(f64::from(class) * 45.0 + turn);
                    let far = c + direction * SimScalar::from_num(7);
                    for side in [-1, 1] {
                        let leg = tangent_between((far, 0, rho), (c, side, rho));
                        assert!(
                            keeps(c, (far, leg.to), radius),
                            "r {radius}, class {class} + {turn}, side {side}: {:?}",
                            (far, leg.to)
                        );
                        let other = c + direction * SimScalar::from_num(5);
                        for other_side in [-1, 1] {
                            let leg = tangent_between((c, side, rho), (other, other_side, rho));
                            for vertex in [c, other] {
                                assert!(
                                    keeps(vertex, (leg.from, leg.to), radius),
                                    "r {radius}, class {class} + {turn}, sides {side} \
                                     {other_side}: {:?}",
                                    (leg.from, leg.to)
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// D-2.5: a neighbouring leg that leaves a gate line `ε` off it, on the feature's side,
    /// keeps `r` from the feature across when it leaves `GATE_RUN(r)` from the touch point, and
    /// does not when it leaves a quarter of that, for every shipped radius: the run is needed and
    /// enough. The gate is `y = 10`, the feature `(10, 10 - r)` below it.
    #[test]
    fn gate_runs_keep_the_feature_across() {
        let ten = SimScalar::from_num(10);
        for sixteenths in SHIPPED_RADII {
            let radius = SimScalar::from_raw(sixteenths << 28);
            let feature = SimVec2::new(ten, ten - radius);
            let run = gate_run(radius);
            let leg = |s: SimScalar| {
                let y = ten - ZERO_ROOM_SLACK;
                (
                    SimVec2::new(ten + s, y),
                    SimVec2::new(ten + SimScalar::from_num(4), y),
                )
            };
            assert!(keeps(feature, leg(run), radius), "r {radius}: run {run}");
            assert!(
                !keeps(feature, leg(run / 4), radius),
                "r {radius}: a quarter run {} is already enough",
                run / 4
            );
        }
        assert_eq!(gate_run(SimScalar::ONE), SimScalar::from_raw(1 << 27));
        assert_eq!(gate_run(SimScalar::HALF), SimScalar::from_raw(1 << 26));
    }

    /// D-2.4 and plan §9: the circumscribed arc of a vertex across a pinch of exactly `2r`,
    /// with the route arriving and leaving at 30 degrees from the pinch's normal and following
    /// the arc's tangent lines from 3 units away.
    ///
    /// - An axis-aligned pinch (feature `(1.25, 0)` from the vertex) is snapped onto its gate,
    ///   and every leg keeps `r` from the vertex and from the feature.
    /// - A diagonal pinch on a Pythagorean lattice pair (feature `(0.75, 1.0)` from it) is not
    ///   snapped: its gate's direction `(-0.8, 0.6)` is not dyadic, so the run's points round off
    ///   the line and the predicate refuses the run by rounding alone (it keeps `r` less two Q16
    ///   steps). Such a geometry keeps the counted fallback (plan §9; evidence WP3). None was
    ///   found in the plan's 47,607 corpus routes.
    #[test]
    fn a_circumscribed_arc_passes_an_exact_pinch() {
        let radius = SimScalar::from_num(0.625);
        let rho = radius + ZERO_ROOM_SLACK;
        let c = SimVec2::new(SimScalar::from_num(20), SimScalar::from_num(20));
        let quarter =
            |x: i32, y: i32| SimVec2::new(SimScalar::from_num(x) / 4, SimScalar::from_num(y) / 4);
        for (offset, degrees) in [(quarter(5, 0), 0.0), (quarter(3, 4), 53.130_102_354_155_98)] {
            let f = c + offset;
            for arc_sign in [1, -1] {
                let n_in = unit(degrees - 30.0 * f64::from(arc_sign));
                let n_out = unit(degrees + 30.0 * f64::from(arc_sign));
                let feature = NearFeature {
                    point: f,
                    distance_sq: 0,
                };
                let mut lines = Vec::new();
                arc_lines((c, rho), (n_in, n_out, arc_sign), &[feature], &mut lines);
                drop_redundant_lines(&mut lines, arc_sign);
                assert!(lines.iter().any(|l| l.gate.is_some()), "{lines:?}");
                let back = |n: SimVec2, sign: i32| {
                    c + n * rho + perp(n) * (SimScalar::from_num(3) * (arc_sign * sign))
                };
                let mut points = vec![back(n_in, -1)];
                emit_arc(
                    c,
                    &lines,
                    (gate_run(radius), radius, arc_sign),
                    [(false, None), (false, None)],
                    (&mut points, &mut Vec::new()),
                );
                points.push(back(n_out, 1));
                let diagonal = offset.x != SimScalar::ZERO && offset.y != SimScalar::ZERO;
                let rounding = SimScalar::from_raw(2 << 16);
                let mut all_keep_r = true;
                for pair in points.windows(2) {
                    for p in [c, f] {
                        all_keep_r &= keeps(p, (pair[0], pair[1]), radius);
                        assert!(
                            keeps(p, (pair[0], pair[1]), radius - rounding),
                            "offset {offset:?}, sense {arc_sign}: leg {pair:?} within r of {p:?}"
                        );
                    }
                }
                assert_eq!(all_keep_r, !diagonal, "offset {offset:?}, sense {arc_sign}");
            }
        }
    }

    /// Amendment 2: the zero-room arc's step is the largest power-of-two fraction of a turn whose
    /// circumscribed length factor `tan(θ/2) / (θ/2)` is at most the oracle bound 1.01, and the
    /// constant is its cosine floored to the raw grid.
    #[test]
    #[allow(
        clippy::cast_precision_loss,
        reason = "the raw constant is below 2^33, exact in an f64"
    )]
    fn zero_room_arc_step_is_the_largest_within_the_oracle_bound() {
        let factor = |splits: u32| {
            let half = std::f64::consts::PI / f64::from(1_u32 << splits);
            half.tan() / half
        };
        let splits = (2..16).find(|&k| factor(k) <= 1.01).unwrap_or(0);
        assert_eq!(splits, ZERO_ROOM_ARC_SPLITS);
        assert!(factor(splits) < 1.0033 && factor(splits - 1) > 1.01);
        let step = 2.0 * std::f64::consts::PI / f64::from(1_u32 << splits);
        let raw = (step.cos() * 4_294_967_296.0).floor();
        assert!((raw - ZERO_ROOM_ARC_STEP_COS.raw() as f64).abs() < 0.5);
    }

    /// The N1 layout of plan `2026-11-19-partial-knowledge-funnel` §3.4 on a flat 24 × 24 map: a
    /// known 2×8 at cell (6, 2) and an unknown 4×4 at (9, 9); returns the map and its mask.
    fn n1_map() -> (crate::grid::GameMap, Vec<bool>) {
        use crate::footprint::StructureFootprint;
        use crate::grid::{CliffLevel, GameMap, MapCell};
        use sim_types::EntityId;
        let mut map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(1)))
            .expect("invariant: 24 × 24 is a valid map size");
        map.place_structure(EntityId(1), (6, 2), StructureFootprint::square(2, 8))
            .expect("invariant: the 2×8 fits the empty map");
        map.place_structure(EntityId(2), (9, 9), StructureFootprint::square(4, 4))
            .expect("invariant: the 4×4 fits beside the 2×8");
        let mut known = vec![false; 24 * 24];
        for y in 2..10 {
            for x in 6..8 {
                known[y * 24 + x] = true;
            }
        }
        (map, known)
    }

    /// D-1: a free vertex has no circle. A tangent touches it, a portal's free end is not
    /// shrunk, and a pull through a channel that bends at a free vertex shared by two portals
    /// emits that vertex itself, once, with no waypoint of an arc round it.
    #[test]
    fn free_vertices_are_points() {
        use crate::navmesh::search::{find_route, MeshSearch};
        use crate::pathfinding::PathRequestWithVision;
        let (map, known) = n1_map();
        let mesh = NavMesh::build(&map).expect("invariant: a valid map builds a mesh");
        let radius = SimScalar::from_num(0.75);
        let request = PathRequestWithVision {
            start: SimVec2::new(SimScalar::from_num(3.5), SimScalar::from_num(4.5)),
            goal: SimVec2::new(SimScalar::from_num(15.5), SimScalar::from_num(14.5)),
            radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: Some(&known),
            class: crate::TerrainClass::GROUND,
        };
        let mut search = MeshSearch::default();
        find_route(&mesh, &mut search, &map, &request).expect("a route exists");
        let portals = search.channel().to_vec();
        let access = Access::new(&mesh, &map, &request);
        let mut segment = SegmentScratch::default();
        let mut scratch = FunnelScratch::default();
        let rho = radius + CORNER_SAFETY_MARGIN;
        let route = radius_funnel(
            &mesh,
            (request.start, request.goal),
            &portals,
            &[],
            (
                rho,
                Emission::Inscribed { dip: ARC_CHORD_DIP },
                PullStrategy::Shrunk,
            ),
            &mut Obstacles {
                access: &access,
                segment: &mut segment,
                scratch: &mut scratch,
            },
        );
        let open = |t: u32| access.open(t);
        let bends: Vec<u32> = route
            .anchors
            .iter()
            .filter_map(|&a| match a {
                Anchor::Vertex(v, _) if !mesh.vertex_blocks(v, open) => Some(v),
                _ => None,
            })
            .collect();
        assert!(
            !bends.is_empty(),
            "the route bends at no free vertex: {route:?}"
        );
        for v in bends {
            let shared = portals.windows(2).any(|pair| {
                [pair[0].0, pair[0].1].contains(&v) && [pair[1].0, pair[1].1].contains(&v)
            });
            assert!(shared, "vertex {v} is in no two consecutive portals");
            let c = mesh.vertex(v).to_sim();
            assert_eq!(
                route.waypoints.iter().filter(|&&w| w == c).count(),
                1,
                "the free vertex {c:?} is not emitted once: {route:?}"
            );
            assert!(
                route
                    .waypoints
                    .iter()
                    .all(|&w| w == c || w.distance(c) >= rho),
                "a waypoint on a circle round the free vertex {c:?}: {route:?}"
            );
            let free = [v];
            let left = Anchor::Vertex(v, Side::Left);
            let tangent = tangent(&mesh, (Anchor::Point(request.start), left), rho, &free);
            assert_eq!(tangent.to, c, "a tangent touches the free vertex itself");
        }
        let (a, b) = (
            SimVec2::ZERO,
            SimVec2::new(SimScalar::from_num(2), SimScalar::ZERO),
        );
        assert_eq!(shrink(a, b, rho, (false, false)), (a, b));
        let (_, far) = shrink(a, b, rho, (true, false));
        assert_eq!(far, b, "a free end is not shrunk");
    }

    /// The pull's free list after D-3 (as amended) for the channel `portals`, with `extra` as the
    /// end-triangle vertices, all given by lattice position, for a disc of radius 1.0 under the
    /// knowledge `known`. Asserts first that each vertex in `free` is free and each in `obstacle`
    /// is not, then returns whether each of `free` survives the rule.
    fn survivors(
        map: &crate::grid::GameMap,
        known: &[bool],
        (portals, extra): (&[(LatticePoint, LatticePoint)], &[LatticePoint]),
        (free, obstacle): (&[LatticePoint], &[LatticePoint]),
    ) -> Vec<bool> {
        use crate::pathfinding::PathRequestWithVision;
        let mesh = NavMesh::build(map).expect("invariant: a valid map builds a mesh");
        let index = |p: LatticePoint| {
            mesh.vertices()
                .iter()
                .position(|&w| w == p)
                .and_then(|i| u32::try_from(i).ok())
                .expect("invariant: every fixture point is a mesh vertex")
        };
        let portals: Vec<(u32, u32)> = portals.iter().map(|&(l, r)| (index(l), index(r))).collect();
        let extra: Vec<u32> = extra.iter().map(|&p| index(p)).collect();
        let centre = SimVec2::new(SimScalar::from_num(1), SimScalar::from_num(1));
        let request = PathRequestWithVision {
            start: centre,
            goal: centre,
            radius: SimScalar::ONE,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: Some(known),
            class: crate::TerrainClass::GROUND,
        };
        let access = Access::new(&mesh, map, &request);
        let rho = SimScalar::ONE + CORNER_SAFETY_MARGIN;
        let (mut list, mut judged) = (Vec::new(), Vec::new());
        free_vertices(&mesh, (&portals, &extra), &access, &mut list);
        for &p in free {
            assert!(list.binary_search(&index(p)).is_ok(), "{p:?} is not free");
        }
        for &p in obstacle {
            assert!(list.binary_search(&index(p)).is_err(), "{p:?} is free");
        }
        keep_clearance_corners(
            &mesh,
            (&portals, &extra),
            (rho, &access),
            (&mut list, &mut judged),
        );
        free.iter()
            .map(|&p| list.binary_search(&index(p)).is_ok())
            .collect()
    }

    /// D-3 as amended (Amendment 2, A2.5 item 4), at r 1.0 on hand-built channels. A free
    /// vertex diagonally beyond a known contour's convex corner, within `rho` and under its arc,
    /// leaves the free list and keeps its circle; a free vertex straight beside a wall point, or
    /// on an edge's normal through a real corner, within `rho`, stays a point; and a free vertex
    /// whose partner across a portal is that corner stays a point, as before (D-2 clamps it).
    #[test]
    fn keep_clearance_corners_keeps_a_circle_only_under_an_arc() {
        use crate::footprint::StructureFootprint;
        use crate::grid::{CellFlags, CliffLevel, GameMap, MapCell};
        use sim_types::{EntityId, FootprintShape};
        let q = LatticePoint::new;
        let far = q(0, 64);
        // A known 5 × 5 contour at (4, 4) with a 1.5-cell chamfer: corner (5.5, 4). An unknown
        // 2 × 2 at (4, 2) with a half-width of a quarter cell: corner (5.25, 3.25), 0.79 away,
        // strictly inside the corner's outward wedge.
        let mut map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(1)))
            .expect("invariant: 16 × 16 is a valid map size");
        let chamfered = StructureFootprint {
            width: 5,
            height: 5,
            shape: FootprintShape::Box {
                half_width_q: 10,
                half_height_q: 10,
                chamfer_q: 6,
            },
        };
        map.place_structure(EntityId(1), (4, 4), chamfered)
            .expect("invariant: open ground");
        let small = StructureFootprint {
            width: 2,
            height: 2,
            shape: FootprintShape::Box {
                half_width_q: 1,
                half_height_q: 1,
                chamfer_q: 0,
            },
        };
        map.place_structure(EntityId(2), (4, 2), small)
            .expect("invariant: open ground");
        let mut known = vec![false; 16 * 16];
        for y in 4..9 {
            for x in 4..9 {
                known[y * 16 + x] = true;
            }
        }
        let (corner, under) = (q(22, 16), q(21, 13));
        let kept = survivors(
            &map,
            &known,
            (&[(under, far)], &[corner]),
            (&[under], &[corner]),
        );
        assert_eq!(
            kept,
            [false],
            "a free vertex under the corner's arc keeps its circle"
        );
        let kept = survivors(
            &map,
            &known,
            (&[(under, corner)], &[]),
            (&[under], &[corner]),
        );
        assert_eq!(
            kept,
            [true],
            "a partner within rho stays free and is clamped"
        );
        // A straight wall `x >= 10` with an unknown 3 × 3 flush against it at (7, 5): the
        // interior vertex (9, 6) is 1.0 from the wall point (10, 6), on the wall's normal. The
        // blocked block of cells x 4..8, y 0..4 has the real corner (8, 4) one cell below the
        // structure's outline vertex (8, 5), which lies on the corner's west edge's normal.
        let mut map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(1)))
            .expect("invariant: 16 × 16 is a valid map size");
        for y in 0..16 {
            for x in 0..16 {
                let wall = x >= 10;
                let block = (4..8).contains(&x) && (0..4).contains(&y);
                if wall || block {
                    map.cell_mut(x, y).expect("invariant: on the map").flags = CellFlags::empty();
                }
            }
        }
        map.place_structure(EntityId(1), (7, 5), StructureFootprint::square(3, 3))
            .expect("invariant: open ground");
        let unknown = vec![false; 16 * 16];
        let (wall_point, beside) = (q(40, 24), q(36, 24));
        let kept = survivors(
            &map,
            &unknown,
            (&[(beside, far)], &[wall_point]),
            (&[beside], &[wall_point]),
        );
        assert_eq!(
            kept,
            [true],
            "a free vertex beside a straight wall stays a point"
        );
        let (block_corner, normal) = (q(32, 16), q(32, 20));
        let kept = survivors(
            &map,
            &unknown,
            (&[(normal, far)], &[block_corner]),
            (&[normal], &[block_corner]),
        );
        assert_eq!(
            kept,
            [true],
            "a free vertex on a corner's edge normal stays a point"
        );
    }

    /// Amendment 3 (A3.4 item 1): the constructed map of `free_vertices_beside_a_wall_stay_points`
    /// in its canonical orientation (symmetry 0, r 0.625, side 3, row 6). A wall fills x >= 12;
    /// north of row 9 a known 2 x 7 contour at (9, 9) of half-width 0.75 has its south-east
    /// corner `O` = (10.75, 9), 1.25 from the wall, an exact fit; an unknown 3 x 3 stands at
    /// (9, 6). D-2 clamps the free end (11, 9) onto `O`'s circle, and the zero-room pull rounds `O`
    /// on the left: the clamped point beside `L(O)` gives way to `O`'s circle, and the pull's route
    /// is legal. Before the amendment the pull was
    /// `[start, L(O), Pass(11.2991, 8.7009), Pass(11.3752, 9.0), …]` and its chords cut `O`'s
    /// clearance.
    #[test]
    fn a_clamped_point_gives_way_to_the_circle_it_lies_on() {
        use crate::navmesh::search::{find_route, MeshSearch};
        use crate::navmesh::segment::segment_clear;
        use crate::pathfinding::PathRequestWithVision;
        let (map, known) = exact_fit_map();
        let mesh = NavMesh::build(&map).expect("invariant: a valid map builds a mesh");
        let radius = SimScalar::from_raw(5 << 29);
        let request = PathRequestWithVision {
            start: SimVec2::new(SimScalar::from_num(10.5), SimScalar::from_num(7.5)),
            goal: SimVec2::new(SimScalar::from_num(11.375), SimScalar::from_num(15)),
            radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: Some(&known),
            class: crate::TerrainClass::GROUND,
        };
        let mut search = MeshSearch::default();
        find_route(&mesh, &mut search, &map, &request).expect("a route exists");
        let portals = search.channel().to_vec();
        let access = Access::new(&mesh, &map, &request);
        let ends = [request.start, request.goal]
            .map(|p| mesh.triangle_vertices(mesh.locate(p).expect("invariant: on the mesh")));
        let extra = [ends[0], ends[1]].concat();
        let mut segment = SegmentScratch::default();
        let mut scratch = FunnelScratch::default();
        let route = radius_funnel(
            &mesh,
            (request.start, request.goal),
            &portals,
            &extra,
            (
                radius + ZERO_ROOM_SLACK,
                Emission::ZeroRoom { radius },
                PullStrategy::Shrunk,
            ),
            &mut Obstacles {
                access: &access,
                segment: &mut segment,
                scratch: &mut scratch,
            },
        );
        let corner = LatticePoint::new(43, 36);
        let o = u32::try_from(
            mesh.vertices()
                .iter()
                .position(|&w| w == corner)
                .expect("invariant: the corner is a mesh vertex"),
        )
        .expect("invariant: a vertex index fits u32");
        let rounds = |a: Anchor| matches!(a, Anchor::Vertex(v, Side::Left) if v == o);
        let pass = |a: Anchor| matches!(a, Anchor::Pass(..));
        let beside_corner = route
            .anchors
            .windows(2)
            .any(|pair| (rounds(pair[0]) && pass(pair[1])) || (pass(pair[0]) && rounds(pair[1])));
        assert!(
            !beside_corner,
            "a clamped point beside L(10.75, 9): {:?}",
            route.anchors
        );
        for leg in route.waypoints.windows(2) {
            assert!(
                segment_clear(&mesh, &access, &mut segment, leg[0], leg[1], radius),
                "illegal leg {leg:?} of {route:?}"
            );
        }
        assert_implied_passes(&mesh, o, radius + ZERO_ROOM_SLACK);
    }

    /// The constructed map of [`a_clamped_point_gives_way_to_the_circle_it_lies_on`] and the mask
    /// that knows its contour.
    fn exact_fit_map() -> (crate::grid::GameMap, Vec<bool>) {
        use crate::footprint::StructureFootprint;
        use crate::grid::{CellFlags, CliffLevel, GameMap, MapCell};
        use sim_types::{EntityId, FootprintShape};
        let mut map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(1)))
            .expect("invariant: 16 × 16 is a valid map size");
        for y in 0..16 {
            for x in 0..16 {
                if x >= 12 || (x < 9 && y >= 9) {
                    map.cell_mut(x, y).expect("invariant: on the map").flags = CellFlags::empty();
                }
            }
        }
        let contour = StructureFootprint {
            width: 2,
            height: 7,
            shape: FootprintShape::Box {
                half_width_q: 3,
                half_height_q: 14,
                chamfer_q: 0,
            },
        };
        map.place_structure(EntityId(1), (9, 9), contour)
            .expect("invariant: open ground");
        map.place_structure(EntityId(2), (9, 6), StructureFootprint::square(3, 3))
            .expect("invariant: open ground");
        let mut known = vec![false; 16 * 16];
        for y in 9..16 {
            for x in 9..11 {
                known[y * 16 + x] = true;
            }
        }
        (map, known)
    }

    /// Hand-built anchors round the vertex `o`: a clamped point on `o`'s circle next to `L(o)`
    /// gives way ([`implied_pass`]); beside a vertex rounded on the other side, beyond
    /// `rho + 2 CLAMP_PAD`, or next to a free vertex, it stays.
    fn assert_implied_passes(mesh: &NavMesh, o: u32, rho: SimScalar) {
        let below =
            |offset: SimScalar| mesh.vertex(o).to_sim() - SimVec2::new(SimScalar::ZERO, offset);
        let end = Anchor::Point(SimVec2::ZERO);
        let pull = |pass: SimVec2, pass_side: Side| {
            [
                end,
                Anchor::Vertex(o, Side::Left),
                Anchor::Pass(pass, pass_side),
                end,
            ]
        };
        let on_circle = below(rho + CLAMP_PAD);
        assert_eq!(
            implied_pass(mesh, &pull(on_circle, Side::Left), rho, &[]),
            Some(2),
            "a clamped point on the circle of L(O) gives way"
        );
        assert_eq!(
            implied_pass(mesh, &pull(on_circle, Side::Right), rho, &[]),
            None,
            "a clamped point beside a vertex rounded on the other side stays"
        );
        assert_eq!(
            implied_pass(
                mesh,
                &pull(below(rho + CLAMP_PAD * 3), Side::Left),
                rho,
                &[]
            ),
            None,
            "a clamped point beyond rho + 2 CLAMP_PAD stays"
        );
        assert_eq!(
            implied_pass(mesh, &pull(on_circle, Side::Left), rho, &[o]),
            None,
            "a free vertex implies nothing"
        );
    }

    /// D-2: for seeded free ends with one to three obstacle points closer than `rho`, at every
    /// shipped terrain radius, the clamped point lies on the portal's line at least `rho` from
    /// every obstacle point, and no point of the line nearer the free end (by more than the pad)
    /// clears them all, so no candidate with a smaller offset would have done.
    #[test]
    fn the_clamp_clears_every_disc() {
        use rand::{Rng, SeedableRng};
        use rand_chacha::ChaCha8Rng;
        const SHIPPED_TERRAIN_RADII: [i64; 9] = [5, 6, 8, 9, 10, 12, 14, 15, 16];
        let mut rng = ChaCha8Rng::seed_from_u64(0x0c1a_3b5e);
        let mut exits = Vec::new();
        for sixteenths in SHIPPED_TERRAIN_RADII {
            let rho = SimScalar::from_raw(sixteenths << 28) + CORNER_SAFETY_MARGIN;
            let rho_sq = rho * rho;
            for _ in 0..200 {
                let quarter = |rng: &mut ChaCha8Rng| {
                    SimScalar::from_raw(i64::from(rng.gen_range::<i32, _>(0..64)) << 30)
                };
                let f = SimVec2::new(quarter(&mut rng), quarter(&mut rng));
                let u = SimVec2::new(
                    SimScalar::from_num(rng.gen_range::<i32, _>(-8..=8)),
                    SimScalar::from_num(rng.gen_range::<i32, _>(1..=8)),
                )
                .normalize_or_zero();
                let mut discs = Vec::new();
                while discs.len() < usize::try_from(rng.gen_range::<u32, _>(1..=3)).unwrap_or(1) {
                    let offset = SimVec2::new(
                        SimScalar::from_raw(rng.gen_range::<i64, _>(-(1 << 32)..(1 << 32))),
                        SimScalar::from_raw(rng.gen_range::<i64, _>(-(1 << 32)..(1 << 32))),
                    );
                    if offset.length_sq() < rho_sq {
                        discs.push(f + offset);
                    }
                }
                let p = clamp(f, u, rho, (&discs, &mut exits)).expect("the farthest exit clears");
                let t = (p - f).dot(u);
                assert!(
                    (f + u * t).distance(p) <= SimScalar::from_raw(1 << 4),
                    "{p:?} off the line through {f:?} along {u:?}"
                );
                for &q in &discs {
                    assert!(
                        q.distance_sq(p) >= rho_sq,
                        "{p:?} inside the disc round {q:?}"
                    );
                }
                let step = SimScalar::from_raw(1 << 24);
                let mut s = -t.abs() + CLAMP_PAD * 4;
                while s < t.abs() - CLAMP_PAD * 4 {
                    let x = f + u * s;
                    assert!(
                        discs.iter().any(|&q| q.distance(x) < rho + CLAMP_PAD),
                        "offset {s:?} clears every disc nearer than the clamp's {t:?}"
                    );
                    s += step;
                }
            }
        }
    }

    /// Distance from `p` to the line through `from` along the unit `direction`.
    fn line_distance(p: SimVec2, from: SimVec2, direction: SimVec2) -> SimScalar {
        direction.cross_2d(p - from).abs()
    }

    /// Plan `2026-11-28-unified-crowd-horizon` §24.9 test 1 (rule `D-H8`'s W4): the tangent
    /// between circles of unequal radii, for all four side combinations, is tangent to both (each
    /// centre's distance to the line equals its radius within 2⁻²⁰), its tangent points lie on
    /// their circles, and equal radii reproduce the uniform tangent bit for bit.
    #[test]
    fn unequal_radii_tangents_touch_both_circles() {
        let tolerance = SimScalar::from_raw(1 << 12);
        let a = SimVec2::new(SimScalar::from_num(3), SimScalar::from_num(4));
        let (ra, rb) = (SimScalar::from_num(0.75), SimScalar::from_num(0.55));
        for degrees in [0.0, 37.0, 90.0, 161.0, 250.0] {
            let b = a + unit(degrees) * SimScalar::from_num(5);
            for (sa, sb) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
                let t = tangent_between((a, sa, ra), (b, sb, rb));
                for (centre, radius, point) in [(a, ra, t.from), (b, rb, t.to)] {
                    let off = line_distance(centre, t.from, t.direction);
                    assert!(
                        (off - radius).abs() <= tolerance,
                        "{degrees} {sa} {sb}: {off}"
                    );
                    let on = centre.distance(point);
                    assert!(
                        (on - radius).abs() <= tolerance,
                        "{degrees} {sa} {sb}: {on}"
                    );
                }
                let rho = SimScalar::from_num(0.55);
                let uniform = tangent_between((a, sa, rho), (b, sb, rho));
                let old_k = rho * (sb - sa);
                let d = b - a;
                let l = (d.length_sq() - old_k * old_k)
                    .max(SimScalar::ZERO)
                    .sqrt()
                    .unwrap_or(SimScalar::ZERO);
                let direction = (d * l + perp(d) * old_k).normalize_or_zero();
                let normal = perp(direction);
                assert_eq!(uniform.direction, direction);
                assert_eq!(uniform.from, a + normal * (rho * sa));
                assert_eq!(uniform.to, b + normal * (rho * sb));
            }
        }
    }

    // ---- Cycle closure (plan `2026-12-16-refine-cycle-closure` P-5) ----

    /// The mesh vertex at the lattice point `(qx, qy)`, in quarter cells.
    fn vertex_at(mesh: &NavMesh, (qx, qy): (i32, i32)) -> u32 {
        let at = LatticePoint::new(qx, qy);
        u32::try_from(
            mesh.vertices()
                .iter()
                .position(|&w| w == at)
                .expect("invariant: the lattice point is a mesh vertex"),
        )
        .expect("invariant: a vertex index fits u32")
    }

    /// B-286's radius, raw 3,147,011,907 (0.7327 world units).
    fn b286_radius() -> SimScalar {
        SimScalar::from_raw(3_147_011_907)
    }

    /// A chamfered box contour of `size` cells, half extent `half` and chamfer `chamfer` in
    /// quarter cells.
    fn chamfered(size: u8, half: u16, chamfer: u16) -> crate::footprint::StructureFootprint {
        crate::footprint::StructureFootprint {
            width: size,
            height: size,
            shape: sim_types::FootprintShape::Box {
                half_width_q: half,
                half_height_q: half,
                chamfer_q: chamfer,
            },
        }
    }

    /// The wedged-wall sweep's 3 × 3 chamfered box alone (plan `2026-12-03-tastar-legal-retry-cap`
    /// A3-3's first box: cell (10, 10), half extent 1.5 cells, chamfer 0.75) on a 24 × 24 map.
    fn sweep_box_map() -> crate::grid::GameMap {
        use crate::grid::{CliffLevel, GameMap, MapCell};
        let mut map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a 24 × 24 map builds");
        map.place_structure(sim_types::EntityId(1), (10, 10), chamfered(3, 6, 3))
            .expect("invariant: the box fits the empty map");
        map
    }

    /// A request from `start` to `goal` for a disc of `radius` that knows every structure.
    fn known_request(
        start: SimVec2,
        goal: SimVec2,
        radius: SimScalar,
    ) -> crate::pathfinding::PathRequestWithVision<'static> {
        crate::pathfinding::PathRequestWithVision {
            start,
            goal,
            radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: None,
            class: crate::TerrainClass::GROUND,
        }
    }

    /// The channel the search returns for `request`, and the vertices of its start and goal
    /// triangles (the `extra` of the search's pulls).
    fn channel_of(
        mesh: &NavMesh,
        map: &crate::grid::GameMap,
        request: &crate::pathfinding::PathRequestWithVision<'_>,
    ) -> (Vec<(u32, u32)>, Vec<u32>) {
        use crate::navmesh::search::{find_route, MeshSearch};
        let mut search = MeshSearch::default();
        find_route(mesh, &mut search, map, request).expect("invariant: a route exists");
        let ends = [request.start, request.goal]
            .map(|p| mesh.triangle_vertices(mesh.locate(p).expect("invariant: on the mesh")));
        (search.channel().to_vec(), [ends[0], ends[1]].concat())
    }

    /// What [`lemma_s_pull`] returns: the map, its mesh, the request's ends, the channel with its
    /// `extra`, and the two wall vertices `u` and `w` as left anchors.
    type LemmaSPull = (
        crate::grid::GameMap,
        NavMesh,
        (SimVec2, SimVec2),
        (Vec<(u32, u32)>, Vec<u32>),
        [Anchor; 2],
    );

    /// The pull of Lemma S (plan `2026-12-03-tastar-legal-retry-cap` evidence §17.3, branch
    /// `tastar-c`): (13.20, 10.80) → (20.5, 20.5) at B-286's radius on [`sweep_box_map`], a
    /// wedged start inside the circles of the east face's mid-wall vertex `u` = (13, 11) and
    /// chamfer corner `w` = (13, 10.75). Returns the map, the mesh, the request's ends, the
    /// channel, its `extra`, and `u` and `w` as left anchors.
    fn lemma_s_pull() -> LemmaSPull {
        let map = sweep_box_map();
        let mesh = NavMesh::build(&map).expect("invariant: a valid map builds a mesh");
        let start = SimVec2::new(SimScalar::from_num(13.0 + 0.2), SimScalar::from_num(10.8));
        let goal = SimVec2::new(SimScalar::from_num(20.5), SimScalar::from_num(20.5));
        let channel = channel_of(&mesh, &map, &known_request(start, goal, b286_radius()));
        let u = Anchor::Vertex(vertex_at(&mesh, (52, 44)), Side::Left);
        let w = Anchor::Vertex(vertex_at(&mesh, (52, 43)), Side::Left);
        (map, mesh, (start, goal), channel, [u, w])
    }

    /// The zero-room retry's padded radius and emission at B-286's radius, the pull of Lemma S.
    fn zero_room_kind() -> (SimScalar, Emission) {
        let radius = b286_radius();
        (radius + ZERO_ROOM_SLACK, Emission::ZeroRoom { radius })
    }

    /// The items and free vertices of a pull of `portals` with end-triangle vertices `extra`, as
    /// [`radius_funnel`] sets them up for an all-known request (no free portal end, so none is
    /// clamped).
    fn pull_setup(
        mesh: &NavMesh,
        ends: (SimVec2, SimVec2),
        (portals, extra): (&[(u32, u32)], &[u32]),
        (rho, emission): (SimScalar, Emission),
        obstacles: &mut Obstacles<'_, '_>,
    ) -> (Vec<(Anchor, Anchor)>, Vec<u32>) {
        let mut items = Vec::new();
        pull_items(portals, ends, &mut items);
        obstacles.scratch.exempt_all = matches!(emission, Emission::ZeroRoom { .. });
        let mut free = Vec::new();
        let mut judged = Vec::new();
        pull_free_vertices(
            mesh,
            (portals, extra),
            (rho, obstacles.access),
            (&mut free, &mut judged),
        );
        assert!(free.is_empty(), "the request knows every structure");
        (items, free)
    }

    /// P-5 (a), Corollary C2: a period-2 cycle (a list, its insertion, and the drop of what it
    /// inserted) has one well-turned list, so closure keeps the list before the insertion and bars
    /// the inserted vertex there, which is G1's outcome. Lemma S's channel pulled shrunk at the
    /// full margin cycles this way; the pull closes such cycles and ends below the bound.
    #[test]
    fn a_period_two_cycle_closes_on_the_list_before_its_insertion() {
        let (map, mesh, ends, (portals, extra), _) = lemma_s_pull();
        let request = known_request(ends.0, ends.1, b286_radius());
        let access = Access::new(&mesh, &map, &request);
        let (mut segment, mut scratch) = (SegmentScratch::default(), FunnelScratch::default());
        let mut obstacles = Obstacles {
            access: &access,
            segment: &mut segment,
            scratch: &mut scratch,
        };
        let rho = b286_radius() + CORNER_SAFETY_MARGIN;
        let emission = Emission::Inscribed { dip: ARC_CHORD_DIP };
        let route = radius_funnel(
            &mesh,
            ends,
            &portals,
            &extra,
            (rho, emission, PullStrategy::Shrunk),
            &mut obstacles,
        );
        assert_eq!(route.waypoints.last(), Some(&ends.1));
        assert_eq!(obstacles.scratch.bound_hits, 0);
        let single: Vec<&ClosedCycle> = obstacles
            .scratch
            .closed
            .iter()
            .filter(|cycle| cycle.lists.len() == 1)
            .collect();
        assert!(!single.is_empty(), "{:?}", obstacles.scratch.closed);
        for cycle in single {
            assert_eq!(cycle.kept, cycle.lists[0], "{cycle:?}");
            assert!(
                !cycle
                    .kept
                    .iter()
                    .any(|a| matches!(*a, Anchor::Vertex(v, _) if v == cycle.barred)),
                "the kept list holds the barred vertex: {cycle:?}"
            );
        }
    }

    /// P-5 (b), Lemma S: the wedged zero-room pull of [`lemma_s_pull`] cycles through lists that
    /// round `u` and `w`, and closure ends it on `[S, G]`, the straight segment, below the bound.
    #[test]
    fn a_wedged_start_inside_two_wall_circles_closes_on_the_straight_leg() {
        let (map, mesh, ends, (portals, extra), _) = lemma_s_pull();
        let request = known_request(ends.0, ends.1, b286_radius());
        let access = Access::new(&mesh, &map, &request);
        let (mut segment, mut scratch) = (SegmentScratch::default(), FunnelScratch::default());
        let mut obstacles = Obstacles {
            access: &access,
            segment: &mut segment,
            scratch: &mut scratch,
        };
        let (rho, emission) = zero_room_kind();
        let route = radius_funnel(
            &mesh,
            ends,
            &portals,
            &extra,
            (rho, emission, PullStrategy::Shrunk),
            &mut obstacles,
        );
        let (s, g) = (Anchor::Point(ends.0), Anchor::Point(ends.1));
        assert_eq!(route.anchors, [s, g]);
        assert_eq!(obstacles.scratch.bound_hits, 0);
        assert!(obstacles.scratch.closures > 0, "the pull did not cycle");
    }

    /// P-5 (c), entry independence: the zero-room refinement of Lemma S started at each list of
    /// its cycle (`[S, G]`, `[S, u, G]`, `[S, u, w, G]`, `[S, w, G]`) closes its first cycle on the
    /// same `A*`, since the selection's key is a function of the list alone, and ends on the same
    /// list below the bound.
    #[test]
    fn a_cycle_closes_on_the_same_list_from_every_entry() {
        let (map, mesh, ends, (portals, extra), [u, w]) = lemma_s_pull();
        let request = known_request(ends.0, ends.1, b286_radius());
        let access = Access::new(&mesh, &map, &request);
        let (rho, emission) = zero_room_kind();
        let (s, g) = (Anchor::Point(ends.0), Anchor::Point(ends.1));
        let mut outcomes = Vec::new();
        for list in [vec![s, g], vec![s, u, g], vec![s, u, w, g], vec![s, w, g]] {
            let (mut segment, mut scratch) = (SegmentScratch::default(), FunnelScratch::default());
            let mut obstacles = Obstacles {
                access: &access,
                segment: &mut segment,
                scratch: &mut scratch,
            };
            let (items, free) = pull_setup(
                &mesh,
                ends,
                (&portals, &extra),
                (rho, emission),
                &mut obstacles,
            );
            let pulled = refine(
                &mesh,
                (&items, &extra),
                list.clone(),
                (rho, PullStrategy::Shrunk, emission),
                &free,
                &mut obstacles,
            );
            assert_eq!(obstacles.scratch.bound_hits, 0, "from {list:?}");
            let first = obstacles
                .scratch
                .closed
                .first()
                .expect("the trajectory from every list of the cycle closes it");
            outcomes.push((first.kept.clone(), pulled));
        }
        assert!(
            outcomes.windows(2).all(|pair| pair[0] == pair[1]),
            "{outcomes:?}"
        );
    }

    /// P-5 (d): plan `2026-12-03-tastar-legal-retry-cap` S-D3's corner pocket, alone. The 3 × 3
    /// boxes at cells (5, 54) and (5, 57) and the 2 × 2 box at (8, 57) of the all-known flush
    /// corpus's layout 1641 make a corner at (8, 57), and the start (8.5, 56.5) lies inside the
    /// circles of wall vertices of both walls at r 0.875. The pull, which the whole-pull bound cut
    /// in a new epoch on that plan's WP-D1, closes its cycles and ends below the per-epoch bound
    /// on every pull of the route.
    #[test]
    fn a_corner_pocket_start_converges_below_the_per_epoch_bound() {
        use crate::grid::{CliffLevel, GameMap, MapCell};
        use crate::navmesh::search::{find_route, MeshSearch};
        let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a 64 × 64 map builds");
        for (id, cell, size, half, chamfer) in [
            (1, (5, 54), 3, 6, 3),
            (2, (5, 57), 3, 6, 3),
            (3, (8, 57), 2, 4, 2),
        ] {
            map.place_structure(
                sim_types::EntityId(id),
                cell,
                chamfered(size, half, chamfer),
            )
            .expect("invariant: the pocket's boxes fit the empty map");
        }
        let mesh = NavMesh::build(&map).expect("invariant: a valid map builds a mesh");
        let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let request = known_request(at(8.5, 56.5), at(11.5, 44.5), SimScalar::from_num(0.875));
        let mut search = MeshSearch::default();
        let route = find_route(&mesh, &mut search, &map, &request).expect("a route exists");
        let scratch = search.funnel_scratch();
        assert!(scratch.closures > 0, "the pocket's pulls closed no cycle");
        assert_eq!(scratch.bound_hits, 0, "a pull ended at the per-epoch bound");
        assert!(!route.fallback, "{route:?}");
    }

    /// `refine` as it was before cycle closure (`main` `1274885e`): the deepest violation of the
    /// first violated leg is always inserted, up to the round bound over the whole pull. Returns
    /// the list and whether the pull converged below the bound.
    fn refine_before_closure(
        mesh: &NavMesh,
        (items, extra): (&[(Anchor, Anchor)], &[u32]),
        mut anchors: Vec<Anchor>,
        rho: SimScalar,
        free: &[u32],
        obstacles: &mut Obstacles<'_, '_>,
    ) -> (Vec<Anchor>, bool) {
        let strategy = PullStrategy::Shrunk;
        obstacles.scratch.outside.clear();
        let mut round = 0;
        while round < 4 * (items.len() + obstacles.scratch.outside.len()) + 8 {
            round += 1;
            if let Some(j) = implied_pass(mesh, &anchors, rho, free) {
                anchors.remove(j);
                continue;
            }
            if let Some(j) = (1..anchors.len().saturating_sub(1)).find(|&j| {
                !turns_with_side(mesh, &anchors, j, (Radii::Uniform(rho), strategy), free)
            }) {
                anchors.remove(j);
                continue;
            }
            let Some((j, (vertex, outside))) =
                first_violation(mesh, (items, extra), &anchors, rho, (free, &[]), obstacles)
            else {
                return (anchors, true);
            };
            if let (true, Anchor::Vertex(v, _)) = (outside, vertex) {
                let known = &mut obstacles.scratch.outside;
                if let Err(at) = known.binary_search(&v) {
                    known.insert(at, v);
                }
            }
            anchors.insert(j + 1, vertex);
        }
        (anchors, false)
    }

    /// P-5 (e), Theorem C1: a pull whose refinement converged before closure existed is refined
    /// bit-identically with it, and closes no cycle. Starts round the sweep's box to goals beyond
    /// it, some rounding its corners, under both emissions, each refined from the straight list
    /// `[S, G]`; a pull that cycles before closure existed is outside the theorem and skipped.
    #[test]
    fn a_converging_pull_is_refined_as_before_closure() {
        let map = sweep_box_map();
        let mesh = NavMesh::build(&map).expect("invariant: a valid map builds a mesh");
        let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let (mut compared, mut rounded) = (0, 0);
        for (start, goal) in [
            (at(15.5, 11.5), at(5.5, 11.5)),
            (at(11.5, 15.5), at(11.5, 5.5)),
            (at(8.5, 8.5), at(15.5, 15.5)),
            (at(15.5, 8.5), at(8.5, 15.5)),
            (at(20.5, 2.5), at(2.5, 20.5)),
        ] {
            let request = known_request(start, goal, b286_radius());
            let (portals, extra) = channel_of(&mesh, &map, &request);
            let access = Access::new(&mesh, &map, &request);
            for (rho, emission) in [
                (
                    b286_radius() + CORNER_SAFETY_MARGIN,
                    Emission::Inscribed { dip: ARC_CHORD_DIP },
                ),
                zero_room_kind(),
            ] {
                let mut pulls = Vec::new();
                for closure in [false, true] {
                    if pulls.len() < usize::from(closure) {
                        break;
                    }
                    let mut segment = SegmentScratch::default();
                    let mut scratch = FunnelScratch::default();
                    let mut obstacles = Obstacles {
                        access: &access,
                        segment: &mut segment,
                        scratch: &mut scratch,
                    };
                    let (items, free) = pull_setup(
                        &mesh,
                        (start, goal),
                        (&portals, &extra),
                        (rho, emission),
                        &mut obstacles,
                    );
                    let path = vec![Anchor::Point(start), Anchor::Point(goal)];
                    let both = (&items[..], &extra[..]);
                    if closure {
                        let kind = (rho, PullStrategy::Shrunk, emission);
                        pulls.push(refine(&mesh, both, path, kind, &free, &mut obstacles));
                        assert_eq!(obstacles.scratch.closures, 0, "{start:?} -> {goal:?}");
                        assert_eq!(obstacles.scratch.bound_hits, 0, "{start:?} -> {goal:?}");
                    } else {
                        let (pulled, converged) =
                            refine_before_closure(&mesh, both, path, rho, &free, &mut obstacles);
                        if converged {
                            pulls.push(pulled);
                        }
                    }
                }
                if let [before, after] = &pulls[..] {
                    assert_eq!(before, after, "{start:?} -> {goal:?}");
                    compared += 1;
                    rounded += usize::from(after.len() > 2);
                }
            }
        }
        assert!(compared >= 6, "only {compared} converging pulls compared");
        assert!(rounded > 0, "no pull rounds a vertex");
    }

    /// D-1's bars apply only at their exact list: the barred vertex is a candidate again when one
    /// anchor of the list changes or the list grows; another vertex is never barred; and a closure
    /// empties the epoch's history.
    #[test]
    fn a_bar_matches_only_its_exact_list() {
        let at = |x: i32, y: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let list = [
            Anchor::Point(at(1, 1)),
            Anchor::Vertex(3, Side::Left),
            Anchor::Vertex(7, Side::Right),
            Anchor::Point(at(9, 9)),
        ];
        let mut cycles = Cycles::default();
        cycles.record(&list[..2], 4);
        cycles.record(&list, 5);
        assert_eq!(cycles.entry_of(&list), Some(1));
        cycles.bar_and_restart(1);
        assert!(cycles.entries.is_empty() && cycles.history.is_empty());
        assert_eq!(cycles.entry_of(&list), None);
        let mut barred = Vec::new();
        cycles.barred_at(&list, &mut barred);
        assert_eq!(barred, [5]);
        for k in 0..list.len() {
            let mut changed = list;
            changed[k] = match list[k] {
                Anchor::Point(p) => Anchor::Point(p + at(0, 1)),
                Anchor::Vertex(v, side) => Anchor::Vertex(v + 10, side),
                Anchor::Pass(p, side) => Anchor::Pass(p, side),
            };
            cycles.barred_at(&changed, &mut barred);
            assert_eq!(barred, Vec::<u32>::new(), "anchor {k} changed");
        }
        let mut longer = list.to_vec();
        longer.insert(2, Anchor::Vertex(8, Side::Left));
        cycles.barred_at(&longer, &mut barred);
        assert_eq!(barred, Vec::<u32>::new());
    }

    /// Key 3 of the selection (D-1): a point before a clamped point before a vertex; points by
    /// raw `(x, y)`; clamped points by raw `(x, y)` then side; vertices by index then side, with
    /// `Left` before `Right`; lists anchor by anchor, a prefix first.
    #[test]
    fn the_canonical_order_ranks_points_then_clamped_points_then_vertices() {
        use std::cmp::Ordering::{Greater, Less};
        let at = |x: i32, y: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let ordered = [
            Anchor::Point(at(1, 5)),
            Anchor::Point(at(2, 0)),
            Anchor::Point(at(2, 1)),
            Anchor::Pass(at(0, 0), Side::Right),
            Anchor::Pass(at(1, 0), Side::Left),
            Anchor::Pass(at(1, 0), Side::Right),
            Anchor::Vertex(0, Side::Right),
            Anchor::Vertex(1, Side::Left),
            Anchor::Vertex(1, Side::Right),
        ];
        for (i, &a) in ordered.iter().enumerate() {
            for (k, &b) in ordered.iter().enumerate() {
                assert_eq!(anchor_order(a, b), i.cmp(&k), "{a:?} against {b:?}");
            }
        }
        let p = Anchor::Point(at(0, 0));
        let left = [p, Anchor::Vertex(1, Side::Left), p];
        let right = [p, Anchor::Vertex(1, Side::Right), p];
        assert_eq!(canonical_order(&left, &right), Less);
        assert_eq!(canonical_order(&right, &left), Greater);
        assert_eq!(canonical_order(&left[..2], &left), Less);
    }
}
