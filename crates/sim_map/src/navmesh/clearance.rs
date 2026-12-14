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
//! The module also owns the dominance table ([`Fronts`]): per (triangle, entry edge) state and lane
//! word, the arrivals expanded (which the search's ceiling bounds, D-3) and, per [`Signature`], the
//! front of arrivals no other expanded arrival is no worse than (D-2).
//!
//! # Invariants
//! - The funnel equals the one recomputed from the start through the node's portals (P-2 of the
//!   plan, `the_clearance_funnel_is_incremental` in `search.rs`).
//! - Tangents are those of the radius funnel (`funnel::clearance_tangent`, the closed form of
//!   `tangent_between` with one radius), so the model and a pull of the same channel use one
//!   geometry. A tangent that does not exist (two circles on opposite sides closer than `2ρ`, or a
//!   point inside a circle) marks the funnel *pinched*; a pinched funnel stays pinched in every
//!   descendant, and the search never compares it.
//! - A funnel that left out a clampable end, at its node's portal or an ancestor's, is *relaxed*
//!   (Amendment 2 part 2 of the plan), and stays relaxed in every descendant. Its length is then
//!   only a lower bound on the channel's clearance length with the clamp, so the search lets a
//!   relaxed arrival be dominated but never puts it on a front.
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
    /// Whether the funnel left out a clampable portal end (one the radius funnel may clamp
    /// outwards), here or in an ancestor (Amendment 2 part 2): its model then omits a feature of
    /// the pull, and it never dominates.
    pub(super) relaxed: bool,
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
            relaxed: false,
        }
    }

    /// The apex as the dominance signature reads it.
    pub(super) fn apex_key(&self) -> Apex {
        if self.apex.vertex == NONE {
            Apex::Start
        } else {
            Apex::Vertex(self.apex.vertex, self.apex.sigma)
        }
    }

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
    /// of radius `rho`. A portal with a clampable end marks the funnel relaxed, whichever of its
    /// ends the step reaches.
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
            self.relaxed |= !(portal.left_bounds && portal.right_bounds);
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

impl ClearanceFunnel {
    /// The length of the funnel's path to `goal`, a point inside the funnel (a channel's last
    /// portal at the goal already advanced): `L`, the arc on the apex circle and the tangent to
    /// the goal; `None` when the funnel is pinched. P-1's model length of a channel.
    #[cfg(test)]
    pub(super) fn length_to(&mut self, goal: SimVec2, rho: SimScalar) -> Option<SimScalar> {
        if self.apex.sigma == 0 && self.apex.centre == goal {
            return (!self.pinched).then_some(self.length);
        }
        let point = Circle {
            centre: goal,
            vertex: NONE,
            sigma: 0,
        };
        let (direction, from, touch) = self.tangent_to(point, rho);
        let total = self.length + self.arc_to(direction, rho) + from.distance(touch);
        (!self.pinched).then_some(total)
    }
}

/// The `since_apex` of a covered node's [`Signature`]: a covered arrival is compared with every
/// arrival at its state through the same apex, whatever its channel since the apex (D-2).
const COVERED: u32 = u32::MAX;

/// What two arrivals at one (triangle, entry edge) state must share to be compared (D-2): the
/// apex, and the channel since the apex unless the arrival is covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Signature {
    /// The apex of the arrival's clearance funnel.
    apex: Apex,
    /// The interned channel since the apex, or [`COVERED`].
    since_apex: u32,
}

impl ClearanceFunnel {
    /// The funnel's dominance signature at `depth`, its node's depth, or `None` for a pinched
    /// funnel, which is never compared (D-2). The start node is never compared either; the search
    /// asks only for nodes with a parent.
    pub(super) fn signature(&self, depth: u32) -> Option<Signature> {
        if self.pinched {
            return None;
        }
        let since_apex = if self.covered(depth) {
            COVERED
        } else {
            self.since_apex
        };
        Some(Signature {
            apex: self.apex_key(),
            since_apex,
        })
    }
}

/// An arrival on a front: `L` and the direction in which the path meets the apex circle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Arrival {
    /// `L`, in world units.
    pub(super) length: SimScalar,
    /// The unit arrival direction (zero for the start apex).
    pub(super) arrival: SimVec2,
}

