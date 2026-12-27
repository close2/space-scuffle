//! Checked arithmetic of the movement code.
//! Wide intermediates preserve representable geometry; no helper mutates world state.
//! Domain admission validates identities/rates once; data-dependent operations still
//! return explicit errors when their required final values cannot be represented.

use sim_types::{PlayerId, SimAngle, SimScalar, SimVec2};

/// Invalid movement input or a required result outside deterministic Q32.32 range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MovementMathError {
    /// A supplied distance/radius is negative or inconsistent with exact geometry.
    #[error("distance/radius is invalid or inconsistent with actor positions")]
    InvalidDistance,
    /// A required final value exceeds its numeric representation.
    #[error("movement arithmetic cannot represent the required value")]
    Unrepresentable,
    /// An owner's modifier slot does not exist.
    #[error("movement owner {0:?} has no player modifier slot")]
    InvalidOwner(PlayerId),
    /// Effective or authored base movement speed is negative.
    #[error("movement speed must be nonnegative")]
    NegativeSpeed,
    /// An ordered buff multiplier is negative.
    #[error("movement buff index {index} has a negative speed multiplier")]
    NegativeMultiplier {
        /// Index in the stored ordered buff sequence.
        index: usize,
    },
}

pub(crate) fn distance(a: SimVec2, b: SimVec2) -> Result<SimScalar, MovementMathError> {
    super::checked_distance(a, b).ok_or(MovementMathError::Unrepresentable)
}

/// Normalize a wide difference before narrowing its components. Even differences
/// spanning signed MIN/MAX can have a representable unit direction.
pub(crate) fn direction(a: SimVec2, b: SimVec2) -> Result<SimVec2, MovementMathError> {
    let x = i128::from(a.x.raw()) - i128::from(b.x.raw());
    let y = i128::from(a.y.raw()) - i128::from(b.y.raw());
    unit_components((x, y), raw_norm(a, b))
}

/// The unit vector of the raw difference `(x, y)` whose Euclidean norm, in raw units, is `norm`
/// (the floor root of `x² + y²`): each component `(v << 32) / norm` truncated toward zero, or
/// zero when the norm is at most one raw unit.
///
/// # Errors
/// A component outside Q32.32, which a true norm never produces.
fn unit_components((x, y): (i128, i128), norm: u128) -> Result<SimVec2, MovementMathError> {
    if norm <= u128::from(SimScalar::EPSILON.raw().unsigned_abs()) {
        return Ok(SimVec2::ZERO);
    }
    if i128::try_from(norm).is_err() {
        return Err(MovementMathError::Unrepresentable);
    }
    let component = |v: i128| {
        let magnitude = shifted_quotient(v.unsigned_abs(), norm);
        let signed = i128::try_from(magnitude).map_err(|_| MovementMathError::Unrepresentable)?;
        i64::try_from(if v < 0 { -signed } else { signed })
            .map(SimScalar::from_raw)
            .map_err(|_| MovementMathError::Unrepresentable)
    };
    Ok(SimVec2::new(component(x)?, component(y)?))
}

/// `⌊(value · 2^32) / divisor⌋` for a nonzero `divisor`, exactly.
// PERFORMANCE RATIONALE:
// Why: Every normal divides a 97-bit numerator by the norm; a 128-bit division is a software
// routine (`__divti3`).
// What: Long division in base 2^16 on 64-bit hardware division when the operands allow it (the
// norm of any pair of units near each other is far below 2^48 raw units), the 128-bit division
// otherwise. Long division is exact, so the quotient is bit-identical to the 128-bit one.
// Trade-off: Three 64-bit divisions and a branch instead of one call.
fn shifted_quotient(value: u128, divisor: u128) -> u128 {
    const LIMIT: u128 = 1 << 48;
    match (u64::try_from(value), u64::try_from(divisor)) {
        (Ok(numerator), Ok(denominator)) if divisor < LIMIT => {
            let high = numerator / denominator;
            let rest = numerator % denominator;
            // rest < divisor < 2^48, so each shifted remainder fits 64 bits.
            let middle = (rest << 16) / denominator;
            let rest = (rest << 16) % denominator;
            let low = (rest << 16) / denominator;
            (u128::from(high) << 32) | (u128::from(middle) << 16) | u128::from(low)
        }
        _ => (value << 32) / divisor,
    }
}

