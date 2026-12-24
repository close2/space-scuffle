//! Round barriers on the ground (`sim_types::BarrierDef`): the geometry that keeps blocked bodies
//! out of them.
//!
//! # Responsibility
//! Owns [`Barrier`], one standing disc as the movement layers read it, and the rules on a set of
//! them:
//! - [`hold_out`]: a body that would enter is set on the edge, as terrain does; one that stands
//!   inside (the barrier appeared on it, or it landed there) is pushed out a bounded step a tick;
//! - [`refuses`]: the last word of the tick, whatever walls and crowds did: no move ends deeper
//!   inside than it began, so nobody walks through and a body without room stays where it is;
//! - [`crosses`]: whether a straight way leads through one, for the stall rules of the tick;
//! - [`may_cross`]: whether a way of a known length can lead through one, for the patience of a
//!   move: no tick a unit or the queue behind it waits for a barrier to end counts against it.
//!
//! # How it fits
//! **Pure**: the world-bound half (`super::barred`) reads the live barriers and says which
//! bodies they block. Contact (layer 5) and the tick call the rules. A barrier is no part of the
//! route layer: like the 5.0.14 unit without a footprint it stands for, it never changes a path;
//! steering goes round it as round any hard body.
//!
//! # Invariants
//! - Several barriers are one shape, their union: a body's *depth* is its depth in the deepest.
//! - Integer only; the result depends on the body, its id and the barriers' order (ascending id).

use sim_types::{AttributeFlags, SimScalar, SimVec2};

use super::fixed::{length, normalize_or_fallback, scale, CleanroomMathError};

/// Rounding left to a body on a barrier's edge (about 10⁻⁶ world units): it never adds up,
/// because a depth is always compared with the depth at the start of the tick.
const EDGE_SLACK: SimScalar = SimScalar::from_raw(4295);

/// Projections per body per call: enough for the notch between two overlapping barriers.
const PROJECTIONS: u32 = 4;

/// One standing barrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Barrier {
    /// The id of the persistent effect it belongs to.
    pub id: u32,
    /// Its centre, world units.
    pub centre: SimVec2,
    /// Its radius, world units.
    pub radius: SimScalar,
    /// How far a body inside is pushed out per tick, world units.
    pub push_per_tick: SimScalar,
    /// The attributes of the bodies it does not stop: they end it by touching it.
    pub broken_by: AttributeFlags,
}

/// A body as the rules read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarredBody {
    /// Its id: decides the way out from a barrier's very centre.
    pub id: u32,
    /// Its body radius, world units.
    pub radius: SimScalar,
    /// Its archetype's attributes.
    pub attributes: AttributeFlags,
}

impl Barrier {
    /// Whether it stops a ground body with `attributes`.
    #[must_use]
    pub const fn stops(&self, attributes: AttributeFlags) -> bool {
        !attributes.intersects(self.broken_by)
    }

    /// How deep a body of radius `radius` at `at` reaches into it, world units; negative outside.
    #[must_use]
    pub fn depth(&self, at: SimVec2, radius: SimScalar) -> SimScalar {
        self.radius + radius - length(at - self.centre)
    }
}

/// The depth of `body` at `at` in the barriers that stop it, and the deepest of them.
fn deepest<'a>(
    barriers: &'a [Barrier],
    body: &BarredBody,
    at: SimVec2,
) -> Option<(SimScalar, &'a Barrier)> {
    let mut found: Option<(SimScalar, &Barrier)> = None;
    for barrier in barriers.iter().filter(|b| b.stops(body.attributes)) {
        let depth = barrier.depth(at, body.radius);
        if found.is_none_or(|(most, _)| depth > most) {
            found = Some((depth, barrier));
        }
    }
    found
}

/// Where `body`, which began the tick at `previous`, may stand when it would end it at `at`
/// (world units): `at` itself outside every barrier; on the edge for a body that would enter;
/// for one that began inside, `at` if that brings it out fast enough by itself, else a push of
/// [`Barrier::push_per_tick`] away from every barrier it stands in.
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range.
pub fn hold_out(
    barriers: &[Barrier],
    body: &BarredBody,
    previous: SimVec2,
    at: SimVec2,
) -> Result<SimVec2, CleanroomMathError> {
    let Some((before, within)) = deepest(barriers, body, previous) else {
        return Ok(at);
    };
    let inside = |at| deepest(barriers, body, at).filter(|&(depth, _)| depth > EDGE_SLACK);
    if before > EDGE_SLACK {
        let push = within.push_per_tick.min(before);
        return match inside(at) {
            Some((depth, _)) if depth > before - push => {
                let way = way_out(barriers, body, previous);
                Ok(previous + scale(way, push)?)
            }
            _ => Ok(at),
        };
    }
    let mut held = at;
    for _ in 0..PROJECTIONS {
        let Some((_, barrier)) = inside(held) else {
            break;
        };
        let way = normalize_or_fallback(held - barrier.centre, body.id);
        held = barrier.centre + scale(way, barrier.radius + body.radius)?;
    }
    Ok(held)
}

