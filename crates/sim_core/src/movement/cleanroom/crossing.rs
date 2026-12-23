//! Friends of two groups, sent to different points, whose ways cross: who goes first, and how the other passes behind.
//!
//! # Responsibility
//! Owns the rule [`super::steer`] applies to a moving friend of another group whose way crosses the
//! unit's. A disc that stands where the friend is now would be gone round on its nearer edge, which
//! is its front: both groups would turn the way the other one goes, walk side by side and never
//! pass. So the friend is judged by where it will be:
//! 1. **Do they meet?** Each keeps on at the speed it wants; if they pass clear of each other, or
//!    only touch later than [`CrossingParams::ahead`], the friend is no obstacle.
//! 2. **Who goes first?** The one that comes to the crossing of the two ways first, on a tie the
//!    lower id. It goes straight on.
//! 3. **The other passes behind** ([`way_behind`]): it changes its velocity, across the way the two
//!    approach each other and against the friend's direction, by as much as clears the friend's body
//!    in the time that is left. Half of such a change is a slower pace and half a step aside when
//!    the ways cross at right angles. [`shifted`] adds the changes of all friends, and bounds the sum
//!    so that the unit always goes forward.
//!
//! # How it fits
//! The module is **pure**: snapshot bodies and the steering unit in, a velocity change out. It keeps
//! nothing between ticks: the unit that gives way falls further behind, so the order lasts by itself.
//!
//! # Units
//! World units and world units per tick.
//!
//! # Invariants
//! - Integer only. The sum of the changes does not depend on the order of the neighbours.
//! - Of a pair that wants to move, exactly one gives way.

use sim_types::{SimAngle, SimScalar, SimVec2};

use super::fixed::{
    div_scalar_toward_zero, length, milli, mul_toward_zero, normalize_or_fallback, scale,
    shr_toward_zero, CleanroomMathError,
};
use super::snapshot::SnapshotBody;
use super::steer::{SteerUnit, FOLLOW_CREEP_PERMILLE};

/// The rules of crossing groups (the `crossing_*` values of the `cleanroom` rules section).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrossingParams {
    /// Two ways cross when they are at least this far from the same and from the opposite
    /// direction (`crossing_least_degrees`).
    pub least_angle: SimAngle,
    /// A friend is minded once the gap between the two bodies is at most this, world units
    /// (`crossing_ahead_milli`).
    pub ahead: SimScalar,
    /// The step aside is never planned for less time than this, ticks (`crossing_least_ticks`).
    pub least_ticks: SimScalar,
    /// The most the unit leans aside, as a part of what it goes forward (`crossing_lean_permille`);
    /// the same part of its speed is the most it changes.
    pub lean: SimScalar,
}

/// The velocity change with which `unit` passes behind the friend `o` at `offset` from it: zero when
/// the two do not meet or the unit goes first, `None` when their ways do not cross and the friend is
/// judged by the other rules.
///
/// # Errors
/// A [`CleanroomMathError`] for offsets beyond the map's range.
pub fn way_behind(
    unit: &SteerUnit,
    o: &SnapshotBody,
    offset: SimVec2,
    params: CrossingParams,
) -> Result<Option<SimVec2>, CleanroomMathError> {
    // Friends sent to one point, together or one by one, come together there and do not cross.
    let comrade = (unit.group != 0 && o.group == unit.group)
        || (unit.sent_to.is_some() && o.sent_to == unit.sent_to);
    if comrade || o.want_speed <= SimScalar::ZERO || unit.want <= SimScalar::ZERO {
        return Ok(None);
    }
    if unit.direction.dot(o.intent_direction).abs() > params.least_angle.cos() {
        return Ok(None);
    }
    let radii = unit.radius + o.radius;
    let approach = scale(unit.direction, unit.want)? - scale(o.intent_direction, o.want_speed)?;
    if offset.dot(approach) <= SimScalar::ZERO || length(offset) - radii > params.ahead {
        return Ok(Some(SimVec2::ZERO));
    }
    let toward = normalize_or_fallback(approach, unit.id.0);
    // Across the approach, on the side the friend comes from.
    let mut behind = SimVec2::new(-toward.y, toward.x);
    if behind.dot(o.intent_direction) > SimScalar::ZERO {
        behind = -behind;
    }
    let passes = -offset.dot(behind);
    if passes.abs() >= radii || goes_first(unit, o, offset) {
        return Ok(Some(SimVec2::ZERO));
    }
    let time = div_scalar_toward_zero(offset.dot(toward), length(approach))?;
    let speed = div_scalar_toward_zero(radii - passes, time.max(params.least_ticks))?;
    scale(behind, speed).map(Some)
}

