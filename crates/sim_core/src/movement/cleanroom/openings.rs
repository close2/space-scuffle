//! The openings of a firing ring: which of the ranged units that find their target's front full
//! go round to a free place, and which stand and wait.
//!
//! # Responsibility
//! Ranged attackers stop where they first come into range, on a circle round the target. Those
//! behind them find the front full. [`assign`] finds the **openings** of that circle (the angles
//! at which a body's centre has room between the attackers, the enemies and the walls), counts how
//! many bodies each takes, and gives them to the waiting units, the shortest way first. A unit
//! that gets one goes there round the outside of the attackers ([`Duty::Go`]); a unit that gets
//! none stands behind the front ([`Duty::Stand`]). While the ring has room to spare for all,
//! nothing is shared out ([`Duty::Approach`]).
//!
//! # How it fits
//! The tick entry asks once per target and kind of attacker before anyone decides
//! (`super::intent::ring_duties`) and reads the answer when a unit pursues. Nothing is kept
//! between ticks: while a unit walks to an opening its way there gets shorter, so it stays the
//! first in line; when an attacker dies or the target moves, the next tick sees the opening.
//! **Pure**: no `SimWorld`, `Entity` or catalog.
//!
//! # Units
//! Positions and lengths are world units; angles are binary (65 536 per turn), as `i32` where
//! they may leave the turn.
//!
//! # Invariants
//! - Integer only; the answer does not depend on the order of the bodies, and ties between units
//!   go to the lower id.
//! - No opening gets more units than fit into it.

use sim_types::{EntityId, SimAngle, SimScalar, SimVec2};

use super::engagement::open_spans;
use super::fixed::{length, milli, mul_toward_zero, CleanroomMathError};
use super::places::place_position;

/// How far inside its weapon's reach a place lies, world units, so that a unit on it fires.
pub const PLACE_DEPTH: SimScalar = milli(20);

/// Room between the attackers on the ring and a unit that goes round them, world units.
const PASS_MARGIN: SimScalar = milli(150);

/// A unit goes round in legs of this angle: 22.5°.
const LEG: i32 = 4096;

/// A unit this near the bearing of its place, along the circle it goes round on, turns in to it,
/// world units.
const TURN_IN: SimScalar = milli(20);

/// Samples of the ground along a circle, and the angle between two.
const SAMPLES: i32 = 64;
const SAMPLE_STEP: i32 = TURN / SAMPLES;

const TURN: i32 = 65_536;

/// With this many places for every waiter nothing is shared out: each finds one where it comes up.
const PLENTY: i32 = 2;

/// The width of an opening that is the whole circle: it has no ends.
const WHOLE: i32 = TURN - 1;

/// A unit may stand this much nearer to a neighbour than touching, world units: attackers pressed
/// together leave a place that fits exactly, which rounding must not close. Contact settles it.
const SQUEEZE: SimScalar = milli(10);

/// Room between two units that take neighbouring places, world units.
const BESIDE: SimScalar = milli(10);

/// A unit that has no place yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiter {
    /// The unit.
    pub id: EntityId,
    /// Its position, world units.
    pub position: SimVec2,
}

/// A body that keeps its place: an attacker, an enemy or a unit on Hold Position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    /// Its position, world units.
    pub position: SimVec2,
    /// Its body radius, world units.
    pub radius: SimScalar,
}

/// The circle on which units of one kind fire at one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FiringRing {
    /// The target's position, world units.
    pub centre: SimVec2,
    /// The centre distance the units fire from, world units.
    pub reach: SimScalar,
    /// The units' body radius, world units.
    pub radius: SimScalar,
}

/// The way of a unit to its opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    /// The place it goes to, world units.
    pub place: SimVec2,
    /// The point it walks at now, world units.
    pub toward: SimVec2,
    /// The length of the way, world units.
    pub remaining: SimScalar,
    /// How far it may go this tick before it has to turn, world units.
    pub leg: SimScalar,
}

