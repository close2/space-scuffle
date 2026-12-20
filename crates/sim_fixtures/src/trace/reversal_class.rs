//! Reversal classes: why a counted step reversal happened, read from outside the simulation.
//!
//! # Responsibility
//! [`classify`] puts each reversal the blocking meter counts ([`super::blocking`], invariant D-1.4
//! of plan `2026-11-09-friendly-blocking`) into one class of plan `2026-11-19-crowd-edge-steering`
//! §1.2, in the order that plan's scratch probe used:
//! 1. **contact** ([`ReversalClass::Contact`]): the proposed steps did not reverse; only the
//!    collision phase's corrections did (R-B, R-C and R-D together; their split needs the
//!    simulation's internal branch tags and is not made here);
//! 2. **route adoption** ([`ReversalClass::RouteAdoption`], R-F): the unit took a new route between
//!    the two ticks (a longer waypoint list, or one with another end);
//! 3. **walk retreat** ([`ReversalClass::WalkRetreat`], R-A): the surround walk stepped on either
//!    tick;
//! 4. **crossing body** ([`ReversalClass::CrossingBody`], R-E as B-144 states it): any other
//!    proposal reversal during which a moving, not co-moving friend within [`CROSSING_REACH`]
//!    crossed the unit's line between the tick-start snapshots the two steps were decided from:
//!    the way to its next waypoint (the side rule's reference, plan
//!    `2026-11-19-crowd-edge-steering` §2.6), or its proposed step without a route;
//! 5. **other proposal** ([`ReversalClass::OtherProposal`]): the rest of the proposal reversals.
//!
//! The scratch probe of that plan counted classes 4 and 5 together as R-E (it had no crossing
//! test); [`ReversalClassCounts::probe_r_e`] gives that figure, so a figure measured under
//! `MovementPipeline::Horizon` compares with the recorded `Solver`-era ones, and
//! [`ReversalClassCounts::crossing_body`] is the part that is B-144's mechanism.
//!
//! # How it fits
//! The blocking meter computes the [`ReversalFacts`] of each reversal from two consecutive world
//! states (positions, proposed steps, `MovementMemory`'s surround-walk fields and the funnel
//! route) and stores the class on its [`super::blocking::ReversalEvent`]. The facts are
//! pipeline-neutral: they read what every pipeline writes, so the same classes are counted under
//! `Solver` and `Horizon` (evidence `2026-12-19-b144-under-horizon` on branch `hz-wp113`).
//!
//! # Invariants
//! - Exactly one class per reversal, decided in the order above.
//! - Geometry is `f64` for measurement only; nothing flows back into the simulation.

use sim_types::SimVec2;

/// Edge gap, world units, within which a crossing friend counts: the minimum look-ahead within
/// which `Horizon` casts body shadows (`HORIZON_BODY_MIN_LOOKAHEAD`, 18/5, plan
/// `2026-11-28-unified-crowd-horizon` §3), so a body farther away cannot have bent the step.
pub const CROSSING_REACH: f64 = 3.6;

/// Cosine between a friend's step and the unit's line at or above which the friend moves with
/// the unit and is no crossing body: `Horizon`'s co-moving test (`HORIZON_COMOVING_COS`, 7/20).
pub const CROSSING_COMOVING_COSINE: f64 = 0.35;

/// Steps no longer than this, world units per tick, are standing still: the blocking meter's
/// `REVERSAL_MIN_STEP`, so a friend that could not count as moving there does not here.
const STILL_STEP: f64 = super::blocking::REVERSAL_MIN_STEP;

/// The class of one counted reversal (plan `2026-11-19-crowd-edge-steering` §1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReversalClass {
    /// Only the collision phase reversed the step (R-B, R-C, R-D).
    Contact,
    /// A new route was taken between the two ticks (R-F).
    RouteAdoption,
    /// The surround walk stepped on either tick (R-A).
    WalkRetreat,
    /// A moving, not co-moving friend crossed the unit's line (R-E, B-144).
    CrossingBody,
    /// Any other proposal reversal.
    OtherProposal,
}