/// Whether `unit` comes to the crossing of the two ways before the friend `o`, on a tie by id.
fn goes_first(unit: &SteerUnit, o: &SnapshotBody, offset: SimVec2) -> bool {
    let cross = |a: SimVec2, b: SimVec2| {
        i128::from(a.x.raw()) * i128::from(b.y.raw())
            - i128::from(a.y.raw()) * i128::from(b.x.raw())
    };
    // The ways left to the crossing are these cross products over that of the two directions; the
    // times are compared multiplied out, on 48 fraction bits so that nothing overflows.
    let sign = cross(unit.direction, o.intent_direction).signum();
    let own = shr_toward_zero(cross(offset, o.intent_direction), 16)
        * i128::from(o.want_speed.raw())
        * sign;
    let other =
        shr_toward_zero(cross(offset, unit.direction), 16) * i128::from(unit.want.raw()) * sign;
    (own, unit.id) < (other, o.id)
}

/// The velocity along the unit vector `heading` at `speed` after `change`, the sum of the
/// [`way_behind`] changes of a unit that wants the speed `want`: never faster than `speed`, always
/// forward, and leaning aside by at most [`CrossingParams::lean`].
///
/// # Errors
/// A [`CleanroomMathError`] for a change beyond the map's range.
pub fn shifted(
    (heading, speed): (SimVec2, SimScalar),
    want: SimScalar,
    change: SimVec2,
    params: CrossingParams,
) -> Result<SimVec2, CleanroomMathError> {
    let straight = scale(heading, speed)?;
    if change == SimVec2::ZERO {
        return Ok(straight);
    }
    let most = mul_toward_zero(want, params.lean)?;
    let change = if length(change) > most {
        scale(normalize_or_fallback(change, 0), most)?
    } else {
        change
    };
    let velocity = straight + change;
    let least = mul_toward_zero(speed, milli(FOLLOW_CREEP_PERMILLE))?;
    let forward = velocity.dot(heading).max(least);
    let lean = mul_toward_zero(forward, params.lean)?;
    let left = SimVec2::new(-heading.y, heading.x);
    let aside = velocity.dot(left).clamp(-lean, lean);
    let velocity = scale(heading, forward)? + scale(left, aside)?;
    if length(velocity) > speed {
        return scale(normalize_or_fallback(velocity, 0), speed);
    }
    Ok(velocity)
}

#[cfg(test)]
mod tests {
    use super::super::memory::CleanroomMode;
    use super::super::steer::TravelKind;
    use super::*;
    use sim_types::{CollisionClass, EntityId, PlayerId};

    const EAST: SimVec2 = SimVec2::X_AXIS;
    const SOUTH: SimVec2 = SimVec2::Y_AXIS;

    fn params() -> CrossingParams {
        CrossingParams {
            least_angle: SimAngle::from_degrees(26),
            ahead: milli(750),
            least_ticks: SimScalar::from_i32(6),
            lean: SimScalar::ONE,
        }
    }

    fn at(x: u32, y: u32) -> SimVec2 {
        SimVec2::new(milli(x), milli(y))
    }

    /// The unit `(id, position, direction)` and the friend given the same way, both at 0.125 world
    /// units per tick with a radius of 0.375, in the groups `groups`.
    fn pair(
        (id, position, direction): (u32, SimVec2, SimVec2),
        (other, there, heading): (u32, SimVec2, SimVec2),
        groups: (u32, u32),
    ) -> (SteerUnit, SnapshotBody) {
        let speed = milli(125);
        let unit = SteerUnit {
            id: EntityId(id),
            owner: PlayerId(0),
            class: CollisionClass::GROUND,
            position,
            radius: milli(375),
            push_priority: 10,
            clearance: 24,
            max_speed: speed,
            direction,
            want: speed,
            remaining: SimScalar::from_i32(10),
            no_detour: false,
            to_stand: false,
            target: None,
            kind: TravelKind::Move,
            goal: position + direction * SimScalar::from_i32(10),
            spot: false,
            snapped: false,
            arrival: SimScalar::ONE,
            group: groups.0,
            sent_to: None,
            goal_full: false,
            ordinal: 1,
            field_guided: false,
        };
        let friend = SnapshotBody {
            id: EntityId(other),
            owner: PlayerId(0),
            class: CollisionClass::GROUND,
            position: there,
            velocity: heading * speed,
            radius: milli(375),
            push_priority: 10,
            immovable: false,
            mode: CleanroomMode::Move,
            intent_direction: heading,
            want_speed: speed,
            max_speed: speed,
            mobile: true,
            holding: false,
            blocked: 0,
            trapped: false,
            trap_ticks_left: 0,
            group: groups.1,
            sent_to: None,
            arrived: None,
            gives_way: false,
            off_post: SimVec2::ZERO,
            makes_way: false,
            held_up: false,
            hurries: true,
            queues: false,
            last_step: SimVec2::ZERO,
        };
        (unit, friend)
    }

