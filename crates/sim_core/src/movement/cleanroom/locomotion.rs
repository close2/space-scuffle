//! The locomotion limits of the clean-room pipeline: what a unit's body lets it commit of the
//! velocity steering asked for (plan `2026-12-20-cleanroom-movement` WP-C6, Amendment 12 (a),
//! §12.2; prototype `sim.js` `locomote()`).
//!
//! # Responsibility
//! [`commit_velocity`] turns layer 3's desired velocity into the velocity the unit commits this
//! tick, from last tick's committed velocity and the unit's catalog locomotion, in the order the
//! P-3 verdict fixed:
//! 1. B-92's friction-circle bound ([`crate::movement::math::lateral_bound`], plan
//!    `2026-12-19-lateral-acceleration-and-separation` D-2): the change across the last
//!    direction of motion is at most `LateralAcceleration` per tick;
//! 2. the along-track acceleration and deceleration clamp: the change along the last direction
//!    of motion lies in `[−deceleration, acceleration]`; from rest one isotropic limit,
//!    `|Δ| ≤ acceleration`;
//! 3. the `turn_before_move` gate: a unit that must face its step before taking it stands
//!    (velocity zero) while the step's direction lies beyond one tick's moving hull turn of its
//!    heading, and turns towards it (5.0.14 `TurnBeforeMove`; the Rust rule of
//!    `gate_step_by_facing`, Q0050's inclusive boundary).
//!
//! [`walking_turn`] and [`waiting_turn`] then bound how far the hull turns towards that velocity.
//!
//! Braking into a goal is not here: it caps the desired speed before steering (the tick's
//! `want_speed`), so the deceleration clamp rarely binds on arrival.
//!
//! # How it fits
//! Pure: it reads no `SimWorld`, `Entity` or catalog (plan §2.3). The tick entry
//! ([`super::tick`]) gathers [`Limits`] from the catalog and the owner's research and applies the
//! returned facing through the hull's turn budget.
//!
//! # Invariants
//! - A limit that does not bind returns its input bit for bit, so a unit whose acceleration and
//!   deceleration are instant (at or above its stance speed, 5.0.14's `1000`), whose lateral
//!   rate is unset and which does not turn before moving commits exactly the desired velocity.
//! - The committed velocity is never longer than the desired one or what the brake leaves of the
//!   last one, whichever is longer (up to the rounding of a unit direction, a few raw units), and
//!   never points away from the side the desired one lies on.

use sim_types::{SimAngle, SimScalar, SimVec2};

use super::fixed::{
    div_scalar_toward_zero, div_toward_zero, length, mul_toward_zero, shr_toward_zero,
    CleanroomMathError, FRACTION_BITS,
};
use crate::movement::math::{
    checked_dot, checked_normalize, checked_vec_add, checked_vec_scale, checked_vec_sub,
    lateral_bound, MovementMathError,
};

/// One unit's locomotion limits for this tick (world units per tick and per tick squared,
/// binary angle units per tick).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Greatest gain of speed along the last direction of motion per tick, and the radius of the
    /// one limit from rest; `None` = instant (the stance's acceleration is at or above its
    /// speed).
    pub acceleration: Option<SimScalar>,
    /// Greatest loss of speed along the last direction of motion per tick; `None` = instant.
    pub deceleration: Option<SimScalar>,
    /// The friction-circle bound across the last direction of motion per tick; `None` = unset.
    pub lateral: Option<SimScalar>,
    /// The moving hull rate, binary angle units per tick.
    pub turn_rate: u16,
    /// Whether the hull must face a step before the unit takes it.
    pub turn_before_move: bool,
}

impl Limits {
    /// No limit at all: the velocity is committed as desired.
    pub const NONE: Self = Self {
        acceleration: None,
        deceleration: None,
        lateral: None,
        turn_rate: u16::MAX,
        turn_before_move: false,
    };
}

/// What a unit commits this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Committed {
    /// The velocity it moves by, world units per tick.
    pub velocity: SimVec2,
    /// The direction its hull turns towards (the limited step's direction, also when a
    /// `turn_before_move` unit stands to turn), or `None` when it has no step.
    pub facing: Option<SimAngle>,
}

