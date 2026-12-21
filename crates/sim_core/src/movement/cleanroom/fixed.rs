//! Fixed-point helpers of the clean-room pipeline: division and shift rounding, Q32.32
//! products, and the id-derived fallback direction (plan `2026-12-20-cleanroom-movement` §4).
//!
//! # Responsibility
//! Every division in `movement::cleanroom` goes through [`div_toward_zero`] or
//! [`div_round_half_away`], and every right shift of a signed value through
//! [`shr_toward_zero`] (plan §4.2 hard part 2). Rust's `/` already truncates toward zero on
//! every target, but a right shift of a negative value rounds toward negative infinity, so a
//! hand-written `x >> k` and `x / 2^k` disagree for negative `x`. Writing the rule out in one
//! place keeps it identical on Linux, Windows, macOS ARM64 and `wasm32`.
//!
//! # Invariants
//! - Pure functions of their arguments; no world state, no floats, no allocation.
//! - Overflow and division by zero are reported as [`CleanroomMathError`], never wrapped or
//!   saturated silently.
//! - The module rule "no `>>` on a signed value" is enforced by the unit test
//!   `cleanroom_sources_shift_no_signed_values` (no Clippy lint expresses it; WP-C1's decision,
//!   recorded in the plan's Amendment 3, A3-2): a binary `>>` appears only in this file, on unsigned
//!   operands.

use sim_types::{SimAngle, SimScalar, SimVec2};

/// Number of fractional bits of [`SimScalar`] (Q32.32).
pub const FRACTION_BITS: u32 = 32;

/// Multiplier of the id-derived fallback direction: a unit with id `n` that needs a direction
/// and has none (a zero vector) faces binary angle `n · 40503 mod 65536` (plan §4.1). 40503 is
/// odd and close to 65536 / φ, so consecutive ids spread evenly round the circle.
pub const FALLBACK_ANGLE_MULTIPLIER: u32 = 40_503;

/// A clean-room kernel input or result that the integer forms cannot represent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CleanroomMathError {
    /// A division by zero was requested.
    #[error("division by zero in a clean-room kernel")]
    DivisionByZero,
    /// An intermediate or final value exceeds its integer representation.
    #[error("clean-room kernel value overflows its integer representation")]
    Overflow,
    /// A direction was requested from the zero vector where no fallback applies.
    #[error("clean-room kernel needs a nonzero vector")]
    ZeroVector,
    /// A place ring with a nonpositive radius or body width was requested.
    #[error("place ring radius and body half-width must be positive")]
    InvalidRing,
    /// A contact body names a terrain the contact layer was not given (plan Amendment 18).
    #[error("contact body names terrain {0}, which the contact layer was not given")]
    UnknownTerrain(u8),
}

/// `numerator / denominator` rounded toward zero (truncation), e.g. `-7 / 2 = -3`.
///
/// # Errors
/// [`CleanroomMathError::DivisionByZero`] for a zero denominator and
/// [`CleanroomMathError::Overflow`] for `i128::MIN / -1`.
pub fn div_toward_zero(numerator: i128, denominator: i128) -> Result<i128, CleanroomMathError> {
    if denominator == 0 {
        return Err(CleanroomMathError::DivisionByZero);
    }
    numerator
        .checked_div(denominator)
        .ok_or(CleanroomMathError::Overflow)
}

/// `numerator / denominator` rounded to the nearest integer, halves away from zero, e.g.
/// `7 / 2 = 4`, `-7 / 2 = -4`, `5 / 3 = 2`, `-5 / 3 = -2`.
///
/// # Errors
/// [`CleanroomMathError::DivisionByZero`] for a zero denominator and
/// [`CleanroomMathError::Overflow`] when the rounded quotient leaves `i128`.
pub fn div_round_half_away(numerator: i128, denominator: i128) -> Result<i128, CleanroomMathError> {
    if denominator == 0 {
        return Err(CleanroomMathError::DivisionByZero);
    }
    let n = numerator.unsigned_abs();
    let d = denominator.unsigned_abs();
    let mut quotient = n / d;
    let remainder = n % d;
    // remainder < d ≤ 2^127, so twice the remainder fits in u128.
    if 2 * remainder >= d {
        quotient += 1;
    }
    let negative = (numerator < 0) != (denominator < 0);
    apply_sign(quotient, negative)
}

