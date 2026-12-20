//! Melee places round a target: how many bodies fit on a ring, and where place `i` is (plan
//! `2026-12-20-cleanroom-movement` §4.1 rows "Slot count K" and "Slot position i"; prototype
//! `ringGeom`/`slotCands`).
//!
//! # Responsibility
//! A melee attacker of radius `r` stands on a ring of radius `ρ` round its target. Bodies of
//! angular half-width `asin((r + pad) / ρ)` fit `K = max(1, ⌊π / asin((r + pad) / ρ)⌋)` times
//! round it. [`place_count`] reads `K` from the checked-in table of `place_count_table.rs`
//! instead of evaluating `asin`; [`place_angle`] and [`place_position`] lay the `K` places out
//! evenly from a phase angle through the shared sine table. Which unit takes which place is the
//! engagement layer's business (WP-C7), not this module's.
//!
//! The module is **pure** (plan §2.3).
//!
//! # Invariants
//! - The ratio `(r + pad) / ρ` is quantised to 1/1024 by rounding **up**, so the count never
//!   exceeds the true count of the float formula: places never overlap because of the table.
//! - Ratios of 1 or more read the last entry, `K = 2` (the prototype clamps the `asin` argument
//!   to 1).
//! - Place `i` of `K` sits at binary angle `phase + ⌊i · 65536 / K⌋` (wrapping).

use sim_types::{SimAngle, SimScalar, SimVec2};

use super::fixed::{div_toward_zero, mul_toward_zero, CleanroomMathError};
use super::place_count_table::PLACE_COUNT_TABLE;

/// Steps per unit ratio of the place-count table: the ratio `(r + pad) / ρ` is looked up in
/// 1/1024 steps (plan §4.1).
pub const PLACE_TABLE_STEPS: u32 = 1024;

/// The number of places for bodies of half-width `half_width` (`r + pad`, world units) on a
/// ring of radius `ring_radius` (`ρ`, world units).
///
/// # Errors
/// [`CleanroomMathError::InvalidRing`] when either length is not positive.
pub fn place_count(
    half_width: SimScalar,
    ring_radius: SimScalar,
) -> Result<u16, CleanroomMathError> {
    if half_width <= SimScalar::ZERO || ring_radius <= SimScalar::ZERO {
        return Err(CleanroomMathError::InvalidRing);
    }
    let index = place_table_index(half_width, ring_radius)?;
    Ok(PLACE_COUNT_TABLE[index])
}

/// `min(1024, ⌈1024 · half_width / ring_radius⌉)` for positive lengths.
fn place_table_index(
    half_width: SimScalar,
    ring_radius: SimScalar,
) -> Result<usize, CleanroomMathError> {
    let numerator = i128::from(half_width.raw()) * i128::from(PLACE_TABLE_STEPS);
    let denominator = i128::from(ring_radius.raw());
    let truncated = div_toward_zero(numerator, denominator)?;
    // Both operands are positive, so truncation is the floor; a remainder rounds up.
    let ceiling = if truncated * denominator == numerator {
        truncated
    } else {
        truncated + 1
    };
    let clamped = ceiling.min(i128::from(PLACE_TABLE_STEPS));
    usize::try_from(clamped).map_err(|_| CleanroomMathError::Overflow)
}

/// The binary angle of place `index` of `count` evenly spaced places starting at `phase`:
/// `phase + ⌊index · 65536 / count⌋`, wrapping.
///
/// # Errors
/// [`CleanroomMathError::InvalidRing`] when `count` is 0 or `index ≥ count`.
pub fn place_angle(
    index: u16,
    count: u16,
    phase: SimAngle,
) -> Result<SimAngle, CleanroomMathError> {
    if count == 0 || index >= count {
        return Err(CleanroomMathError::InvalidRing);
    }
    let step = u32::from(index) * 65_536 / u32::from(count);
    // index < count, so the step is below 65536.
    let step = u16::try_from(step).map_err(|_| CleanroomMathError::Overflow)?;
    Ok(SimAngle(phase.0.wrapping_add(step)))
}