/// Whether arrival `first` is no worse than arrival `second` through `apex` for circles of radius
/// `rho` (D-2): through the start always (both paths are the straight leg); through a point apex
/// (a free vertex) when `L₁ ≤ L₂`; through a circle when the turn `α` from `a₁` to `a₂`, in
/// `(−π, π]` and in the apex side's turning sense, is at least zero and
/// `L₁ + ρ·α + pad ≤ L₂`, with `pad = ρ · 2π / 65,536`, one binary angle unit of arc (evidence §1.3,
/// V-1: an angle read through `SimAngle::atan2` is within half a unit of the exact one).
fn no_worse(apex: Apex, first: Arrival, second: Arrival, rho: SimScalar) -> bool {
    let sigma = match apex {
        Apex::Start => return true,
        Apex::Vertex(_, 0) => return first.length <= second.length,
        Apex::Vertex(_, sigma) => sigma,
    };
    let (cross, dot) = (
        first.arrival.cross_2d(second.arrival),
        first.arrival.dot(second.arrival),
    );
    // A left end (σ = −1) is rounded counter-clockwise, a right end clockwise.
    let turn = if sigma < 0 {
        SimAngle::atan2(cross, dot)
    } else {
        SimAngle::atan2(-cross, dot)
    };
    let units = i32::from(turn.0);
    let alpha = if units > UNITS_PER_TURN / 2 {
        units - UNITS_PER_TURN
    } else {
        units
    };
    if alpha < 0 {
        return false;
    }
    let arc = rho * (SimScalar::TWO_PI * (alpha + 1) / UNITS_PER_TURN);
    first.length.saturating_add(arc) <= second.length
}

/// The expansions of one (triangle, entry edge, lane word) state, and its first front.
#[derive(Debug, Clone, Copy)]
struct Group {
    /// The interned lane word (`WORD_ROOT` for an unrestricted search).
    word: u32,
    /// Arrivals expanded at the state, which the ceiling bounds (D-3).
    expansions: u16,
    /// The state's first front entry, or [`NONE`].
    first_front: u32,
    /// The next group of the same (triangle, entry edge) state, or [`NONE`].
    next: u32,
}

/// The front of one signature at one group.
#[derive(Debug, Clone, Copy)]
struct Front {
    signature: Signature,
    /// The front's first pair, or [`NONE`].
    first_pair: u32,
    /// The group's next front, or [`NONE`].
    next: u32,
}

/// A pair of a front, linked to the next.
#[derive(Debug, Clone, Copy)]
struct Pair {
    arrival: Arrival,
    next: u32,
}

/// The dominance table of a TA* pass (D-2, D-3): per (triangle, entry edge) state and lane word,
/// the arrivals expanded and, per signature, the front of `(L, arrival)` pairs no other expanded
/// pair is no worse than. A lane-restricted search keys its states by word as well (V-3), so
/// channels of different words are never compared; an unrestricted search has one word.
// PERFORMANCE RATIONALE:
// Why: Dominance is asked at every pop, and a dense table of states × words × signatures would be
//      cleared per pass and sized by bounds that are loose (words, apexes).
// What: One head per (triangle, entry edge) state and retained arenas of groups, fronts and pairs,
//      linked lists appended as states are reached; a lookup walks the few entries of one state.
// Trade-off: A short list walk per pop instead of one index, for memory linear in triangles plus
//      expansions and no reallocation in steady state.
#[derive(Debug, Default)]
pub(super) struct Fronts {
    /// Per (triangle, entry edge) state, its first group or [`NONE`].
    heads: Vec<u32>,
    groups: Vec<Group>,
    entries: Vec<Front>,
    pairs: Vec<Pair>,
}

impl Fronts {
    /// Forgets every arrival, for a pass over `states` (triangle, entry edge) states.
    pub(super) fn reset(&mut self, states: usize) {
        self.heads.clear();
        self.heads.resize(states, NONE);
        self.groups.clear();
        self.entries.clear();
        self.pairs.clear();
    }

    /// The group of `state` and `word`, added when it is new.
    pub(super) fn group(&mut self, state: usize, word: u32) -> u32 {
        let mut entry = self.heads[state];
        while entry != NONE {
            let group = self.groups[entry as usize];
            if group.word == word {
                return entry;
            }
            entry = group.next;
        }
        let id = u32::try_from(self.groups.len()).unwrap_or(NONE);
        self.groups.push(Group {
            word,
            expansions: 0,
            first_front: NONE,
            next: self.heads[state],
        });
        self.heads[state] = id;
        id
    }

