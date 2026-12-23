//! Named movement constants: distances in world units, durations in 25 Hz ticks.
//!
//! This module owns every tuning value of arrival, steering, contact and stall detection, so a
//! rule reads by name at its use and is changed in one place. It holds no logic beyond the exact
//! rational constructor below.
//!
//! # Invariants
//! - Values are exact Q32.32 rationals fixed at compile time. Nothing here goes through a float,
//!   so the tick loop cannot pick up platform-dependent rounding from these constants.

use sim_types::{SimScalar, TICKS_PER_SECOND};

/// Exact `numerator / denominator` in Q32.32, rounded toward zero.
const fn ratio(numerator: i64, denominator: i64) -> SimScalar {
    SimScalar::from_raw((numerator << 32) / denominator)
}

/// How far from its witness's centre, beyond touching, a unit still counts as stopped by it.
pub(crate) const ARRIVAL_TOUCH_MARGIN: SimScalar = ratio(15, 100);
/// Ticks without progress before a unit rebuilds its route, one second.
pub(crate) const STALL_REPATH_TICKS: u16 = TICKS_PER_SECOND;
/// Ticks a unit ignores a target it gave up on, two seconds.
pub(crate) const ABANDONED_TARGET_TICKS: u16 = 2 * TICKS_PER_SECOND;

/// Rounding allowance of the wall contact rule, in world units (2⁻²⁰): a move whose end is at most
/// this much nearer a wall than its start is not deepening (plan `2026-11-11-contact-and-missiles`
/// D-2). It absorbs the rounding of the contact point and of the projection.
pub(crate) const WALL_CONTACT_TOLERANCE: SimScalar = SimScalar::from_raw(1 << 12);
/// Projections at most per settled move: one per wall pressing at a concave corner, plus one.
pub(crate) const WALL_CONTACT_PASSES: usize = 3;
