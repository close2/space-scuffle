//! The sphere trace: does a disc fit along a straight segment? (plan
//! `2026-12-20-cleanroom-movement` WP-C3; design CR-§3.1 route rule 2, §5).
//!
//! # Responsibility
//! [`sphere_trace`] walks a segment on a [`WallDistanceField`], each step as long as the free
//! distance there allows (at least [`TRACE_MIN_STEP`]), and reports whether a disc of the given
//! clearance stays out of walls (within [`TRACE_TOLERANCE`]) from start to end. Route rule 2
//! goes straight when the segment to the goal is clear, and the downhill chain uses it for
//! string pulling ([`super::downhill_aim`]).
//!
//! # Invariants
//! - At most [`TRACE_MAX_STEPS`] samples; a segment not decided by then is
//!   [`Trace::Exhausted`], which callers treat as not clear.
//! - Integer only: positions advance along the exact unit direction in Q32.32, step lengths are
//!   whole 1/64 units.

use sim_types::{SimScalar, SimVec2};

use super::wall_distance::WallDistanceField;

/// The most samples one trace takes.
// PERFORMANCE RATIONALE:
// Why: Every route query traces once or more (straight test, then string pulling on the chain),
// for every unit every tick it re-routes.
// What: A hard bound of 96 samples, the prototype's: in the open a step covers the whole free
// distance, so long clear segments finish in a few samples; only segments that graze walls
// over a long stretch hit the bound.
// Trade-off: A long segment hugging a wall reports `Exhausted` (not clear) and the unit follows
// the field instead of going straight: a slightly longer route, never a wrong one.
pub const TRACE_MAX_STEPS: u32 = 96;

/// The shortest step, in 1/64 world units: 8 = an eighth of a unit (half a lattice step).
pub const TRACE_MIN_STEP: i32 = 8;

/// How far a disc may dip into a wall and still count as clear, in 1/64 world units: 2 (the
/// prototype's 0.03).
pub const TRACE_TOLERANCE: i32 = 2;

/// Raw Q32.32 value of 1/64 world unit.
const WALL_UNIT_RAW: i64 = 1 << 26;

/// The outcome of a [`sphere_trace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trace {
    /// The disc fits along the whole segment.
    Clear,
    /// The disc dips into a wall by more than [`TRACE_TOLERANCE`] at `at` world units along.
    Blocked {
        /// Distance along the segment of the failing sample, world units.
        at: SimScalar,
    },
    /// [`TRACE_MAX_STEPS`] samples did not decide the segment.
    Exhausted,
}

/// Traces a disc of `clearance` (1/64 world units) from `from` to `to` (world units) on
/// `field` (module documentation). A zero-length segment is decided by its single sample.
#[must_use]
pub fn sphere_trace(
    field: &WallDistanceField,
    from: SimVec2,
    to: SimVec2,
    clearance: i32,
) -> Trace {
    let delta = to - from;
    let length = delta.length();
    let direction = delta.normalize().unwrap_or(SimVec2::ZERO);
    let mut along = SimScalar::ZERO;
    for _ in 0..TRACE_MAX_STEPS {
        let free = field.sample(from + direction * along) - clearance;
        if free < -TRACE_TOLERANCE {
            return Trace::Blocked { at: along };
        }
        if along >= length {
            return Trace::Clear;
        }
        let step = SimScalar::from_raw(i64::from(free.max(TRACE_MIN_STEP)) * WALL_UNIT_RAW);
        along = along.saturating_add(step).min(length);
    }
    Trace::Exhausted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::lattice::{FineLattice, WallMask};
    use crate::fields::FieldError;

    /// A 41x41-point (10-unit) lattice with a wall column at x = 20 (5 units) from row 0 to
    /// row `top`.
    fn wall_to(top: u32) -> Result<WallDistanceField, FieldError> {
        let lattice = FineLattice::with_points(41, 41)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..=top {
            mask.set(y * 41 + 20);
        }
        Ok(WallDistanceField::build(&mask))
    }

    fn p(x: i32, y: i32) -> SimVec2 {
        SimVec2::from_i32(x, y)
    }

    #[test]
    fn open_segments_are_clear_and_walls_block() -> Result<(), FieldError> {
        let field = wall_to(20)?;
        assert_eq!(sphere_trace(&field, p(1, 8), p(9, 8), 32), Trace::Clear);
        assert!(matches!(
            sphere_trace(&field, p(1, 2), p(9, 2), 32),
            Trace::Blocked { .. }
        ));
        assert_eq!(sphere_trace(&field, p(3, 3), p(3, 3), 32), Trace::Clear);
        Ok(())
    }

    #[test]
    fn the_clearance_decides_a_pass_beside_the_wall_end() -> Result<(), FieldError> {
        // The wall ends at y = 5; a segment along y = 5.5 passes half a unit from its tip.
        let field = wall_to(20)?;
        let (a, b) = (
            SimVec2::new(SimScalar::from_i32(1), SimScalar::from_raw(11 << 31)),
            SimVec2::new(SimScalar::from_i32(9), SimScalar::from_raw(11 << 31)),
        );
        assert_eq!(sphere_trace(&field, a, b, 24), Trace::Clear);
        assert!(matches!(
            sphere_trace(&field, a, b, 48),
            Trace::Blocked { .. }
        ));
        Ok(())
    }

    #[test]
    fn grazing_a_long_wall_exhausts_the_step_bound() -> Result<(), FieldError> {
        // Hugging the wall at a clearance equal to the distance keeps every step at the minimum:
        // a 40-unit segment needs 320 eighth-unit steps, more than the bound.
        let lattice = FineLattice::with_points(201, 9)?;
        let mut mask = WallMask::open(lattice);
        for x in 0..201 {
            mask.set(x);
        }
        let field = WallDistanceField::build(&mask);
        let (a, b) = (p(5, 1), p(45, 1));
        assert_eq!(sphere_trace(&field, a, b, 64), Trace::Exhausted);
        assert_eq!(sphere_trace(&field, a, p(6, 1), 64), Trace::Clear);
        Ok(())
    }
}