    /// The arrivals expanded in `group`.
    pub(super) fn expansions(&self, group: u32) -> u16 {
        self.groups[group as usize].expansions
    }

    /// The front of `signature` in `group`, if any.
    fn front(&self, group: u32, signature: Signature) -> Option<u32> {
        let mut entry = self.groups[group as usize].first_front;
        while entry != NONE {
            let front = self.entries[entry as usize];
            if front.signature == signature {
                return Some(entry);
            }
            entry = front.next;
        }
        None
    }

    /// Whether some pair on `signature`'s front in `group` is no worse than `arrival` (D-2).
    pub(super) fn dominated(
        &self,
        group: u32,
        signature: Signature,
        arrival: Arrival,
        rho: SimScalar,
    ) -> bool {
        let Some(front) = self.front(group, signature) else {
            return false;
        };
        let mut entry = self.entries[front as usize].first_pair;
        while entry != NONE {
            let pair = self.pairs[entry as usize];
            if no_worse(signature.apex, pair.arrival, arrival, rho) {
                return true;
            }
            entry = pair.next;
        }
        false
    }

    /// Counts one expansion in `group` and, for a compared arrival (`signature` is `Some`), puts
    /// `arrival` on its front, removing every pair it is no worse than.
    pub(super) fn record(
        &mut self,
        group: u32,
        signature: Option<Signature>,
        arrival: Arrival,
        rho: SimScalar,
    ) {
        let slot = &mut self.groups[group as usize].expansions;
        *slot = slot.saturating_add(1);
        let Some(signature) = signature else {
            return;
        };
        let front = if let Some(front) = self.front(group, signature) {
            front
        } else {
            let id = u32::try_from(self.entries.len()).unwrap_or(NONE);
            self.entries.push(Front {
                signature,
                first_pair: NONE,
                next: self.groups[group as usize].first_front,
            });
            self.groups[group as usize].first_front = id;
            id
        };
        // Unlink every pair the new arrival is no worse than.
        let mut previous = NONE;
        let mut entry = self.entries[front as usize].first_pair;
        while entry != NONE {
            let pair = self.pairs[entry as usize];
            if no_worse(signature.apex, arrival, pair.arrival, rho) {
                if previous == NONE {
                    self.entries[front as usize].first_pair = pair.next;
                } else {
                    self.pairs[previous as usize].next = pair.next;
                }
            } else {
                previous = entry;
            }
            entry = pair.next;
        }
        let id = u32::try_from(self.pairs.len()).unwrap_or(NONE);
        self.pairs.push(Pair {
            arrival,
            next: self.entries[front as usize].first_pair,
        });
        self.entries[front as usize].first_pair = id;
    }