/// The unit direction out of every barrier `body` stands in at `at`: the sum of the ways out of
/// each, or along the seam where two opposite ones cancel.
fn way_out(barriers: &[Barrier], body: &BarredBody, at: SimVec2) -> SimVec2 {
    let ways = barriers
        .iter()
        .filter(|b| b.stops(body.attributes) && b.depth(at, body.radius) > EDGE_SLACK)
        .map(|b| normalize_or_fallback(at - b.centre, body.id));
    let (mut sum, mut first) = (SimVec2::ZERO, None);
    for way in ways {
        sum += way;
        first.get_or_insert(way);
    }
    if length(sum) > SimScalar::from_raw(1 << 22) {
        return normalize_or_fallback(sum, body.id);
    }
    first.map_or(SimVec2::X_AXIS, |way| SimVec2::new(-way.y, way.x))
}

/// Whether the barriers refuse `body` the move from `previous` to `at`: it would end inside, and
/// deeper than it began.
#[must_use]
pub fn refuses(barriers: &[Barrier], body: &BarredBody, previous: SimVec2, at: SimVec2) -> bool {
    let depth = |at| deepest(barriers, body, at).map(|(depth, _)| depth);
    match (depth(previous), depth(at)) {
        (Some(before), Some(after)) => after > before.max(EDGE_SLACK),
        _ => false,
    }
}

/// Whether the straight way from `from` to `to` leads `body` into a barrier that stops it.
#[must_use]
pub fn crosses(barriers: &[Barrier], body: &BarredBody, from: SimVec2, to: SimVec2) -> bool {
    let way = to - from;
    let far = length(way);
    let ahead = normalize_or_fallback(way, body.id);
    barriers.iter().any(|barrier| {
        let along = (barrier.centre - from)
            .dot(ahead)
            .clamp(SimScalar::ZERO, far);
        barrier.stops(body.attributes)
            && barrier.depth(from + ahead * along, body.radius) > EDGE_SLACK
    })
}

/// Whether a way of `long` world units from `from` to `to`, whatever its bends, can lead `body`
/// into a barrier that stops it: every point of such a way lies in the ellipse round its two ends
/// whose string is `long`, so a barrier it meets reaches into that ellipse. For a straight way
/// this is [`crosses`]; round a corner it also says yes to a barrier beside the way, never no to
/// one on it.
#[must_use]
pub fn may_cross(
    barriers: &[Barrier],
    body: &BarredBody,
    from: SimVec2,
    to: SimVec2,
    long: SimScalar,
) -> bool {
    barriers.iter().any(|barrier| {
        let reach = barrier.radius + body.radius;
        let by_way_of = length(barrier.centre - from) + length(to - barrier.centre);
        barrier.stops(body.attributes) && by_way_of <= long + reach + reach
    })
}

#[cfg(test)]
mod tests {
    use super::super::fixed::milli;
    use super::*;

    type TestResult = Result<(), CleanroomMathError>;

    fn at(x: i32, y: i32) -> SimVec2 {
        SimVec2::from_i32(x, y)
    }

    /// A barrier of radius 1.5 as shipped, broken by massive bodies.
    fn disc(id: u32, centre: SimVec2) -> Barrier {
        Barrier {
            id,
            centre,
            radius: milli(1500),
            push_per_tick: milli(250),
            broken_by: AttributeFlags::MASSIVE,
        }
    }

    fn body(id: u32) -> BarredBody {
        BarredBody {
            id,
            radius: milli(500),
            attributes: AttributeFlags::LIGHT,
        }
    }

    /// Ticks until `start` is outside every barrier, the body asking for no motion of its own.
    fn ticks_to_leave(
        barriers: &[Barrier],
        start: SimVec2,
    ) -> Result<Option<u32>, CleanroomMathError> {
        let mut now = start;
        for tick in 0..60 {
            if deepest(barriers, &body(7), now).is_none_or(|(depth, _)| depth <= EDGE_SLACK) {
                return Ok(Some(tick));
            }
            let next = hold_out(barriers, &body(7), now, now)?;
            if refuses(barriers, &body(7), now, next) {
                return Ok(None);
            }
            assert!(length(next - now) <= milli(251), "a push is bounded");
            now = next;
        }
        Ok(None)
    }