pub(crate) fn checked_vec_add(a: SimVec2, b: SimVec2) -> Result<SimVec2, MovementMathError> {
    Ok(SimVec2::new(
        a.x.checked_add(b.x)
            .ok_or(MovementMathError::Unrepresentable)?,
        a.y.checked_add(b.y)
            .ok_or(MovementMathError::Unrepresentable)?,
    ))
}
pub(crate) fn checked_vec_sub(a: SimVec2, b: SimVec2) -> Result<SimVec2, MovementMathError> {
    Ok(SimVec2::new(
        a.x.checked_sub(b.x)
            .ok_or(MovementMathError::Unrepresentable)?,
        a.y.checked_sub(b.y)
            .ok_or(MovementMathError::Unrepresentable)?,
    ))
}
pub(crate) fn checked_vec_scale(a: SimVec2, s: SimScalar) -> Result<SimVec2, MovementMathError> {
    Ok(SimVec2::new(
        a.x.checked_mul(s)
            .ok_or(MovementMathError::Unrepresentable)?,
        a.y.checked_mul(s)
            .ok_or(MovementMathError::Unrepresentable)?,
    ))
}
pub(crate) fn checked_normalize(a: SimVec2) -> Result<SimVec2, MovementMathError> {
    direction(a, SimVec2::ZERO)
}
pub(crate) fn checked_dot(a: SimVec2, b: SimVec2) -> Result<SimScalar, MovementMathError> {
    let x = i128::from(a.x.raw()) * i128::from(b.x.raw());
    let y = i128::from(a.y.raw()) * i128::from(b.y.raw());
    let raw = x.checked_add(y).ok_or(MovementMathError::Unrepresentable)? >> 32;
    i64::try_from(raw)
        .map(SimScalar::from_raw)
        .map_err(|_| MovementMathError::Unrepresentable)
}

/// The own step `desired` bounded by the lateral rate `lateral` against last tick's own velocity
/// `prev` (plan `2026-12-19-lateral-acceleration-and-separation` D-2, §6.1; 5.0.14
/// `LateralAcceleration` read plainly as a friction circle).
///
/// All three are world units per tick (`lateral` per tick squared). With `u = prev / |prev|`
/// and `n` its left normal, `Δ = desired − prev = t·u + s·n`. When `prev` is zero, `lateral` is
/// `None`, or `|s| ≤ lateral`, `desired` is returned unchanged (bit for bit); otherwise
/// `prev + t·u + sign(s)·lateral·n`. The along-track part `t` is untouched, so the result is
/// never longer than `desired` (up to the fixed-point rounding of `u`) and its direction lies
/// between `prev`'s and `desired`'s.
///
/// # Errors
/// [`MovementMathError::Unrepresentable`] when a product or sum leaves Q32.32.
pub(crate) fn lateral_bound(
    prev: SimVec2,
    desired: SimVec2,
    lateral: Option<SimScalar>,
) -> Result<SimVec2, MovementMathError> {
    let Some(limit) = lateral else {
        return Ok(desired);
    };
    let along = checked_normalize(prev)?;
    if along == SimVec2::ZERO {
        return Ok(desired);
    }
    let delta = checked_vec_sub(desired, prev)?;
    let normal = SimVec2::new(-along.y, along.x);
    let side = checked_dot(normal, delta)?;
    if side.abs() <= limit {
        return Ok(desired);
    }
    let track = checked_dot(along, delta)?;
    let bounded = if side > SimScalar::ZERO {
        limit
    } else {
        -limit
    };
    let step = checked_vec_add(
        checked_vec_scale(along, track)?,
        checked_vec_scale(normal, bounded)?,
    )?;
    checked_vec_add(prev, step)
}