/// What a waiting unit does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duty {
    /// There is room for all: it comes up as if the ring were empty.
    Approach,
    /// No opening is left for it: it walks up behind the front and stands.
    Stand,
    /// It goes to its opening.
    Go(Way),
}

/// One possible way of a waiter: its length, the waiter, the opening and the signed turn there.
type Candidate = (SimScalar, EntityId, usize, i32);

/// Gives the openings of `ring` between the bodies `standing` to `waiters`; `open` says whether
/// the ground at a point has room for a unit. The answer has one entry per waiter, in the order
/// of `waiters`, which is ascending by id.
///
/// The units right before an opening take their places first, the nearest first, side by side
/// ([`Sharing::take_places_ahead`]). What they leave goes to all others, the shortest way first.
///
/// # Errors
/// A [`CleanroomMathError`] for a ring without radius or positions beyond the map's range.
pub fn assign(
    ring: &FiringRing,
    standing: &[Standing],
    waiters: &[Waiter],
    open: impl Fn(SimVec2) -> bool,
) -> Result<Vec<(EntityId, Duty)>, CleanroomMathError> {
    let depth = ring.reach - PLACE_DEPTH;
    let mut sharing = Sharing {
        ring: *ring,
        depth,
        pass: ring.reach + ring.radius + ring.radius + PASS_MARGIN,
        spacing: spacing(ring, depth)?,
        openings: openings(ring, depth, standing, &open)?,
        waiters: waiters
            .iter()
            .map(|w| {
                let (bearing, distance) = seen_from(ring.centre, w.position);
                (*w, bearing, distance)
            })
            .collect(),
        duties: waiters.iter().map(|w| (w.id, Duty::Stand)).collect(),
    };
    let rooms = sharing
        .openings
        .iter()
        .map(|o| 1 + o.width / sharing.spacing);
    let waiting = i32::try_from(waiters.len()).unwrap_or(i32::MAX);
    if rooms.sum::<i32>() >= waiting.saturating_mul(PLENTY) {
        return Ok(waiters.iter().map(|w| (w.id, Duty::Approach)).collect());
    }
    if !sharing.openings.is_empty() {
        sharing.take_places_ahead()?;
        let closed = closed_samples(ring.centre, sharing.pass, &open)?;
        sharing.go_round(&closed)?;
    }
    Ok(sharing.duties)
}

/// The sharing out of one ring's openings.
struct Sharing {
    ring: FiringRing,
    /// The radius of the circle the places lie on, world units.
    depth: SimScalar,
    /// The radius of the circle the units go round on, world units.
    pass: SimScalar,
    /// The angle between two neighbouring places.
    spacing: i32,
    /// What is still open.
    openings: Vec<Opening>,
    /// The waiters with their bearing and distance from the target.
    waiters: Vec<(Waiter, i32, SimScalar)>,
    duties: Vec<(EntityId, Duty)>,
}

impl Sharing {
    /// Gives the units close before an opening a place in it, the nearest first: at its own
    /// bearing, or beside its neighbour when it would leave a gap no unit fits into.
    fn take_places_ahead(&mut self) -> Result<(), CleanroomMathError> {
        let near = self.pass + self.ring.radius + self.ring.radius;
        let mut ahead: Vec<(SimScalar, usize)> = (0..self.waiters.len())
            .map(|at| (self.waiters[at].2, at))
            .filter(|&(distance, _)| distance <= near)
            .collect();
        ahead.sort_unstable();
        let unshared = self.openings.clone();
        for (distance, at) in ahead {
            let (waiter, bearing, _) = self.waiters[at];
            let nearest = self
                .openings
                .iter()
                .enumerate()
                .map(|(index, opening)| (opening.beside(bearing, self.spacing), index))
                .min_by_key(|&(turn, index)| (turn.abs(), index));
            let Some((turn, index)) = nearest.filter(|&(turn, _)| turn.abs() <= self.spacing)
            else {
                continue;
            };
            // Straight in, unless a body that stands is in between: then round it first.
            let is_free = unshared.iter().any(|o| o.beside(bearing, 0) == 0);
            let way = if is_free {
                self.straight_in(waiter.position, distance, bearing + turn)?
            } else {
                self.way(waiter.position, (bearing, distance), turn)?
            };
            self.duties[at].1 = Duty::Go(way);
            let opening = self.openings.remove(index);
            self.openings
                .extend(opening.without(bearing + turn, self.spacing));
        }
        Ok(())
    }