/// The velocity a unit commits (module documentation, steps 1–3).
///
/// `previous` is last tick's committed velocity, `desired` this tick's desired one (layer 3),
/// `heading` the hull's facing at the start of the tick.
///
/// # Errors
/// [`MovementMathError::Unrepresentable`] when a product leaves Q32.32 (a velocity beyond the
/// map's range).
pub fn commit_velocity(
    previous: SimVec2,
    desired: SimVec2,
    heading: SimAngle,
    limits: Limits,
) -> Result<Committed, MovementMathError> {
    let bounded = lateral_bound(previous, desired, limits.lateral)?;
    let velocity = accelerate(previous, bounded, limits)?;
    // A turn is no way to gain speed: the along-track clamp keeps what a slow brake leaves of the
    // old motion while the new direction is already added, which together outrun both.
    let braked = limits
        .deceleration
        .map_or(SimScalar::ZERO, |d| length(previous).saturating_sub(d));
    let cap = length(desired).max(braked);
    let speed = length(velocity);
    let velocity = if speed > cap {
        scaled(velocity, cap, speed)?
    } else {
        velocity
    };
    if velocity == SimVec2::ZERO {
        return Ok(Committed {
            velocity,
            facing: None,
        });
    }
    let facing = SimAngle::atan2(velocity.y, velocity.x);
    let gated = limits.turn_before_move && heading.diff(facing).unsigned_abs() > limits.turn_rate;
    Ok(Committed {
        velocity: if gated { SimVec2::ZERO } else { velocity },
        facing: Some(facing),
    })
}

/// How calmly a hull follows the way its unit walks (the `cleanroom` rules section).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HullRules {
    /// The way over which a hull comes round to it, in radii of the body.
    pub way: SimScalar,
    /// How far the hull may stay off the way, binary angle units.
    pub slack: u16,
    /// The share of what is left that a unit waiting for a place turns per tick.
    pub waiting: SimScalar,
}

/// A quarter turn, binary angle units: a hull farther off its way turns as fast as it can, so that
/// nobody walks backwards.
const QUARTER_TURN: u16 = 1 << 14;

/// The most a hull that is `left` off the way its unit walks turns in a tick in which a body of
/// radius `radius` walks `step` (world units), binary angle units: the share of `left` that the
/// step is of the rules' way. So a step to and fro, or a short one, hardly turns it, and a walk
/// brings it round within about half a body, for a small quick unit as for a large slow one.
///
/// # Errors
/// A [`CleanroomMathError`] for a body without a radius.
pub fn walking_turn(
    left: u16,
    step: SimScalar,
    radius: SimScalar,
    rules: HullRules,
) -> Result<u16, CleanroomMathError> {
    if left > QUARTER_TURN {
        return Ok(u16::MAX);
    }
    let share = div_scalar_toward_zero(step, mul_toward_zero(rules.way, radius)?)?;
    let turn = share_of(left, share);
    let most = left.saturating_sub(rules.slack);
    Ok(turn.min(most))
}

/// The most a unit that waits for a place turns in a tick towards its target, `left` off it, binary
/// angle units: it cannot strike from there, and it may walk on at any moment.
#[must_use]
pub fn waiting_turn(left: u16, rules: HullRules) -> u16 {
    share_of(left, rules.waiting)
}

/// `share` of `left` binary angle units, truncated.
fn share_of(left: u16, share: SimScalar) -> u16 {
    let turn = shr_toward_zero(i128::from(left) * i128::from(share.raw()), FRACTION_BITS);
    u16::try_from(turn).unwrap_or(u16::MAX)
}

