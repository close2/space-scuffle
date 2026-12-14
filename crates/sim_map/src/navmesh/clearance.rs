//! The clearance funnel of a search node (plan `2026-12-14-partial-knowledge-navigation` D-1):
//! Kallmann's funnel for a disc (K10) through the node's channel, start first.
//!
//! # Responsibility
//! Holds, for one channel of triangle A* (TA*, `search.rs`), the shortest path of a disc of radius
//! `ρ = r + CORNER_SAFETY_MARGIN` through the channel's portals, cut where it meets its last
//! circle (the apex), and the two sides of the funnel beyond it. A portal end that bounds the
//! request is a circle of radius `ρ` passed on its side (left ends counter-clockwise, right ends
//! clockwise); a free end (no edge at it blocks the request) is a point; a clampable end (a free
//! vertex the radius funnel may clamp outwards) is left out, as the point funnel leaves it out.
//!
//! # How it fits
//! Every search node carries one beside its point funnel, and a child advances its parent's by its
//! one entry portal, re-reading the portals since the apex from its ancestors when the apex moves
//! (as `MeshSearch::child_funnel` does for the point funnel). The search's dominance rule (D-2)
//! compares two arrivals at one (triangle, entry edge) state through their apex, their length `L`
//! to the apex circle and the direction in which they meet it. The funnel is not part of the
//! search's lower bound: `f` is the point funnel's.
//!
//! # Invariants
//! - The funnel equals the one recomputed from the start through the node's portals (P-2 of the
//!   plan, `the_clearance_funnel_is_incremental` in `search.rs`).
//! - Tangents are those of the radius funnel (`funnel::clearance_tangent`, the closed form of
//!   `tangent_between` with one radius), so the model and a pull of the same channel use one
//!   geometry. A tangent that does not exist (two circles on opposite sides closer than `2ρ`, or a
//!   point inside a circle) marks the funnel *pinched*; a pinched funnel stays pinched in every
//!   descendant, and the search never compares it.
//! - Everything is fixed point: lengths in world units (`SimScalar`), directions as unit
//!   `SimVec2`s, the arc on the apex circle through `SimAngle::atan2` in binary angle units
//!   (65,536 per turn; error at most half a unit, evidence §1.2 V-1).

use sim_types::{SimAngle, SimScalar, SimVec2};

use super::cdt::NONE;
use super::funnel::clearance_tangent;
use super::search::BoundPortal;

/// A turn on the apex circle within this many binary angle units of a whole turn is a turn of
/// zero, read through rounding.
///
/// Derived, not tuned: a path meets its apex circle and leaves it turning in the circle's sense
/// only, so a true turn lies in `[0, 2π)`. Each `SimAngle::atan2` reading is within half a unit of
/// the exact angle of its quantised inputs (evidence §1.2 V-1), and a turn is read from the cross
/// and dot products of two rounded unit directions, so a zero turn can read as up to one unit
/// below a whole turn. Two units cover that with one to spare for the directions' own rounding.
const ARC_WRAP_UNITS: u16 = 2;

/// Binary angle units in a whole turn.
const UNITS_PER_TURN: i32 = 1 << 16;

/// A circle of the clearance funnel: the start, or a portal end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Circle {
    /// The centre, in world units.
    pub(super) centre: SimVec2,
    /// The mesh vertex at the centre, or [`NONE`] for the start.
    pub(super) vertex: u32,
    /// The offset sign of the radius funnel (`funnel::sigma`): `-1` for a left end (passed
    /// counter-clockwise), `1` for a right end (clockwise), `0` for a point (the start, or a free
    /// end), whose radius is zero.
    pub(super) sigma: i32,
}

impl Circle {
    /// The start as a point.
    fn start(start: SimVec2) -> Self {
        Self {
            centre: start,
            vertex: NONE,
            sigma: 0,
        }
    }
}

/// Which end of a portal a step narrows by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Left,
    Right,
}

/// The apex of a clearance funnel as the dominance signature reads it (D-2).
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "latent: the dominance rule of plan 2026-12-14-partial-knowledge-navigation WP3 \
                  reads it; WP2 builds and tests the funnel alone"
    )
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Apex {
    /// The funnel has not bent: its path is a straight leg from the start.
    Start,
    /// The funnel's last circle: a mesh vertex and its offset sign (0 for a free vertex).
    Vertex(u32, i32),
}