    /// Gives what is open to the units without a place, the shortest way first.
    fn go_round(&mut self, closed: &[bool]) -> Result<(), CleanroomMathError> {
        let mut candidates: Vec<Candidate> = Vec::new();
        for (at, (waiter, bearing, distance)) in self.waiters.iter().enumerate() {
            if self.duties[at].1 != Duty::Stand {
                continue;
            }
            let (bearing, distance) = (*bearing, *distance);
            for (index, opening) in self.openings.iter().enumerate() {
                let into = (bearing - opening.from).rem_euclid(TURN);
                if into <= opening.width {
                    candidates.push(((distance - self.depth).abs(), waiter.id, index, 0));
                    continue;
                }
                for turn in [TURN - into, opening.width - into] {
                    if way_is_open(closed, bearing, turn) {
                        let way = arc(self.pass, turn)?
                            + (distance - self.pass).abs()
                            + (self.pass - self.depth);
                        candidates.push((way, waiter.id, index, turn));
                    }
                }
            }
        }
        candidates.sort_unstable();
        let rooms = self.openings.iter().map(|o| 1 + o.width / self.spacing);
        let mut room: Vec<i32> = rooms.collect();
        // How many units come into each opening from its first angle on, and from its last.
        let mut entered = vec![[0_i32; 2]; self.openings.len()];
        for (_, id, index, turn) in candidates {
            let Ok(at) = self.duties.binary_search_by_key(&id, |d| d.0) else {
                continue;
            };
            if room[index] == 0 || self.duties[at].1 != Duty::Stand {
                continue;
            }
            room[index] -= 1;
            // The first to come in from a side takes the place at that end, the next goes on past
            // it to the place behind, so that they do not wait for one another.
            let before = &mut entered[index][usize::from(turn < 0)];
            let deeper = (*before * self.spacing).min(self.openings[index].width);
            *before += turn.abs().min(1);
            let (waiter, bearing, distance) = self.waiters[at];
            let way = self.way(
                waiter.position,
                (bearing, distance),
                turn + deeper * turn.signum(),
            )?;
            self.duties[at].1 = Duty::Go(way);
        }
        Ok(())
    }

    /// The straight way of a unit at `from`, `distance` from the target, to the place at the
    /// bearing `at`.
    fn straight_in(
        &self,
        from: SimVec2,
        distance: SimScalar,
        at: i32,
    ) -> Result<Way, CleanroomMathError> {
        let place = point(self.ring.centre, self.depth, at)?;
        let remaining = length(place - from).max((distance - self.depth).abs());
        Ok(Way {
            place,
            toward: place,
            remaining,
            leg: remaining,
        })
    }

    /// The way of a unit at `from`, seen from the target at `(bearing, distance)`, to the place
    /// `turn` further round: along the outside of the attackers, then straight in.
    fn way(
        &self,
        from: SimVec2,
        (bearing, distance): (i32, SimScalar),
        turn: i32,
    ) -> Result<Way, CleanroomMathError> {
        let centre = self.ring.centre;
        let along = arc(self.pass, turn)?;
        if along <= TURN_IN {
            return self.straight_in(from, distance, bearing + turn);
        }
        let place = point(centre, self.depth, bearing + turn)?;
        let leg = turn.clamp(-LEG, LEG);
        let inwards = SimScalar::from_raw(arc(self.pass, leg)?.raw() / 2);
        let toward = point(centre, self.pass.max(distance - inwards), bearing + leg)?;
        let remaining = along + (distance - self.pass).abs() + (self.pass - self.depth);
        Ok(Way {
            place,
            toward,
            remaining,
            leg: if turn == leg {
                length(toward - from)
            } else {
                remaining
            },
        })
    }
}