    /// The most expansions any group of the pass counted (P-12's per-state half).
    #[cfg(test)]
    pub(super) fn most_expansions(&self) -> u16 {
        self.groups
            .iter()
            .map(|group| group.expansions)
            .max()
            .unwrap_or(0)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn arrival(length: f64, x: f64, y: f64) -> Arrival {
        Arrival {
            length: SimScalar::from_num(length),
            arrival: SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y)),
        }
    }

    fn signature(apex: Apex) -> Signature {
        Signature {
            apex,
            since_apex: COVERED,
        }
    }

    /// D-2's rule on a circle apex of radius 1 passed clockwise (σ = 1): an arrival heading east
    /// dominates one heading south (a quarter turn clockwise later on the circle) when its `L` is
    /// at least `π/2` plus one unit of arc shorter, and never the other way round; through a point
    /// apex only `L` counts; through the start every later arrival is dominated.
    #[test]
    fn the_rule_charges_the_arc_in_the_apex_sense() {
        let rho = SimScalar::ONE;
        let circle = Apex::Vertex(7, 1);
        let east = arrival(1.0, 1.0, 0.0);
        let south_far = arrival(2.58, 0.0, -1.0);
        let south_near = arrival(2.57, 0.0, -1.0);
        assert!(no_worse(circle, east, south_far, rho));
        assert!(!no_worse(circle, east, south_near, rho), "1 + π/2 > 2.57");
        assert!(
            !no_worse(circle, south_far, east, rho),
            "a turn against the apex sense is negative"
        );
        let counter = Apex::Vertex(7, -1);
        assert!(
            !no_worse(counter, east, south_far, rho),
            "counter-clockwise, south is three quarters on: α < 0 in (−π, π]"
        );
        let point = Apex::Vertex(7, 0);
        assert!(no_worse(point, south_near, south_far, rho));
        assert!(!no_worse(point, south_far, south_near, rho));
        assert!(no_worse(Apex::Start, south_far, east, rho));
    }

    /// The table counts expansions per (state, word), compares only arrivals of one signature,
    /// and keeps a front: a new pair removes the pairs it is no worse than.
    #[test]
    fn fronts_count_per_state_and_word_and_keep_a_front() {
        let rho = SimScalar::ONE;
        let mut fronts = Fronts::default();
        fronts.reset(6);
        let group = fronts.group(4, 0);
        assert_eq!(fronts.group(4, 0), group);
        let other_word = fronts.group(4, 9);
        assert_ne!(other_word, group, "another word has its own group");
        let other_state = fronts.group(5, 0);
        assert_ne!(other_state, group, "another state has its own group");
        let point = signature(Apex::Vertex(3, 0));
        let long = arrival(5.0, 1.0, 0.0);
        let short = arrival(4.0, 1.0, 0.0);
        assert!(!fronts.dominated(group, point, long, rho));
        fronts.record(group, Some(point), long, rho);
        assert!(fronts.dominated(group, point, long, rho));
        assert!(!fronts.dominated(group, point, short, rho));
        assert!(
            !fronts.dominated(other_word, point, long, rho),
            "words are never compared"
        );
        let other_apex = signature(Apex::Vertex(4, 0));
        assert!(!fronts.dominated(group, other_apex, long, rho));
        fronts.record(group, Some(point), short, rho);
        let front = fronts.front(group, point).unwrap_or(NONE);
        let first = fronts.entries[front as usize].first_pair;
        assert_eq!(fronts.pairs[first as usize].arrival, short);
        assert_eq!(
            fronts.pairs[first as usize].next, NONE,
            "the long pair left"
        );
        fronts.record(group, None, long, rho);
        assert_eq!(fronts.expansions(group), 3);
        assert_eq!(fronts.expansions(other_word), 0);
        assert_eq!(fronts.most_expansions(), 3);
    }

    /// A portal of a straight corridor, `(left y, right y)` at `x`, its ends bounding unless
    /// `clampable`.
    fn corridor_portal(x: f64, clampable: (bool, bool)) -> BoundPortal {
        let at = |y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        BoundPortal {
            left: at(3.0),
            right: at(-3.0),
            left_bounds: !clampable.0,
            right_bounds: !clampable.1,
            left_vertex: NONE,
            right_vertex: NONE,
            left_sigma: -1,
            right_sigma: 1,
        }
    }

    /// Amendment 2 part 2: a funnel is relaxed once it advances through a portal with a
    /// clampable end, on either side, and stays relaxed through later portals that all bound; a
    /// funnel whose portals all bound is not relaxed. The flag changes nothing else of the funnel.
    #[test]
    fn a_left_out_clampable_end_relaxes_the_funnel_for_good() {
        let rho = SimScalar::ONE;
        let start = SimVec2::ZERO;
        let bounded = [
            corridor_portal(1.0, (false, false)),
            corridor_portal(2.0, (false, false)),
        ];
        let mut exact = ClearanceFunnel::at(start);
        assert!(exact.advance(&bounded, 1, rho));
        assert!(!exact.relaxed);
        for clampable in [(true, false), (false, true)] {
            let mut funnel = ClearanceFunnel::at(start);
            assert!(funnel.advance(&[corridor_portal(1.0, clampable)], 1, rho));
            assert!(funnel.relaxed, "{clampable:?} relaxes the funnel");
            assert!(funnel.advance(&[corridor_portal(2.0, (false, false))], 2, rho));
            assert!(funnel.relaxed, "the flag is sticky");
            assert!(!funnel.pinched);
            assert_eq!(funnel.length, exact.length);
            assert_eq!(funnel.apex, exact.apex);
        }
    }
}