// Each raw coordinate difference is at most u64::MAX. Two squared differences
// therefore occupy at most129 bits, represented as (high limb, low limb).
pub(crate) fn squared_distance(a: SimVec2, b: SimVec2) -> (u128, u128) {
    let x = (i128::from(a.x.raw()) - i128::from(b.x.raw())).unsigned_abs();
    let y = (i128::from(a.y.raw()) - i128::from(b.y.raw())).unsigned_abs();
    let (low, carry) = (x * x).overflowing_add(y * y);
    (u128::from(carry), low)
}

pub(crate) fn within_distance(a: SimVec2, b: SimVec2, threshold: i128) -> bool {
    if threshold < 0 {
        return false;
    }
    let n = threshold.unsigned_abs();
    // Thresholds are sums of at most two nonnegative signed raw radii and a
    // positive fixed margin: fewer than65 bits. Larger thresholds cover every
    // representable planar position pair without needing a square.
    if n >= (1_u128 << 65) {
        return true;
    }
    squared_distance(a, b) <= wide_square(n)
}

// n<2^65, so hi<=1 and every individual limb product fits u128. The
// carry explicitly preserves the129th/130th bits instead of wrapping the sum.
fn wide_square(n: u128) -> (u128, u128) {
    let hi = n >> 64;
    let lo = n & u128::from(u64::MAX);
    let mid = 2 * hi * lo;
    let (low, carry) = (lo * lo).overflowing_add(mid << 64);
    (hi * hi + (mid >> 64) + u128::from(carry), low)
}