/// Neighbouring angles at which a body's centre has room on the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Opening {
    /// The first of them, within the turn.
    from: i32,
    /// How far they go on from there.
    width: i32,
}

impl Opening {
    /// The turn from `bearing` to the nearest good place: `bearing` itself when a unit fits on
    /// either side of it or it is the only place, else the near end.
    fn beside(self, bearing: i32, spacing: i32) -> i32 {
        let into = (bearing - self.from).rem_euclid(TURN);
        let left = self.width - into;
        if left < 0 {
            // Outside: whichever end is nearer.
            let on = TURN - into;
            return if on <= -left { on } else { left };
        }
        if self.width == WHOLE || self.width < spacing || (into >= spacing && left >= spacing) {
            0
        } else if into <= left {
            -into
        } else {
            left
        }
    }

    /// What is left of the opening on both sides of a unit at the bearing `at`.
    fn without(self, at: i32, spacing: i32) -> impl Iterator<Item = Self> {
        let into = (at - self.from).rem_euclid(TURN);
        let whole = self.width == WHOLE;
        let before = Self {
            from: self.from,
            width: if whole { -1 } else { into - spacing },
        };
        let after = Self {
            from: (at + spacing).rem_euclid(TURN),
            width: if whole {
                TURN - 2 * spacing
            } else {
                self.width - into - spacing
            },
        };
        [before, after].into_iter().filter(|o| o.width >= 0)
    }
}

/// The openings of the circle of radius `depth` round the target, ascending.
fn openings(
    ring: &FiringRing,
    depth: SimScalar,
    standing: &[Standing],
    open: impl Fn(SimVec2) -> bool,
) -> Result<Vec<Opening>, CleanroomMathError> {
    let mut arcs = Vec::new();
    for body in standing {
        let body = &Standing {
            radius: body.radius - SQUEEZE,
            ..*body
        };
        let half = shadow(ring, depth, body)?;
        if half > 0 {
            arcs.push((seen_from(ring.centre, body.position).0, half));
        }
    }
    let closed = closed_samples(ring.centre, depth, open)?;
    for (sample, _) in (0..).zip(&closed).filter(|&(_, &closed)| closed) {
        arcs.push((sample * SAMPLE_STEP, SAMPLE_STEP / 2 + 1));
    }
    let spans = if arcs.is_empty() {
        vec![(0, WHOLE)]
    } else {
        open_spans(&arcs)
    };
    Ok(spans
        .into_iter()
        .map(|(from, to)| Opening {
            from: from.rem_euclid(TURN),
            width: to - from,
        })
        .collect())
}

/// The angle between two units that touch on the circle of radius `depth`, at least 1.
fn spacing(ring: &FiringRing, depth: SimScalar) -> Result<i32, CleanroomMathError> {
    let neighbour = Standing {
        position: point(ring.centre, depth, 0)?,
        radius: ring.radius + BESIDE,
    };
    Ok(shadow(ring, depth, &neighbour)?.max(1))
}