/// Step 2: the along-track clamp, or from rest the isotropic one; `desired` bit for bit when
/// neither binds.
fn accelerate(
    previous: SimVec2,
    desired: SimVec2,
    limits: Limits,
) -> Result<SimVec2, MovementMathError> {
    let delta = checked_vec_sub(desired, previous)?;
    let along = checked_normalize(previous)?;
    if along == SimVec2::ZERO {
        let Some(limit) = limits.acceleration else {
            return Ok(desired);
        };
        let size = length(delta);
        if size <= limit {
            return Ok(desired);
        }
        return checked_vec_add(previous, scaled(delta, limit, size)?);
    }
    let track = checked_dot(along, delta)?;
    let upper = limits.acceleration.map_or(track, |a| track.min(a));
    let clamped = limits.deceleration.map_or(upper, |d| upper.max(-d));
    if clamped == track {
        return Ok(desired);
    }
    let normal = SimVec2::new(-along.y, along.x);
    let side = checked_dot(normal, delta)?;
    let step = checked_vec_add(
        checked_vec_scale(along, clamped)?,
        checked_vec_scale(normal, side)?,
    )?;
    checked_vec_add(previous, step)
}

/// `v` scaled to length `to` from its length `from` (`from > 0`), each component truncated
/// toward zero.
fn scaled(v: SimVec2, to: SimScalar, from: SimScalar) -> Result<SimVec2, MovementMathError> {
    let part = |c: SimScalar| {
        let product = i128::from(c.raw()) * i128::from(to.raw());
        div_toward_zero(product, i128::from(from.raw()))
            .ok()
            .and_then(|raw| i64::try_from(raw).ok())
            .map(SimScalar::from_raw)
            .ok_or(MovementMathError::Unrepresentable)
    };
    Ok(SimVec2::new(part(v.x)?, part(v.y)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    fn limits() -> Limits {
        Limits {
            acceleration: Some(SimScalar::from_num(0.01)),
            deceleration: Some(SimScalar::from_num(0.02)),
            lateral: Some(SimScalar::from_num(0.05)),
            turn_rate: 4096,
            turn_before_move: false,
        }
    }

    #[test]
    fn no_limit_commits_the_desired_velocity_bit_for_bit() -> Result<(), MovementMathError> {
        for (previous, desired) in [
            (v(0.0, 0.0), v(0.1, 0.03)),
            (v(0.1, 0.0), v(-0.1, 0.07)),
            (v(0.05, 0.05), v(0.0, 0.0)),
        ] {
            let committed = commit_velocity(previous, desired, SimAngle::ZERO, Limits::NONE)?;
            assert_eq!(committed.velocity, desired);
        }
        Ok(())
    }

    #[test]
    fn from_rest_one_isotropic_limit() -> Result<(), MovementMathError> {
        let committed = commit_velocity(v(0.0, 0.0), v(0.0, 0.1), SimAngle::ZERO, limits())?;
        assert_eq!(committed.velocity, v(0.0, 0.01));
        let small = v(0.006, 0.006);
        let committed = commit_velocity(v(0.0, 0.0), small, SimAngle::ZERO, limits())?;
        assert_eq!(committed.velocity, small, "within the limit: unchanged");
        Ok(())
    }

    #[test]
    fn along_track_gain_and_loss_are_clamped_apart() -> Result<(), MovementMathError> {
        let previous = v(0.05, 0.0);
        let faster = commit_velocity(previous, v(0.1, 0.0), SimAngle::ZERO, limits())?;
        assert_eq!(faster.velocity, v(0.06, 0.0));
        let slower = commit_velocity(previous, v(0.0, 0.0), SimAngle::ZERO, limits())?;
        assert_eq!(slower.velocity, v(0.03, 0.0));
        Ok(())
    }

    /// A unit that brakes slowly and turns every tick never outruns its desired speed: before the
    /// cap a worker circled its goal at twice its top speed.
    #[test]
    fn a_turn_gains_no_speed() -> Result<(), MovementMathError> {
        let slow = Limits {
            acceleration: Some(SimScalar::from_num(0.01)),
            deceleration: Some(SimScalar::from_num(0.01)),
            ..Limits::NONE
        };
        let mut velocity = v(0.1, 0.0);
        for desired in [v(0.0, 0.1), v(-0.1, 0.0), v(0.0, -0.1), v(0.1, 0.0)].repeat(4) {
            velocity = commit_velocity(velocity, desired, SimAngle::ZERO, slow)?.velocity;
            assert!(
                length(velocity) <= SimScalar::from_num(0.1001),
                "{velocity:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn lateral_bound_comes_before_the_along_track_clamp() -> Result<(), MovementMathError> {
        // A 90° turn at 0.1: the lateral change is bounded to 0.05, the along-track loss of 0.1
        // to the deceleration 0.02.
        let committed = commit_velocity(v(0.1, 0.0), v(0.0, 0.1), SimAngle::ZERO, limits())?;
        let error = committed.velocity - v(0.08, 0.05);
        assert!(
            error.x.abs().raw() <= 4 && error.y.abs().raw() <= 4,
            "{committed:?}"
        );
        Ok(())
    }

    #[test]
    fn turn_before_move_stands_while_the_step_is_beyond_one_turn() -> Result<(), MovementMathError>
    {
        let gate = Limits {
            turn_before_move: true,
            turn_rate: 8192,
            ..Limits::NONE
        };
        let behind = commit_velocity(v(0.0, 0.0), v(-0.1, 0.0), SimAngle::ZERO, gate)?;
        assert_eq!(behind.velocity, SimVec2::ZERO);
        assert_eq!(
            behind.facing,
            Some(SimAngle::atan2(SimScalar::ZERO, -SimScalar::ONE))
        );
        let ahead = commit_velocity(v(0.0, 0.0), v(0.1, 0.05), SimAngle::ZERO, gate)?;
        assert_eq!(ahead.velocity, v(0.1, 0.05));
        // Exactly one tick's turn still steps (inclusive boundary); one unit more stands.
        let up = v(0.0, 0.1);
        let edge = commit_velocity(v(0.0, 0.0), up, SimAngle::from_raw(16384 - 8192), gate)?;
        assert_eq!(edge.velocity, up);
        let beyond = commit_velocity(v(0.0, 0.0), up, SimAngle::from_raw(16384 - 8193), gate)?;
        assert_eq!(beyond.velocity, SimVec2::ZERO);
        Ok(())
    }

    /// Turns a hull along `steps` (direction and length) as a body of radius `radius` walks them.
    fn walked(steps: &[(f64, f64)], radius: f64) -> Result<Vec<SimAngle>, CleanroomMathError> {
        let rules = HullRules {
            way: SimScalar::ONE,
            slack: SimAngle::from_degrees(8).0,
            waiting: SimScalar::from_num(0.15),
        };
        let mut hull = SimAngle::ZERO;
        let mut hulls = Vec::new();
        for step in steps {
            let step = v(step.0, step.1);
            let way = SimAngle::atan2(step.y, step.x);
            let left = hull.diff(way).unsigned_abs();
            let radius = SimScalar::from_num(radius);
            let most = walking_turn(left, length(step), radius, rules)?;
            hull = hull.rotate_towards(way, most.min(SimAngle::from_degrees(56).0));
            hulls.push(hull);
        }
        Ok(hulls)
    }

    #[test]
    fn a_hull_ignores_steps_to_and_fro_and_comes_round_within_half_a_body(
    ) -> Result<(), CleanroomMathError> {
        // To and fro by 45 degrees either side of the way: the hull stays near the middle.
        let zigzag = [(0.09, 0.09), (0.09, -0.09)].repeat(10);
        for hull in walked(&zigzag, 0.375)? {
            let off = hull.diff(SimAngle::ZERO).unsigned_abs();
            assert!(off < SimAngle::from_degrees(20).0, "{hull:?}");
        }
        // A quarter turn, small and quick or large and slow: most of it within half a body.
        for (step, radius, ticks) in [(0.125, 0.375, 3), (0.0625, 1.0, 16)] {
            let hulls = walked(&vec![(0.0, step); 4 * ticks], radius)?;
            let off = |hull: SimAngle| hull.diff(SimAngle::DEG_90).unsigned_abs();
            let half = off(hulls[ticks - 1]);
            assert!(half < SimAngle::from_degrees(36).0, "{half}");
            let end = off(hulls[4 * ticks - 1]);
            assert!(end <= SimAngle::from_degrees(9).0, "{end}");
        }
        // Behind it: at full rate, so that nobody walks backwards.
        let about = walked(&[(-0.01, 0.0)], 0.375)?;
        assert_eq!(about[0].diff(SimAngle::ZERO).unsigned_abs(), 10194);
        Ok(())
    }
}