fn raw_norm(a: SimVec2, b: SimVec2) -> u128 {
    let square = squared_distance(a, b);
    if square.0 == 0 {
        return sim_types::integer_sqrt(square.1);
    }
    // PERFORMANCE RATIONALE:
    // Why: Ordinary map coordinates fit a 128-bit squared sum; an unconditional
    // two-limb binary search would add 64 comparisons to every normalization.
    // What: Reuse the existing integer root above and reserve the two-limb
    // search for extreme differences spanning the full signed coordinate domain.
    // Trade-off: A second, bounded root path retains full-domain correctness
    // without imposing its cost on ordinary geometry. Its root is in [2^64,2^65).
    let mut low = 1_u128 << 64;
    let mut high = 1_u128 << 65;
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if wide_square(mid) <= square {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// The bearing of `point` from `centre`.
pub(crate) fn angle_from(centre: SimVec2, point: SimVec2) -> SimAngle {
    SimAngle::atan2(
        point.y.saturating_sub(centre.y),
        point.x.saturating_sub(centre.x),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The long division equals the 128-bit division it replaces (plan
    /// `2026-11-20-contact-solver` Amendment 3, item 1), on both sides of every branch.
    #[test]
    fn shifted_quotient_equals_the_wide_division() {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        for index in 0..200_000_u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let value = u128::from(state >> (index % 64)) | (u128::from(index % 3) << 64);
            let divisor = (u128::from(state.rotate_left(23)) >> (index % 70)).max(1);
            assert_eq!(
                shifted_quotient(value, divisor),
                (value << 32) / divisor,
                "{value} / {divisor}"
            );
        }
        for divisor in [1_u128, 2, (1 << 32) - 1, 1 << 32, (1 << 48) - 1, 1 << 48] {
            for value in [0_u128, 1, divisor - 1, divisor, u128::from(u64::MAX)] {
                assert_eq!(shifted_quotient(value, divisor), (value << 32) / divisor);
            }
        }
    }

    #[test]
    fn signed_extreme_diagonal_normal_is_representable() -> Result<(), MovementMathError> {
        let min = SimScalar::from_raw(i64::MIN);
        let max = SimScalar::from_raw(i64::MAX);
        let a = SimVec2::new(max, max);
        let b = SimVec2::new(min, min);
        let n = direction(a, b)?;
        assert!(n.x > SimScalar::ZERO && n.x < SimScalar::ONE);
        assert_eq!(n.x, n.y);
        assert_eq!(direction(b, a), Ok(-n));
        assert_eq!(
            direction(
                SimVec2::new(max, SimScalar::ZERO),
                SimVec2::new(min, SimScalar::ZERO)
            ),
            Ok(SimVec2::X_AXIS)
        );
        Ok(())
    }

    /// Plan `2026-12-19-lateral-acceleration-and-separation` T-4: exact axis cases.
    #[test]
    fn lateral_bound_axis_cases() -> Result<(), MovementMathError> {
        let lateral = Some(SimScalar::from_num(0.14426));
        let speed = SimScalar::from_num(0.238);
        let prev = SimVec2::new(speed, SimScalar::ZERO);
        // A 90° turn: along-track −0.238, lateral bounded to 0.14426.
        let turned = lateral_bound(prev, SimVec2::new(SimScalar::ZERO, speed), lateral)?;
        assert_eq!(
            turned,
            SimVec2::new(SimScalar::ZERO, SimScalar::from_num(0.14426))
        );
        // A reversal is all along-track; a straight step and an unbounded type are unchanged.
        let back = SimVec2::new(-speed, SimScalar::ZERO);
        assert_eq!(lateral_bound(prev, back, lateral)?, back);
        assert_eq!(lateral_bound(prev, prev, lateral)?, prev);
        let side = SimVec2::new(SimScalar::ZERO, speed);
        assert_eq!(lateral_bound(prev, side, None)?, side);
        assert_eq!(lateral_bound(SimVec2::ZERO, side, lateral)?, side);
        Ok(())
    }

    /// T-3: on random inputs (last velocity at least 0.01 per tick) the result is never longer
    /// than the desired step (up to 64 raw units of rounding, below 2·10⁻⁸ world units), its lateral change is within the rate, and its along-track
    /// part is the desired one's.
    #[test]
    fn lateral_bound_properties() -> Result<(), MovementMathError> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |scale: i64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let raw = i64::try_from(state % (2 * scale.unsigned_abs() + 1)).unwrap_or(0) - scale;
            SimScalar::from_raw(raw)
        };
        let unit = SimScalar::ONE.raw();
        let mut bound = 0_u32;
        for _ in 0..20_000 {
            let prev = SimVec2::new(next(unit / 3), next(unit / 3));
            let desired = SimVec2::new(next(unit / 3), next(unit / 3));
            let lateral = SimScalar::from_raw(next(unit / 4).raw().abs().max(1));
            // The unit direction of a shorter `prev` carries a larger relative rounding.
            if prev.x.raw().abs().max(prev.y.raw().abs()) < unit / 100 {
                continue;
            }
            let result = lateral_bound(prev, desired, Some(lateral))?;
            let tolerance = 64_u128;
            let length = |v: SimVec2| {
                let (x, y) = (v.x.raw().unsigned_abs(), v.y.raw().unsigned_abs());
                sim_types::integer_sqrt(
                    u128::from(x) * u128::from(x) + u128::from(y) * u128::from(y),
                )
            };
            assert!(
                length(result) <= length(desired) + tolerance,
                "{prev:?} {desired:?}"
            );
            let along = checked_normalize(prev)?;
            let normal = SimVec2::new(-along.y, along.x);
            let side = checked_dot(normal, checked_vec_sub(result, prev)?)?;
            assert!(
                side.abs().raw() <= lateral.raw() + 64,
                "{prev:?} {desired:?}"
            );
            let track = checked_dot(along, checked_vec_sub(result, prev)?)?;
            let wanted = checked_dot(along, checked_vec_sub(desired, prev)?)?;
            assert!((track - wanted).abs().raw() <= 64, "{prev:?} {desired:?}");
            if result != desired {
                bound += 1;
            }
        }
        assert!(bound > 1_000, "the bound bound in {bound} cases");
        Ok(())
    }
}