/// Half the angle on the circle of radius `depth` from which `body` keeps a unit's centre away;
/// 0 when it does not reach the circle.
fn shadow(ring: &FiringRing, depth: SimScalar, body: &Standing) -> Result<i32, CleanroomMathError> {
    let sum = i128::from((ring.radius + body.radius).raw());
    let distance = i128::from(length(body.position - ring.centre).raw());
    let depth = i128::from(depth.raw());
    if (distance - depth).abs() >= sum || distance == 0 {
        return Ok(0);
    }
    // cos(half) = (depth² + distance² − sum²) / (2 · depth · distance)
    let numerator = depth * depth + distance * distance - sum * sum;
    let denominator = 2 * depth * distance;
    let cosine = super::fixed::div_toward_zero(numerator << 32, denominator)?;
    let (mut low, mut high) = (0_u16, SimAngle::DEG_180.raw());
    while low < high {
        let middle = low + (high - low) / 2;
        if i128::from(SimAngle::from_raw(middle).cos().raw()) <= cosine {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Ok(i32::from(low))
}

/// At which of the evenly spaced points of the circle the ground has no room for a unit.
fn closed_samples(
    centre: SimVec2,
    radius: SimScalar,
    open: impl Fn(SimVec2) -> bool,
) -> Result<Vec<bool>, CleanroomMathError> {
    (0..SAMPLES)
        .map(|sample| Ok(!open(point(centre, radius, sample * SAMPLE_STEP)?)))
        .collect()
}

/// Whether no closed sample lies between `bearing` and `bearing + turn`.
fn way_is_open(closed: &[bool], bearing: i32, turn: i32) -> bool {
    let (from, to) = (bearing.min(bearing + turn), bearing.max(bearing + turn));
    let first = (from + SAMPLE_STEP - 1).div_euclid(SAMPLE_STEP);
    let last = to.div_euclid(SAMPLE_STEP);
    (first..=last).all(|sample| {
        let index = usize::try_from(sample.rem_euclid(SAMPLES)).unwrap_or(0);
        !closed.get(index).copied().unwrap_or(false)
    })
}

/// The bearing and distance of `position` from `centre`.
fn seen_from(centre: SimVec2, position: SimVec2) -> (i32, SimScalar) {
    let offset = position - centre;
    let bearing = SimAngle::atan2(offset.y, offset.x);
    (i32::from(bearing.raw()), length(offset))
}

fn point(centre: SimVec2, radius: SimScalar, angle: i32) -> Result<SimVec2, CleanroomMathError> {
    let angle = u16::try_from(angle.rem_euclid(TURN)).unwrap_or(0);
    place_position(centre, radius, SimAngle::from_raw(angle))
}

/// The length of `turn` on a circle of radius `radius`, world units.
fn arc(radius: SimScalar, turn: i32) -> Result<SimScalar, CleanroomMathError> {
    // 2π / 65 536 in Q32.32.
    const PER_STEP: i64 = 411_775;
    mul_toward_zero(
        radius,
        SimScalar::from_raw(PER_STEP * i64::from(turn.abs())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Units of radius 0.5 that fire at the origin from 5 away.
    const RING: FiringRing = FiringRing {
        centre: SimVec2::ZERO,
        reach: SimScalar::from_i32(5),
        radius: SimScalar::HALF,
    };

    fn from_target(degrees: i32, distance: SimScalar) -> Result<SimVec2, CleanroomMathError> {
        place_position(SimVec2::ZERO, distance, SimAngle::from_degrees(degrees))
    }

    /// Attackers every 12 degrees, which leaves no room between two, but for those at `gaps`.
    fn attackers(gaps: &[i32]) -> Result<Vec<Standing>, CleanroomMathError> {
        (0..30)
            .map(|k| k * 12)
            .filter(|degrees| !gaps.contains(degrees))
            .map(|degrees| {
                Ok(Standing {
                    position: from_target(degrees, RING.reach - PLACE_DEPTH)?,
                    radius: RING.radius,
                })
            })
            .collect()
    }

    /// Waiters 6.5 from the target at these bearings, with the ids 1, 2 and so on.
    fn waiters(degrees: &[i32]) -> Result<Vec<Waiter>, CleanroomMathError> {
        (1..)
            .zip(degrees)
            .map(|(id, &degrees)| {
                Ok(Waiter {
                    id: EntityId(id),
                    position: from_target(degrees, milli(6500))?,
                })
            })
            .collect()
    }

    fn ways(duties: &[(EntityId, Duty)]) -> Vec<(u32, Way)> {
        let way = |&(id, duty): &(EntityId, Duty)| match duty {
            Duty::Go(way) => Some((id.0, way)),
            Duty::Stand | Duty::Approach => None,
        };
        duties.iter().filter_map(way).collect()
    }

    #[test]
    fn nobody_leaves_for_a_full_ring() -> TestResult {
        let duties = assign(&RING, &attackers(&[])?, &waiters(&[180, 90])?, |_| true)?;
        assert_eq!(duties.len(), 2);
        assert!(duties.iter().all(|d| d.1 == Duty::Stand), "{duties:?}");
        Ok(())
    }

    #[test]
    fn a_place_between_touching_neighbours_is_an_opening() -> TestResult {
        // Three units in contact on the ring; the one in the middle is gone.
        let depth = RING.reach - PLACE_DEPTH;
        let mut standing = attackers(&[348, 0, 12])?;
        let touching = Standing {
            position: from_target(0, depth)?,
            radius: RING.radius,
        };
        let step = shadow(&RING, depth, &touching)?;
        for side in [-step, step] {
            standing.push(Standing {
                position: point(SimVec2::ZERO, depth, side)?,
                radius: RING.radius,
            });
        }
        let duties = assign(&RING, &standing, &waiters(&[0])?, |_| true)?;
        assert_eq!(ways(&duties).len(), 1);
        Ok(())
    }

    #[test]
    fn a_far_opening_goes_to_the_unit_with_the_shortest_way_round() -> TestResult {
        let standing = attackers(&[0])?;
        let duties = assign(&RING, &standing, &waiters(&[180, 120, 170])?, |_| true)?;
        let ways = ways(&duties);
        assert_eq!(ways.len(), 1, "one place, one unit: {duties:?}");
        let (id, way) = ways[0];
        assert_eq!(id, 2);
        let off = length(way.place - from_target(0, RING.reach - PLACE_DEPTH)?);
        assert!(off < milli(100), "to the opening, {off:?} off");
        // It walks round outside the attackers.
        assert!(length(way.toward) > RING.reach + RING.radius + RING.radius);
        assert!(way.toward.y > SimScalar::ZERO && way.toward.x > from_target(120, milli(6500))?.x);
        Ok(())
    }

    #[test]
    fn a_wall_beside_the_ring_sends_the_unit_the_other_way_or_keeps_it() -> TestResult {
        let (standing, one) = (attackers(&[0])?, waiters(&[120])?);
        // No room outside the ring in the north-north-east, then none in the south either.
        let north = |at: SimVec2| length(at) > milli(5500) && at.x > SimScalar::ZERO && at.y > at.x;
        let duties = assign(&RING, &standing, &one, |at| !north(at))?;
        let round = ways(&duties);
        let start = from_target(120, milli(6500))?;
        assert!(round[0].1.toward.x < start.x, "round the south: {duties:?}");
        let south = |at: SimVec2| length(at) > milli(5500) && -at.y > at.x.abs();
        let duties = assign(&RING, &standing, &one, |at| !north(at) && !south(at))?;
        assert_eq!(duties[0].1, Duty::Stand);
        Ok(())
    }

    #[test]
    fn units_that_come_up_together_take_places_side_by_side() -> TestResult {
        let crowd: Vec<i32> = [0, 1, 359].into_iter().chain(100..120).collect();
        let duties = assign(&RING, &[], &waiters(&crowd)?, |_| true)?;
        let mut ways = ways(&duties);
        assert!(ways.len() >= 3 && ways[2].0 == 3, "{duties:?}");
        ways.truncate(3);
        for (n, (_, a)) in ways.iter().enumerate() {
            for (_, b) in &ways[n + 1..] {
                let apart = length(a.place - b.place);
                assert!(apart >= milli(999), "{apart:?} apart");
            }
        }
        Ok(())
    }

    #[test]
    fn units_with_room_to_spare_come_up_as_they_like() -> TestResult {
        let duties = assign(&RING, &[], &waiters(&[0, 1, 359])?, |_| true)?;
        assert!(duties.iter().all(|d| d.1 == Duty::Approach), "{duties:?}");
        Ok(())
    }

    #[test]
    fn an_opening_takes_no_more_units_than_fit() -> TestResult {
        let standing = attackers(&[0, 12, 24])?;
        let crowd = waiters(&[90, 100, 110, 250, 260, 270])?;
        let duties = assign(&RING, &standing, &crowd, |_| true)?;
        assert_eq!(ways(&duties).len(), 3, "{duties:?}");
        Ok(())
    }
}