/// `value / 2^shift` rounded toward zero: the magnitude is shifted, then the sign restored, so
/// `-5` shifted by one is `-2` (an arithmetic `>>` would give `-3`). Shifts of 128 or more give
/// zero.
#[must_use]
pub fn shr_toward_zero(value: i128, shift: u32) -> i128 {
    let magnitude = value.unsigned_abs().checked_shr(shift).unwrap_or(0);
    // A magnitude of at most 2^127 shifted by at least one fits in i128; a zero shift returns
    // the input, whose negation is representable unless it is i128::MIN, which stays as it is.
    match i128::try_from(magnitude) {
        Ok(m) if value < 0 => -m,
        Ok(m) => m,
        Err(_) => value,
    }
}

/// `⌊value / 2^shift⌋`, rounded toward negative infinity (a grid cell index from a Q32.32 offset:
/// the cell left of the origin is −1, never 0). Shifts of 64 or more give 0 or −1.
#[must_use]
pub fn shr_floor(value: i64, shift: u32) -> i64 {
    if shift >= 64 {
        return if value < 0 { -1 } else { 0 };
    }
    // Floor division by a positive power of two; `div_euclid` rounds toward negative infinity
    // for a positive divisor.
    value.div_euclid(1i64 << shift)
}

/// `magnitude` with `negative` applied, as an `i128`.
///
/// # Errors
/// [`CleanroomMathError::Overflow`] when the magnitude exceeds `i128::MAX` (or `2^127` for a
/// negative result).
pub fn apply_sign(magnitude: u128, negative: bool) -> Result<i128, CleanroomMathError> {
    if negative {
        0i128
            .checked_sub_unsigned(magnitude)
            .ok_or(CleanroomMathError::Overflow)
    } else {
        i128::try_from(magnitude).map_err(|_| CleanroomMathError::Overflow)
    }
}

/// The Q32.32 product `a · b`, rounded toward zero (the 2^-64 product divided by 2^32).
///
/// # Errors
/// [`CleanroomMathError::Overflow`] when the product is outside Q32.32.
pub fn mul_toward_zero(a: SimScalar, b: SimScalar) -> Result<SimScalar, CleanroomMathError> {
    let wide = i128::from(a.raw()) * i128::from(b.raw());
    narrow(shr_toward_zero(wide, FRACTION_BITS))
}

/// The Q32.32 quotient `a / b`, rounded toward zero.
///
/// # Errors
/// [`CleanroomMathError::DivisionByZero`] for `b = 0`, [`CleanroomMathError::Overflow`] when
/// the quotient is outside Q32.32.
pub fn div_scalar_toward_zero(a: SimScalar, b: SimScalar) -> Result<SimScalar, CleanroomMathError> {
    let numerator = i128::from(a.raw()) * (1i128 << FRACTION_BITS);
    narrow(div_toward_zero(numerator, i128::from(b.raw()))?)
}

/// A raw Q32.32 value held in `i128` narrowed to [`SimScalar`].
///
/// # Errors
/// [`CleanroomMathError::Overflow`] when the value is outside `i64`.
pub fn narrow(raw: i128) -> Result<SimScalar, CleanroomMathError> {
    i64::try_from(raw)
        .map(SimScalar::from_raw)
        .map_err(|_| CleanroomMathError::Overflow)
}

/// The unit vector a body with id `id` uses when its direction is the zero vector: binary
/// angle `id · 40503 mod 65536` through the shared sine table (plan §4.1).
#[must_use]
pub fn fallback_direction(id: u32) -> SimVec2 {
    let angle = id.wrapping_mul(FALLBACK_ANGLE_MULTIPLIER) & 0xFFFF;
    let angle = SimAngle(u16::try_from(angle).unwrap_or(0));
    SimVec2::new(angle.cos(), angle.sin())
}

/// `v` scaled to unit length (Q32.32, floor root, components truncated toward zero), or the
/// fallback direction of `id` when `v` is the zero vector.
#[must_use]
pub fn normalize_or_fallback(v: SimVec2, id: u32) -> SimVec2 {
    v.normalize().unwrap_or_else(|_| fallback_direction(id))
}