/// The clearance funnel of a node (D-1): the disc's shortest path from the start through the
/// node's channel up to where it meets its apex circle, and the funnel's two sides beyond it.
/// Depths count portals from the start (the start is depth 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ClearanceFunnel {
    /// The last circle the path rounds (the start until the path bends).
    pub(super) apex: Circle,
    /// Depth of the portal whose end is the apex.
    pub(super) apex_depth: u32,
    /// The unit direction in which the path meets the apex circle (zero for the start).
    pub(super) arrival: SimVec2,
    /// `L`: the length, in world units, of the path from the start to where it meets the apex
    /// circle.
    pub(super) length: SimScalar,
    /// The circle bounding the left side, and the depth of its portal.
    pub(super) left: Circle,
    pub(super) left_depth: u32,
    /// The unit direction of the tangent from the apex circle to the left side's circle (zero
    /// while the side is the apex).
    // PERFORMANCE RATIONALE:
    // Why: Every portal end is compared with both sides' tangents, and a tangent costs a square
    //      root and a normalisation; recomputing the sides' made a child cost up to three.
    // What: Each side keeps the direction computed when it was set; it depends only on the apex
    //      and the side's circle, which are unchanged until one of them moves.
    // Trade-off: Two directions (32 bytes) more per funnel, so per node.
    pub(super) left_direction: SimVec2,
    /// The circle bounding the right side, and the depth of its portal.
    pub(super) right: Circle,
    pub(super) right_depth: u32,
    /// The unit direction of the tangent from the apex circle to the right side's circle.
    pub(super) right_direction: SimVec2,
    /// Interned id of the channel since the apex: the triangles from the one entered through the
    /// apex's portal to the node's own (`MeshSearch`'s apex trie; set by the search).
    pub(super) since_apex: u32,
    /// Whether a tangent the funnel needed did not exist, here or in an ancestor.
    pub(super) pinched: bool,
}