impl ReversalClass {
    /// The class's label in `reversals.csv` and the class tables.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Contact => "contact",
            Self::RouteAdoption => "R-F",
            Self::WalkRetreat => "R-A",
            Self::CrossingBody => "R-E-crossing",
            Self::OtherProposal => "R-E-other",
        }
    }
}

/// Reversals counted per class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReversalClassCounts {
    /// [`ReversalClass::Contact`].
    pub contact: u32,
    /// [`ReversalClass::RouteAdoption`] (R-F).
    pub route_adoption: u32,
    /// [`ReversalClass::WalkRetreat`] (R-A).
    pub walk_retreat: u32,
    /// [`ReversalClass::CrossingBody`] (R-E with a crossing friend, B-144).
    pub crossing_body: u32,
    /// [`ReversalClass::OtherProposal`].
    pub other_proposal: u32,
}

impl ReversalClassCounts {
    /// Counts one reversal of `class`, saturating.
    pub fn count(&mut self, class: ReversalClass) {
        let slot = match class {
            ReversalClass::Contact => &mut self.contact,
            ReversalClass::RouteAdoption => &mut self.route_adoption,
            ReversalClass::WalkRetreat => &mut self.walk_retreat,
            ReversalClass::CrossingBody => &mut self.crossing_body,
            ReversalClass::OtherProposal => &mut self.other_proposal,
        };
        *slot = slot.saturating_add(1);
    }

    /// The counts of `self` and `other`, class by class, saturating.
    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self {
            contact: self.contact.saturating_add(other.contact),
            route_adoption: self.route_adoption.saturating_add(other.route_adoption),
            walk_retreat: self.walk_retreat.saturating_add(other.walk_retreat),
            crossing_body: self.crossing_body.saturating_add(other.crossing_body),
            other_proposal: self.other_proposal.saturating_add(other.other_proposal),
        }
    }

    /// R-E as the scratch probe of plan `2026-11-19-crowd-edge-steering` counted it: every
    /// proposal reversal that is neither a route adoption nor a walk step.
    #[must_use]
    pub const fn probe_r_e(self) -> u32 {
        self.crossing_body.saturating_add(self.other_proposal)
    }

    /// Every counted reversal.
    #[must_use]
    pub const fn total(self) -> u32 {
        self.contact
            .saturating_add(self.route_adoption)
            .saturating_add(self.walk_retreat)
            .saturating_add(self.probe_r_e())
    }
}

/// What the class of a reversal is decided from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent observations, each read by one step of `classify`"
)]
pub struct ReversalFacts {
    /// The proposed steps reversed too (the blocking meter's proposal-caused test).
    pub proposal: bool,
    /// A new route was taken between the two ticks ([`RouteMark::adopted_after`]).
    pub route_adopted: bool,
    /// The surround walk stepped on either tick.
    pub walked: bool,
    /// A friend crossed the unit's line ([`crosses_line`]).
    pub crossing: bool,
}

/// The class of a reversal with `facts`, in the order of the module docs.
#[must_use]
pub const fn classify(facts: ReversalFacts) -> ReversalClass {
    if !facts.proposal {
        ReversalClass::Contact
    } else if facts.route_adopted {
        ReversalClass::RouteAdoption
    } else if facts.walked {
        ReversalClass::WalkRetreat
    } else if facts.crossing {
        ReversalClass::CrossingBody
    } else {
        ReversalClass::OtherProposal
    }
}

/// The part of a unit's funnel route that shows a new route was taken: its length and its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RouteMark {
    /// Waypoints left.
    pub legs: usize,
    /// The last waypoint, world units; `None` without a route.
    pub end: Option<SimVec2>,
}

impl RouteMark {
    /// The mark of the route `waypoints`.
    #[must_use]
    pub fn of(waypoints: &[SimVec2]) -> Self {
        Self {
            legs: waypoints.len(),
            end: waypoints.last().copied(),
        }
    }