/// `thousandths / 1000` world units as a Q32.32 scalar, truncated toward zero (constants of
/// the design stated in thousandths, so that no float is written).
#[must_use]
pub const fn milli(thousandths: u32) -> SimScalar {
    // Positive operands only: the division truncates toward zero.
    SimScalar::from_raw(((thousandths as i64) << FRACTION_BITS) / 1000)
}

/// `v` rotated counter-clockwise by the angle whose cosine and sine are `cos_raw` and `sin_raw`
/// (Q32.32 raw values), each component truncated toward zero.
///
/// # Errors
/// [`CleanroomMathError::Overflow`] when a component leaves Q32.32.
pub fn rotate(vector: SimVec2, cos_raw: i64, sin_raw: i64) -> Result<SimVec2, CleanroomMathError> {
    let (vx, vy) = (i128::from(vector.x.raw()), i128::from(vector.y.raw()));
    let (cos, sin) = (i128::from(cos_raw), i128::from(sin_raw));
    Ok(SimVec2::new(
        narrow(shr_toward_zero(vx * cos - vy * sin, FRACTION_BITS))?,
        narrow(shr_toward_zero(vx * sin + vy * cos, FRACTION_BITS))?,
    ))
}

/// `v · k` component-wise, each product truncated toward zero.
///
/// # Errors
/// [`CleanroomMathError::Overflow`] when a component leaves Q32.32.
pub fn scale(v: SimVec2, k: SimScalar) -> Result<SimVec2, CleanroomMathError> {
    Ok(SimVec2::new(
        mul_toward_zero(v.x, k)?,
        mul_toward_zero(v.y, k)?,
    ))
}

/// `v · numerator / denominator` component-wise, truncated toward zero (integer ratios of the
/// contact layer's mobility weights).
///
/// # Errors
/// [`CleanroomMathError::DivisionByZero`] for a zero denominator.
pub fn scale_ratio(
    v: SimVec2,
    numerator: i64,
    denominator: i64,
) -> Result<SimVec2, CleanroomMathError> {
    let part = |c: SimScalar| {
        narrow(div_toward_zero(
            i128::from(c.raw()) * i128::from(numerator),
            i128::from(denominator),
        )?)
    };
    Ok(SimVec2::new(part(v.x)?, part(v.y)?))
}

/// The length of `v`, world units: floor root of the exact raw square.
#[must_use]
pub fn length(v: SimVec2) -> SimScalar {
    let x = u128::from(v.x.raw().unsigned_abs());
    let y = u128::from(v.y.raw().unsigned_abs());
    let root = crate::movement::integer_sqrt(x * x + y * y);
    SimScalar::from_raw(i64::try_from(root).unwrap_or(i64::MAX))
}