    /// The change of the first of such a [`pair`] for the second.
    fn change(
        unit: (u32, SimVec2, SimVec2),
        friend: (u32, SimVec2, SimVec2),
        groups: (u32, u32),
    ) -> Result<Option<SimVec2>, CleanroomMathError> {
        let (unit, friend) = pair(unit, friend, groups);
        let offset = friend.position - unit.position;
        way_behind(&unit, &friend, offset, params())
    }

    #[test]
    fn of_two_that_would_meet_the_later_one_passes_behind() -> Result<(), CleanroomMathError> {
        // `a` goes east and has 1.0 to the crossing at (1, 1), `b` goes south and has 0.9.
        let (a, b) = ((1, at(0, 1000), EAST), (2, at(1000, 100), SOUTH));
        assert_eq!(change(b, a, (1, 2))?, Some(SimVec2::ZERO));
        let behind = change(a, b, (1, 2))?.unwrap_or_default();
        // Slower and to the side the friend comes from.
        assert!(
            behind.x < SimScalar::ZERO && behind.y < SimScalar::ZERO,
            "{behind:?}"
        );
        Ok(())
    }

    #[test]
    fn a_tie_goes_to_the_lower_id() -> Result<(), CleanroomMathError> {
        let (a, b) = ((1, at(0, 1000), EAST), (2, at(1000, 0), SOUTH));
        assert_eq!(change(a, b, (1, 2))?, Some(SimVec2::ZERO));
        assert_ne!(change(b, a, (1, 2))?, Some(SimVec2::ZERO));
        Ok(())
    }

    #[test]
    fn friends_that_pass_clear_or_do_not_cross_are_left_alone() -> Result<(), CleanroomMathError> {
        let a = (1, at(0, 2000), EAST);
        // It is through 1.5 before the unit comes.
        let clear = (2, at(1500, 2000), SOUTH);
        assert_eq!(change(a, clear, (1, 2))?, Some(SimVec2::ZERO));
        // The other rules judge a friend that comes head-on, one that goes along and a comrade.
        let meets = (2, at(1000, 1100), SOUTH);
        assert_eq!(change(a, (2, at(1000, 2000), -EAST), (1, 2))?, None);
        assert_eq!(change(a, (2, at(1000, 2000), EAST), (1, 2))?, None);
        assert_eq!(change(a, meets, (1, 1))?, None);
        assert!(change(a, meets, (0, 0))?.is_some());
        Ok(())
    }

    #[test]
    fn friends_sent_to_one_point_do_not_cross() -> Result<(), CleanroomMathError> {
        let (a, b) = ((1, at(0, 1000), EAST), (2, at(1000, 100), SOUTH));
        let (mut unit, mut friend) = pair(a, b, (1, 2));
        let offset = friend.position - unit.position;
        unit.sent_to = Some(at(3000, 3000));
        friend.sent_to = Some(at(5000, 3000));
        assert!(way_behind(&unit, &friend, offset, params())?.is_some());
        friend.sent_to = unit.sent_to;
        assert_eq!(way_behind(&unit, &friend, offset, params())?, None);
        Ok(())
    }

    #[test]
    fn a_unit_that_makes_room_still_goes_forward() -> Result<(), CleanroomMathError> {
        let speed = milli(125);
        for change in [-EAST, SOUTH, -EAST - SOUTH, EAST + SOUTH] {
            let v = shifted((EAST, speed), speed, change, params())?;
            assert!(v.x >= milli(26) && length(v) <= speed, "{change:?}: {v:?}");
            assert!(v.y.abs() <= v.x, "{change:?}: {v:?}");
        }
        let straight = shifted((EAST, speed), speed, SimVec2::ZERO, params())?;
        assert_eq!(straight, EAST * speed);
        Ok(())
    }
}