impl ClearanceFunnel {
    /// The funnel of the start node: apex and both sides at `start`.
    pub(super) fn at(start: SimVec2) -> Self {
        let start = Circle::start(start);
        Self {
            apex: start,
            apex_depth: 0,
            arrival: SimVec2::ZERO,
            length: SimScalar::ZERO,
            left: start,
            left_depth: 0,
            left_direction: SimVec2::ZERO,
            right: start,
            right_depth: 0,
            right_direction: SimVec2::ZERO,
            since_apex: 0,
            pinched: false,
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "latent: the dominance rule of plan 2026-12-14-partial-knowledge-navigation \
                      WP3 reads it; WP2 builds and tests the funnel alone"
        )
    )]
    /// The apex as the dominance signature reads it.
    pub(super) fn apex_key(&self) -> Apex {
        if self.apex.vertex == NONE {
            Apex::Start
        } else {
            Apex::Vertex(self.apex.vertex, self.apex.sigma)
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "latent: the dominance rule of plan 2026-12-14-partial-knowledge-navigation \
                      WP3 reads it; WP2 builds and tests the funnel alone"
        )
    )]
    /// Whether the funnel is covered at `depth`, its node's depth (D-1): both sides are bounded by
    /// the ends of the node's entry portal, beyond the apex, so every point of the entry edge is
    /// reached by one tangent from the apex circle inside the funnel.
    pub(super) fn covered(&self, depth: u32) -> bool {
        self.apex_depth < depth && self.left_depth == depth && self.right_depth == depth
    }

    /// The tangent from the apex circle to `to`: its unit direction, where it leaves the apex
    /// circle and where it touches `to`'s. Marks the funnel pinched when it does not exist.
    fn tangent_to(&mut self, to: Circle, rho: SimScalar) -> (SimVec2, SimVec2, SimVec2) {
        let (direction, from, touch, exists) = clearance_tangent(
            (self.apex.centre, self.apex.sigma),
            (to.centre, to.sigma),
            rho,
        );
        self.pinched |= !exists;
        (direction, from, touch)
    }

    /// The arc, in world units, that the path runs on the apex circle from where it arrives to
    /// where it leaves in `departure`: `ρ` times the turn in the apex's sense, zero for a point.
    fn arc_to(&self, departure: SimVec2, rho: SimScalar) -> SimScalar {
        if self.apex.sigma == 0 {
            return SimScalar::ZERO;
        }
        let (cross, dot) = (
            self.arrival.cross_2d(departure),
            self.arrival.dot(departure),
        );
        // A left end is rounded counter-clockwise, a right end clockwise.
        let turn = if self.apex.sigma < 0 {
            SimAngle::atan2(cross, dot)
        } else {
            SimAngle::atan2(-cross, dot)
        };
        let units = if turn.0 > u16::MAX - ARC_WRAP_UNITS {
            0
        } else {
            i32::from(turn.0)
        };
        rho * (SimScalar::TWO_PI * units / UNITS_PER_TURN)
    }

    /// Moves the apex to the side circle `to` at `depth`: the path runs on the old apex circle to
    /// the tangent's departure, along the tangent, and meets `to` in the tangent's direction.
    fn bend(&mut self, to: Circle, depth: u32, rho: SimScalar) {
        let (direction, from, touch) = self.tangent_to(to, rho);
        self.length += self.arc_to(direction, rho) + from.distance(touch);
        self.arrival = direction;
        self.apex = to;
        self.apex_depth = depth;
        (self.left, self.left_depth, self.left_direction) = (to, depth, SimVec2::ZERO);
        (self.right, self.right_depth, self.right_direction) = (to, depth, SimVec2::ZERO);
    }

    /// Narrows the side of `end` by the portal end `circle` at `depth` (the simple stupid funnel's
    /// step, Mononen, on tangent directions instead of point directions). Returns false when the
    /// end crosses the other side, after moving the apex to that side's circle.
    ///
    /// A right end narrows when its tangent lies counter-clockwise of the right side's (cross
    /// product at least zero), a left end when it lies clockwise of the left side's; it crosses
    /// when it lies strictly beyond the other side's. As in the point funnel, the tests are
    /// inclusive, and a side at the apex always narrows and never crosses. An end that is the apex
    /// itself or the side's own circle (consecutive portals sharing a vertex) narrows without a
    /// tangent, so a fan of portals round one vertex never asks for the tangent from a circle to
    /// itself.
    fn narrow(&mut self, end: End, circle: Circle, depth: u32, rho: SimScalar) -> bool {
        let (this, this_direction, other, other_direction, other_depth) = match end {
            End::Left => (
                self.left,
                self.left_direction,
                self.right,
                self.right_direction,
                self.right_depth,
            ),
            End::Right => (
                self.right,
                self.right_direction,
                self.left,
                self.left_direction,
                self.left_depth,
            ),
        };
        let sense = match end {
            End::Left => -SimScalar::ONE,
            End::Right => SimScalar::ONE,
        };
        let set = |funnel: &mut Self, direction: SimVec2| match end {
            End::Left => {
                (funnel.left, funnel.left_depth, funnel.left_direction) =
                    (circle, depth, direction);
            }
            End::Right => {
                (funnel.right, funnel.right_depth, funnel.right_direction) =
                    (circle, depth, direction);
            }
        };
        if circle == self.apex {
            set(self, SimVec2::ZERO);
            return true;
        }
        if circle == this {
            set(self, this_direction);
            return true;
        }
        let to_end = self.tangent_to(circle, rho).0;
        if this != self.apex {
            if this_direction.cross_2d(to_end) * sense < SimScalar::ZERO {
                return true;
            }
            if other != self.apex && other_direction.cross_2d(to_end) * sense > SimScalar::ZERO {
                self.bend(other, other_depth, rho);
                return false;
            }
        }
        set(self, to_end);
        true
    }

    /// Advances the funnel through `portals`, the first of which is at depth `first`, for circles
    /// of radius `rho`.
    ///
    /// A portal end that bounds narrows its side when its tangent from the apex circle lies
    /// inside the funnel; when it crosses the other side, the apex moves to that side and the
    /// portals after it are taken again. Returns false when the apex moved to a side set before
    /// `portals`: the state then holds the new apex, and the caller advances it again through
    /// every portal after the apex (as `PointFunnel::advance`).
    pub(super) fn advance(&mut self, portals: &[BoundPortal], first: u32, rho: SimScalar) -> bool {
        let mut i = 0;
        while let Some(portal) = portals.get(i) {
            let depth = first + u32::try_from(i).unwrap_or(u32::MAX - first);
            let mut bent = false;
            for end in [End::Right, End::Left] {
                let Some(circle) = portal_circle(portal, end) else {
                    continue;
                };
                if !self.narrow(end, circle, depth, rho) {
                    bent = true;
                    break;
                }
            }
            if bent {
                let Some(next) = self.apex_depth.checked_sub(first) else {
                    return false;
                };
                i = next as usize + 1;
                continue;
            }
            i += 1;
        }
        true
    }
}

/// The circle of a portal's `end`, or `None` for a clampable end, which the funnel leaves out.
fn portal_circle(portal: &BoundPortal, end: End) -> Option<Circle> {
    let (centre, vertex, bounds, sigma) = match end {
        End::Left => (
            portal.left,
            portal.left_vertex,
            portal.left_bounds,
            portal.left_sigma,
        ),
        End::Right => (
            portal.right,
            portal.right_vertex,
            portal.right_bounds,
            portal.right_sigma,
        ),
    };
    bounds.then_some(Circle {
        centre,
        vertex,
        sigma,
    })
}