/// Whether `length(v) < r`, decided without a root (plan Amendment 25, A25-4).
///
/// `v` and `r` are in world units. For `r ≤ 0` no length is below it. For an integer
/// `r > 0` (every raw scalar is one), `⌊√s⌋ < r` holds exactly when `s < r²`, so the answer
/// equals `length(v) < r` for every input.
// PERFORMANCE RATIONALE:
// Why: the engagement field compares body-to-point distances against a radius for every ring
// sample, body and target, and every pair of standing places; one integer root per comparison
// was the largest single cost of the 64², 12-spawner row (Amendment 25 (d)).
// What: compare the exact 128-bit square of the length with the square of the bound.
// Trade-off: a second spelling of "closer than"; the equivalence is unit-tested against
// `length` so the two cannot drift.
#[must_use]
pub fn shorter_than(v: SimVec2, r: SimScalar) -> bool {
    let Ok(bound) = u128::try_from(r.raw()) else {
        return false;
    };
    let x = u128::from(v.x.raw().unsigned_abs());
    let y = u128::from(v.y.raw().unsigned_abs());
    x * x + y * y < bound * bound
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn shorter_than_equals_the_rooted_comparison() {
        let raws: [i64; 12] = [
            0,
            1,
            2,
            3,
            (1 << 32) - 1,
            1 << 32,
            (1 << 32) + 1,
            3 << 31,
            5 << 32,
            (7 << 32) + 12_345,
            (40 << 32) - 7,
            123_456_789_012,
        ];
        for &x in &raws {
            for &y in &raws {
                for sx in [1, -1] {
                    let v = SimVec2::new(SimScalar::from_raw(sx * x), SimScalar::from_raw(y));
                    let l = length(v).raw();
                    for r in [l - 1, l, l + 1, 0, -5, 1, x, y, x + y] {
                        let r = SimScalar::from_raw(r);
                        assert_eq!(shorter_than(v, r), length(v) < r, "{v:?} {r:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn milli_rotate_scale_and_length_round_toward_zero() -> Result<(), CleanroomMathError> {
        assert_eq!(milli(1000), SimScalar::ONE);
        assert_eq!(milli(500), SimScalar::HALF);
        assert_eq!(milli(1).raw(), 4_294_967);
        // A quarter turn (cos 0, sin 1) maps x to y and y to −x exactly.
        let q = 1i64 << FRACTION_BITS;
        let v = SimVec2::from_i32(3, -2);
        assert_eq!(rotate(v, 0, q)?, SimVec2::from_i32(2, 3));
        assert_eq!(
            scale(v, SimScalar::HALF)?,
            SimVec2::new(milli(1500), SimScalar::from_i32(-1))
        );
        assert_eq!(
            scale_ratio(
                SimVec2::new(SimScalar::from_raw(-7), SimScalar::from_raw(7)),
                1,
                2
            )?,
            SimVec2::new(SimScalar::from_raw(-3), SimScalar::from_raw(3))
        );
        assert_eq!(
            scale_ratio(v, 1, 0),
            Err(CleanroomMathError::DivisionByZero)
        );
        assert_eq!(length(SimVec2::from_i32(3, -4)), SimScalar::from_i32(5));
        Ok(())
    }

    #[test]
    fn div_toward_zero_truncates_every_sign_combination() -> Result<(), CleanroomMathError> {
        assert_eq!(div_toward_zero(7, 2)?, 3);
        assert_eq!(div_toward_zero(-7, 2)?, -3);
        assert_eq!(div_toward_zero(7, -2)?, -3);
        assert_eq!(div_toward_zero(-7, -2)?, 3);
        assert_eq!(div_toward_zero(6, 3)?, 2);
        assert_eq!(div_toward_zero(0, -3)?, 0);
        Ok(())
    }

    #[test]
    fn div_round_half_away_rounds_halves_outward() -> Result<(), CleanroomMathError> {
        assert_eq!(div_round_half_away(7, 2)?, 4);
        assert_eq!(div_round_half_away(-7, 2)?, -4);
        assert_eq!(div_round_half_away(7, -2)?, -4);
        assert_eq!(div_round_half_away(-7, -2)?, 4);
        assert_eq!(div_round_half_away(5, 3)?, 2);
        assert_eq!(div_round_half_away(-5, 3)?, -2);
        assert_eq!(div_round_half_away(4, 3)?, 1);
        assert_eq!(div_round_half_away(-4, -3)?, 1);
        assert_eq!(div_round_half_away(0, 5)?, 0);
        Ok(())
    }

    #[test]
    fn divisions_report_zero_denominator_and_overflow() {
        assert_eq!(
            div_toward_zero(1, 0),
            Err(CleanroomMathError::DivisionByZero)
        );
        assert_eq!(
            div_round_half_away(1, 0),
            Err(CleanroomMathError::DivisionByZero)
        );
        assert_eq!(
            div_toward_zero(i128::MIN, -1),
            Err(CleanroomMathError::Overflow)
        );
        assert_eq!(
            div_round_half_away(i128::MIN, -1),
            Err(CleanroomMathError::Overflow)
        );
        assert_eq!(div_round_half_away(i128::MIN, 1), Ok(i128::MIN));
        assert_eq!(div_round_half_away(i128::MAX, i128::MAX), Ok(1));
    }

    #[test]
    fn shr_toward_zero_differs_from_arithmetic_shift_for_negatives() {
        assert_eq!(shr_toward_zero(5, 1), 2);
        assert_eq!(shr_toward_zero(-5, 1), -2);
        assert_eq!(shr_toward_zero(-4, 1), -2);
        assert_eq!(shr_toward_zero(-1, 3), 0);
        assert_eq!(shr_toward_zero(-1, 200), 0);
        assert_eq!(shr_toward_zero(i128::MIN, 0), i128::MIN);
        assert_eq!(shr_toward_zero(i128::MIN, 1), i128::MIN / 2);
    }

    #[test]
    fn q32_products_and_quotients_truncate_toward_zero() -> Result<(), CleanroomMathError> {
        let tiny = SimScalar::from_raw(3);
        let half = SimScalar::HALF;
        assert_eq!(mul_toward_zero(tiny, half)?.raw(), 1);
        assert_eq!(mul_toward_zero(SimScalar::from_raw(-3), half)?.raw(), -1);
        assert_eq!(
            mul_toward_zero(SimScalar::from_i32(3), SimScalar::from_i32(-4))?,
            SimScalar::from_i32(-12)
        );
        assert_eq!(
            div_scalar_toward_zero(SimScalar::from_i32(-7), SimScalar::from_i32(2))?,
            SimScalar::from_raw(-7 * (1i64 << 31))
        );
        assert_eq!(
            div_scalar_toward_zero(SimScalar::from_raw(-1), SimScalar::from_i32(3))?.raw(),
            0
        );
        assert_eq!(
            div_scalar_toward_zero(SimScalar::ONE, SimScalar::ZERO),
            Err(CleanroomMathError::DivisionByZero)
        );
        assert_eq!(
            mul_toward_zero(SimScalar::MAX, SimScalar::from_i32(2)),
            Err(CleanroomMathError::Overflow)
        );
        Ok(())
    }

    #[test]
    fn apply_sign_covers_the_signed_range() {
        assert_eq!(apply_sign(1u128 << 127, true), Ok(i128::MIN));
        assert_eq!(
            apply_sign(1u128 << 127, false),
            Err(CleanroomMathError::Overflow)
        );
        assert_eq!(
            apply_sign(u128::MAX, true),
            Err(CleanroomMathError::Overflow)
        );
        assert_eq!(apply_sign(9, true), Ok(-9));
    }

    #[test]
    fn fallback_direction_is_a_pinned_unit_vector_per_id() {
        // id 0 faces +x; id 1 faces binary angle 40503 (about 222.5 degrees).
        assert_eq!(
            fallback_direction(0),
            SimVec2::new(SimScalar::ONE, SimScalar::ZERO)
        );
        let one = fallback_direction(1);
        let angle = SimAngle(40_503);
        assert_eq!(one, SimVec2::new(angle.cos(), angle.sin()));
        assert!(one.x < SimScalar::ZERO && one.y < SimScalar::ZERO);
        // The angle wraps modulo 65536: ids that differ by 65536 share a direction.
        assert_eq!(fallback_direction(7), fallback_direction(7 + 65_536));
        for id in [0u32, 1, 2, 99, u32::MAX] {
            let length = fallback_direction(id).length().raw();
            assert!((length - (1i64 << 32)).abs() < 1 << 20, "id {id}: {length}");
        }
    }

    #[test]
    fn floor_shifts_round_toward_negative_infinity() {
        assert_eq!(shr_floor(5, 1), 2);
        assert_eq!(shr_floor(-5, 1), -3);
        assert_eq!(shr_floor(-1, 30), -1);
        assert_eq!(shr_floor(1 << 32, 30), 4);
        assert_eq!(shr_floor(-7, 64), -1);
        assert_eq!(shr_floor(7, 64), 0);
    }

    #[test]
    fn normalize_or_fallback_uses_the_id_only_for_the_zero_vector() {
        assert_eq!(
            normalize_or_fallback(SimVec2::ZERO, 5),
            fallback_direction(5)
        );
        assert_eq!(
            normalize_or_fallback(SimVec2::from_i32(0, -3), 5),
            SimVec2::new(SimScalar::ZERO, -SimScalar::ONE)
        );
    }

    /// The module rule of plan §4.2 hard part 2: outside this file no clean-room source uses a
    /// binary `>>` (rustfmt writes a shift as ` >> ` or ` >>= `; a generic's closing `>>` never
    /// follows a space).
    #[test]
    fn cleanroom_sources_shift_no_signed_values() -> Result<(), std::io::Error> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/movement/cleanroom");
        let mut checked = 0;
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.file_name().is_some_and(|name| name == "fixed.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path)?;
            for (number, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                assert!(
                    !code.contains(" >> ") && !code.contains(" >>= "),
                    "{}:{}: shift outside fixed.rs; use shr_toward_zero",
                    path.display(),
                    number + 1
                );
            }
            checked += 1;
        }
        assert!(
            checked >= 3,
            "expected the clean-room sources in {}",
            dir.display()
        );
        Ok(())
    }
}