    #[test]
    fn a_body_outside_stops_on_the_edge_and_slides_along_it() -> TestResult {
        let barriers = [disc(1, at(10, 10))];
        let start = at(8, 10);
        let square = hold_out(
            &barriers,
            &body(1),
            start,
            start + SimVec2::new(milli(300), SimScalar::ZERO),
        )?;
        assert!(length(square - start) < milli(1), "square on, it stands");
        let slanted = hold_out(
            &barriers,
            &body(1),
            start,
            start + SimVec2::new(milli(200), milli(200)),
        )?;
        assert!(slanted.y > start.y + milli(150), "at a slant it slides");
        assert!(!refuses(&barriers, &body(1), start, slanted));
        Ok(())
    }

    #[test]
    fn many_small_steps_never_creep_in() -> TestResult {
        let barriers = [disc(1, at(10, 10))];
        let mut now = at(8, 10);
        for _ in 0..500 {
            let next = hold_out(
                &barriers,
                &body(1),
                now,
                now + SimVec2::new(milli(140), milli(3)),
            )?;
            if !refuses(&barriers, &body(1), now, next) {
                now = next;
            }
            assert!(barriers[0].depth(now, milli(500)) <= EDGE_SLACK);
        }
        Ok(())
    }

    #[test]
    fn a_body_inside_leaves_in_bounded_steps_from_anywhere_even_the_centre() -> TestResult {
        let barriers = [disc(1, at(10, 10))];
        assert_eq!(ticks_to_leave(&barriers, at(10, 10))?, Some(8));
        assert_eq!(ticks_to_leave(&barriers, at(11, 10))?, Some(4));
        Ok(())
    }

    #[test]
    fn a_body_between_two_overlapping_barriers_leaves_along_their_seam() -> TestResult {
        let barriers = [disc(1, at(10, 10)), disc(2, at(12, 10))];
        let ticks = ticks_to_leave(&barriers, at(11, 10))?;
        assert!(ticks.is_some_and(|ticks| ticks <= 16), "{ticks:?}");
        Ok(())
    }

    #[test]
    fn no_move_goes_deeper_but_one_inside_may_walk_out() {
        let barriers = [disc(1, at(10, 10))];
        let inside = at(11, 10);
        assert!(refuses(&barriers, &body(1), inside, at(10, 10)));
        assert!(!refuses(&barriers, &body(1), inside, inside));
        assert!(!refuses(&barriers, &body(1), inside, at(12, 10)));
    }

    #[test]
    fn a_breaking_attribute_is_never_held() -> TestResult {
        let barriers = [disc(1, at(10, 10))];
        let massive = BarredBody {
            attributes: AttributeFlags::MASSIVE,
            ..body(1)
        };
        assert_eq!(
            hold_out(&barriers, &massive, at(8, 10), at(9, 10))?,
            at(9, 10)
        );
        assert!(!refuses(&barriers, &massive, at(8, 10), at(9, 10)));
        assert!(!crosses(&barriers, &massive, at(0, 10), at(20, 10)));
        Ok(())
    }

    #[test]
    fn a_way_crosses_a_barrier_between_its_ends_only() {
        let barriers = [disc(1, at(10, 10))];
        assert!(crosses(&barriers, &body(1), at(0, 10), at(20, 10)));
        assert!(!crosses(&barriers, &body(1), at(0, 10), at(7, 10)));
        assert!(!crosses(&barriers, &body(1), at(13, 10), at(20, 10)));
        assert!(!crosses(&barriers, &body(1), at(0, 13), at(20, 13)));
    }

    #[test]
    fn a_bent_way_may_cross_a_barrier_that_its_length_can_reach() {
        let barriers = [disc(1, at(10, 10))];
        let long = |way: i32| SimScalar::from_i32(way);
        // Straight through, and from far back in the queue.
        assert!(may_cross(
            &barriers,
            &body(1),
            at(0, 10),
            at(20, 10),
            long(20)
        ));
        assert!(may_cross(
            &barriers,
            &body(1),
            at(-30, 10),
            at(20, 10),
            long(50)
        ));
        // Round a corner: east to the barrier, then north; the straight line misses it by far.
        assert!(!crosses(&barriers, &body(1), at(0, 10), at(10, 20)));
        assert!(may_cross(
            &barriers,
            &body(1),
            at(0, 10),
            at(10, 20),
            long(20)
        ));
        // The straight way of the same ends is too short to pass it.
        assert!(!may_cross(
            &barriers,
            &body(1),
            at(0, 10),
            at(10, 20),
            long(15)
        ));
        // Behind the goal, and behind the unit.
        assert!(!may_cross(
            &barriers,
            &body(1),
            at(0, 10),
            at(4, 10),
            long(4)
        ));
        assert!(!may_cross(
            &barriers,
            &body(1),
            at(16, 10),
            at(30, 10),
            long(14)
        ));
        let massive = BarredBody {
            attributes: AttributeFlags::MASSIVE,
            ..body(1)
        };
        assert!(!may_cross(
            &barriers,
            &massive,
            at(0, 10),
            at(20, 10),
            long(20)
        ));
    }
}