    /// Whether this route is a new one after `before`: it is longer, or it ends elsewhere. A
    /// passed waypoint shortens the route and an arrival empties it; neither is a new route.
    #[must_use]
    pub fn adopted_after(self, before: Self) -> bool {
        self.legs > before.legs || (self.end.is_some() && self.end != before.end)
    }
}

/// A friend seen on both ticks of a reversal, world units and world units per tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FriendTrack {
    /// Its centre at the start of the earlier tick.
    pub before: (f64, f64),
    /// Its centre at the start of the later tick.
    pub now: (f64, f64),
    /// Its step as the later tick started (its step on the earlier tick).
    pub step: (f64, f64),
    /// The gap between its edge and the unit's at the start of the later tick; negative when
    /// they overlap.
    pub edge_gap: f64,
}

/// The unit of a reversal: where it stood on both ticks and the line it was walking along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitTrack {
    /// Its centre at the start of the earlier tick, world units.
    pub before: (f64, f64),
    /// Its centre at the start of the later tick, world units.
    pub now: (f64, f64),
    /// The direction of its line on the earlier tick: the way to its next waypoint, or the step
    /// it proposed; only the direction is read.
    pub line: (f64, f64),
}

/// Whether `friend` crossed `unit`'s line between the starts of the two ticks (the snapshots
/// both steps were decided from): it moves (a step longer than
/// the meter's still step), not with the unit (cosine below [`CROSSING_COMOVING_COSINE`]), lies
/// within [`CROSSING_REACH`] of the unit's edge and ahead of its centre on either tick, and its
/// side of the line through the unit's centre changed (or it stood on the line on one tick).
#[must_use]
pub fn crosses_line(unit: UnitTrack, friend: FriendTrack) -> bool {
    let line_length = unit.line.0.hypot(unit.line.1);
    let step_length = friend.step.0.hypot(friend.step.1);
    if line_length <= STILL_STEP || step_length <= STILL_STEP || friend.edge_gap > CROSSING_REACH {
        return false;
    }
    let cosine = dot(unit.line, friend.step) / (line_length * step_length);
    if cosine >= CROSSING_COMOVING_COSINE {
        return false;
    }
    let offset_before = sub(friend.before, unit.before);
    let offset_now = sub(friend.now, unit.now);
    if dot(unit.line, offset_before) <= 0.0 && dot(unit.line, offset_now) <= 0.0 {
        return false;
    }
    let side_before = cross(unit.line, offset_before);
    let side_now = cross(unit.line, offset_now);
    side_before * side_now <= 0.0 && (side_before != 0.0 || side_now != 0.0)
}