/// The world position of the place at binary angle `angle` on a ring of radius `ring_radius`
/// (world units) round `centre` (world position): `centre + ρ · (cos, sin)`, the products
/// truncated toward zero.
///
/// # Errors
/// [`CleanroomMathError::Overflow`] when the position leaves Q32.32.
pub fn place_position(
    centre: SimVec2,
    ring_radius: SimScalar,
    angle: SimAngle,
) -> Result<SimVec2, CleanroomMathError> {
    let dx = mul_toward_zero(ring_radius, angle.cos())?;
    let dy = mul_toward_zero(ring_radius, angle.sin())?;
    let x = centre
        .x
        .checked_add(dx)
        .ok_or(CleanroomMathError::Overflow)?;
    let y = centre
        .y
        .checked_add(dy)
        .ok_or(CleanroomMathError::Overflow)?;
    Ok(SimVec2::new(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The float formula the table was generated from (test code only).
    fn float_count(index: usize) -> u16 {
        if index == 0 {
            return u16::MAX;
        }
        #[expect(clippy::cast_precision_loss, reason = "index ≤ 1024")]
        let ratio = index as f64 / f64::from(PLACE_TABLE_STEPS);
        let mut value = std::f64::consts::PI / ratio.asin();
        if (value - value.round()).abs() < 1e-9 {
            value = value.round();
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the count is between 2 and 3217"
        )]
        let count = value.floor().max(1.0) as u16;
        count
    }

    #[test]
    fn place_count_table_matches_the_float_formula() {
        for (index, &count) in PLACE_COUNT_TABLE.iter().enumerate() {
            assert_eq!(
                count,
                float_count(index),
                "entry {index}; regenerate with print_place_count_table"
            );
        }
        assert_eq!(
            PLACE_COUNT_TABLE[512], 6,
            "asin(1/2) = π/6 fits exactly six"
        );
        assert_eq!(PLACE_COUNT_TABLE[1024], 2);
        assert!(PLACE_COUNT_TABLE[1..].windows(2).all(|w| w[0] >= w[1]));
    }

    /// Prints the table body of `place_count_table.rs` (run with `--ignored --nocapture`).
    #[test]
    #[ignore = "generator: prints the checked-in table"]
    fn print_place_count_table() {
        let counts: Vec<String> = (0..=1024).map(|i| float_count(i).to_string()).collect();
        for row in counts.chunks(12) {
            println!("    {},", row.join(", "));
        }
    }

    #[test]
    fn place_count_rounds_the_ratio_up() -> Result<(), CleanroomMathError> {
        // r + pad = 0.5, ρ = 1: exactly index 512 → 6.
        assert_eq!(place_count(SimScalar::HALF, SimScalar::ONE)?, 6);
        // One raw unit wider rounds up to index 513 → fewer places, never more.
        let wider = SimScalar::from_raw(SimScalar::HALF.raw() + 1);
        assert_eq!(place_count(wider, SimScalar::ONE)?, PLACE_COUNT_TABLE[513]);
        assert!(PLACE_COUNT_TABLE[513] <= 6);
        // Ratio ≥ 1 clamps to the last entry.
        assert_eq!(place_count(SimScalar::from_i32(3), SimScalar::ONE)?, 2);
        assert_eq!(place_count(SimScalar::ONE, SimScalar::ONE)?, 2);
        // A tiny body on a big ring reads entry 1.
        assert_eq!(
            place_count(SimScalar::EPSILON, SimScalar::from_i32(100))?,
            3216
        );
        Ok(())
    }

    #[test]
    fn place_count_rejects_nonpositive_lengths() {
        for (w, rho) in [
            (SimScalar::ZERO, SimScalar::ONE),
            (SimScalar::ONE, SimScalar::ZERO),
            (-SimScalar::ONE, SimScalar::ONE),
            (SimScalar::ONE, -SimScalar::ONE),
        ] {
            assert_eq!(place_count(w, rho), Err(CleanroomMathError::InvalidRing));
        }
    }

    #[test]
    fn place_angles_are_floor_spaced_and_wrap() -> Result<(), CleanroomMathError> {
        assert_eq!(place_angle(0, 3, SimAngle(100))?, SimAngle(100));
        assert_eq!(place_angle(1, 3, SimAngle(100))?, SimAngle(100 + 21_845));
        assert_eq!(place_angle(2, 3, SimAngle(100))?, SimAngle(100 + 43_690));
        assert_eq!(place_angle(1, 2, SimAngle(40_000))?, SimAngle(7_232));
        assert_eq!(
            place_angle(3, 3, SimAngle::ZERO),
            Err(CleanroomMathError::InvalidRing)
        );
        assert_eq!(
            place_angle(0, 0, SimAngle::ZERO),
            Err(CleanroomMathError::InvalidRing)
        );
        Ok(())
    }

    #[test]
    fn place_positions_lie_on_the_ring() -> Result<(), CleanroomMathError> {
        let centre = SimVec2::from_i32(10, -4);
        let rho = SimScalar::from_i32(2);
        assert_eq!(
            place_position(centre, rho, SimAngle::ZERO)?,
            SimVec2::from_i32(12, -4)
        );
        assert_eq!(
            place_position(centre, rho, SimAngle::DEG_90)?,
            SimVec2::from_i32(10, -2)
        );
        assert_eq!(
            place_position(centre, rho, SimAngle::DEG_180)?,
            SimVec2::from_i32(8, -4)
        );
        for i in 0..6 {
            let angle = place_angle(i, 6, SimAngle(1234))?;
            let distance = place_position(centre, rho, angle)?.distance(centre);
            assert!(
                (distance - rho).abs() < SimScalar::from_raw(1 << 20),
                "{i}: {distance:?}"
            );
        }
        assert_eq!(
            place_position(
                SimVec2::new(SimScalar::MAX, SimScalar::ZERO),
                rho,
                SimAngle::ZERO
            ),
            Err(CleanroomMathError::Overflow)
        );
        Ok(())
    }
}