fn sub(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::SimScalar;

    /// A unit walking east at the origin, and a friend 1 ahead walking north across its line.
    fn crossing() -> (UnitTrack, FriendTrack) {
        (
            UnitTrack {
                before: (0.0, 0.0),
                now: (0.0, 0.0),
                line: (0.1, 0.0),
            },
            FriendTrack {
                before: (1.0, -0.05),
                now: (1.0, 0.05),
                step: (0.0, 0.1),
                edge_gap: 0.25,
            },
        )
    }

    #[test]
    fn a_friend_walking_across_the_line_ahead_crosses_it() {
        let (unit, friend) = crossing();
        assert!(crosses_line(unit, friend));
    }

    #[test]
    fn a_friend_on_the_line_on_one_tick_crosses_it_but_one_on_it_on_both_does_not() {
        let (unit, mut friend) = crossing();
        friend.before = (1.0, 0.0);
        assert!(crosses_line(unit, friend));
        friend.now = (1.0, 0.0);
        assert!(!crosses_line(unit, friend));
    }

    #[test]
    fn a_friend_that_stays_on_one_side_does_not_cross() {
        let (unit, mut friend) = crossing();
        friend.before = (1.0, 0.05);
        friend.now = (1.0, 0.15);
        assert!(!crosses_line(unit, friend));
    }

    #[test]
    fn a_friend_behind_the_unit_does_not_cross() {
        let (unit, mut friend) = crossing();
        friend.before.0 = -1.0;
        friend.now.0 = -1.0;
        assert!(!crosses_line(unit, friend));
    }

    #[test]
    fn a_co_moving_standing_or_far_friend_does_not_cross() {
        let (unit, friend) = crossing();
        let co_moving = FriendTrack {
            step: (0.1, 0.1),
            ..friend
        };
        assert!(!crosses_line(unit, co_moving), "cosine 0.71 is co-moving");
        let standing = FriendTrack {
            step: (0.0, 0.004),
            ..friend
        };
        assert!(!crosses_line(unit, standing));
        let far = FriendTrack {
            edge_gap: CROSSING_REACH + 0.01,
            ..friend
        };
        assert!(!crosses_line(unit, far));
        let at_reach = FriendTrack {
            edge_gap: CROSSING_REACH,
            ..friend
        };
        assert!(crosses_line(unit, at_reach), "the reach is inclusive");
    }

    #[test]
    fn a_unit_without_a_line_has_no_crossing() {
        let (mut unit, friend) = crossing();
        unit.line = (0.0, 0.0);
        assert!(!crosses_line(unit, friend));
    }

    #[test]
    fn classes_are_decided_in_the_probe_order() {
        let all = ReversalFacts {
            proposal: true,
            route_adopted: true,
            walked: true,
            crossing: true,
        };
        assert_eq!(
            classify(ReversalFacts {
                proposal: false,
                ..all
            }),
            ReversalClass::Contact
        );
        assert_eq!(classify(all), ReversalClass::RouteAdoption);
        let no_route = ReversalFacts {
            route_adopted: false,
            ..all
        };
        assert_eq!(classify(no_route), ReversalClass::WalkRetreat);
        let no_walk = ReversalFacts {
            walked: false,
            ..no_route
        };
        assert_eq!(classify(no_walk), ReversalClass::CrossingBody);
        assert_eq!(
            classify(ReversalFacts {
                crossing: false,
                ..no_walk
            }),
            ReversalClass::OtherProposal
        );
    }

    #[test]
    fn a_route_is_new_when_longer_or_ending_elsewhere() {
        let at = |x: i32| SimVec2::new(SimScalar::from_i32(x), SimScalar::ZERO);
        let old = RouteMark::of(&[at(1), at(2), at(3)]);
        assert!(!RouteMark::of(&[at(2), at(3)]).adopted_after(old), "passed");
        assert!(!RouteMark::of(&[]).adopted_after(old), "arrived");
        assert!(RouteMark::of(&[at(2), at(4)]).adopted_after(old), "new end");
        assert!(RouteMark::of(&[at(0), at(1), at(2), at(3)]).adopted_after(old));
        assert!(RouteMark::of(&[at(3)]).adopted_after(RouteMark::of(&[])));
    }

    #[test]
    fn counts_add_by_class_and_give_the_probe_figure() {
        let mut counts = ReversalClassCounts::default();
        for class in [
            ReversalClass::Contact,
            ReversalClass::RouteAdoption,
            ReversalClass::WalkRetreat,
            ReversalClass::CrossingBody,
            ReversalClass::OtherProposal,
            ReversalClass::OtherProposal,
        ] {
            counts.count(class);
        }
        assert_eq!(counts.probe_r_e(), 3);
        assert_eq!(counts.total(), 6);
        let doubled = counts.plus(counts);
        assert_eq!(doubled.other_proposal, 4);
        assert_eq!(doubled.total(), 12);
        let full = ReversalClassCounts {
            contact: u32::MAX,
            ..ReversalClassCounts::default()
        };
        assert_eq!(full.plus(counts).contact, u32::MAX);
        assert_eq!(
            ReversalClass::CrossingBody.label(),
            "R-E-crossing",
            "the csv label"
        );
    }
}
