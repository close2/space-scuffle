//! Host-independent colour arithmetic for the matte: sRGB transfer by table, a Newton cube
//! root, and OKLab (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1).
//!
//! # Responsibility
//! - [`srgb_to_linear`] and [`linear_to_srgb`] read the checked-in tables of
//!   `colour_tables` instead of computing `powf`, whose last bit differs between hosts and
//!   math libraries (review finding F-13).
//! - [`cbrt`] is a fixed three-step Newton iteration from a fixed bit-trick seed.
//! - [`oklab_from_linear`] and [`oklab_from_srgb`] convert to OKLab (Ottosson 2020), the space
//!   in which the matte measures distances to the key colour (D-3 to D-5);
//!   [`linear_from_oklab`] and [`srgb_from_oklab`] convert back, for the despill (D-7).
//!
//! # How it fits
//! The canonical decode yields sRGB bytes; matte v2 (WP-M2) converts them with this module.
//! Nothing here depends on FFmpeg.
//!
//! # Invariants
//! - Only IEEE-exact operations (`+ − × ÷`, comparisons, bit casts) on `f32`, in a fixed order,
//!   and table reads. No `powf`, `cbrt`, `exp`, `ln` or trigonometry of the host runs here; a
//!   unit test scans this file's production code for them.
//! - No fused multiply-add: Rust never contracts `a * b + c` on its own.

use super::colour_tables::{LINEAR_STEPS, LINEAR_TO_SRGB, SRGB_TO_LINEAR};

/// Newton steps of [`cbrt`]. Three steps from the seed bring every normal input to within one
/// unit in the last place of the correctly rounded root (U-2).
pub const CBRT_NEWTON_STEPS: u32 = 3;

/// The bit-trick seed's bias: dividing an `f32`'s bits by three and adding this gives a first
/// cube root guess within about 4 % (the constant of the classic `cbrtf` seed).
const CBRT_SEED_BIAS: u32 = 709_921_077;

/// `2²⁴`, by which a subnormal input is enlarged so that the seed works on a normal number.
const SUBNORMAL_SCALE: f32 = 16_777_216.0;

/// `2⁸ = ∛(2²⁴)`, by which the root of an enlarged input is reduced again.
const SUBNORMAL_ROOT_SCALE: f32 = 256.0;

/// `2⁹⁶`: from here on an input is reduced by `2⁻⁹⁶` first, so that `y³` cannot overflow.
const LARGE_INPUT: f32 = 79_228_162_514_264_337_593_543_950_336.0;

/// `2³² = ∛(2⁹⁶)`, by which the root of a reduced input is enlarged again.
const LARGE_ROOT_SCALE: f32 = 4_294_967_296.0;

/// Linear value, `0.0` to `1.0`, of the sRGB byte `value`.
#[must_use]
pub fn srgb_to_linear(value: u8) -> f32 {
    SRGB_TO_LINEAR[usize::from(value)]
}

/// The sRGB byte nearest to the linear value `linear`, through the 4096-step table: `linear`
/// is clamped to `0.0..=1.0` and rounded to the nearest step `j / 4095`. NaN maps to 0.
#[must_use]
pub fn linear_to_srgb(linear: f32) -> u8 {
    // `as` from f32 to u32 saturates and maps NaN to 0, the same on every host.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let step = (linear.clamp(0.0, 1.0) * 4095.0 + 0.5) as u32;
    LINEAR_TO_SRGB[step.min(LINEAR_STEPS) as usize]
}

/// The real cube root of `x`, by [`CBRT_NEWTON_STEPS`] Newton steps
/// `y ← y − (y³ − x) / (3y²)` from the seed `bits(|x|) / 3 + bias`. Subnormal and very large
/// inputs are scaled by an exact power of two first. Zero, infinities and NaN are returned
/// unchanged; a negative input gives the negative root.
#[must_use]
pub fn cbrt(x: f32) -> f32 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let magnitude = x.abs();
    // Scaling by powers of two is exact, and their cube roots are powers of two too.
    let (input, rescale) = if magnitude < f32::MIN_POSITIVE {
        (magnitude * SUBNORMAL_SCALE, SUBNORMAL_ROOT_SCALE)
    } else if magnitude >= LARGE_INPUT {
        (magnitude / LARGE_INPUT, 1.0 / LARGE_ROOT_SCALE)
    } else {
        (magnitude, 1.0)
    };
    let mut root = f32::from_bits(input.to_bits() / 3 + CBRT_SEED_BIAS);
    for _ in 0..CBRT_NEWTON_STEPS {
        let square = root * root;
        root -= (square * root - input) / (3.0 * square);
    }
    (root / rescale).copysign(x)
}

/// Linear sRGB to the cone response LMS (Ottosson's `M1`), each entry the nearest `f32`.
const LINEAR_TO_LMS: [[f32; 3]; 3] = [
    [0.412_221_46, 0.536_332_55, 0.051_445_995],
    [0.211_903_5, 0.680_699_5, 0.107_396_96],
    [0.088_302_46, 0.281_718_85, 0.629_978_7],
];

/// Cube-rooted LMS to OKLab (Ottosson's `M2`), each entry the nearest `f32`.
const LMS_TO_OKLAB: [[f32; 3]; 3] = [
    [0.210_454_26, 0.793_617_8, -0.004_072_047],
    [1.977_998_5, -2.428_592_2, 0.450_593_7],
    [0.025_904_037, 0.782_771_77, -0.808_675_77],
];

/// `matrix · v`, each row summed left to right.
fn multiply(matrix: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// OKLab `[L, a, b]` of a linear sRGB colour.
#[must_use]
pub fn oklab_from_linear(rgb: [f32; 3]) -> [f32; 3] {
    let lms = multiply(&LINEAR_TO_LMS, rgb).map(cbrt);
    multiply(&LMS_TO_OKLAB, lms)
}

/// OKLab `[L, a, b]` of an sRGB colour given as bytes.
#[must_use]
pub fn oklab_from_srgb(rgb: [u8; 3]) -> [f32; 3] {
    oklab_from_linear(rgb.map(srgb_to_linear))
}

/// OKLab to cube-rooted LMS (the inverse of Ottosson's `M2`), each entry the nearest `f32`.
const OKLAB_TO_LMS: [[f32; 3]; 3] = [
    [1.0, 0.396_337_78, 0.215_803_76],
    [1.0, -0.105_561_346, -0.063_854_17],
    [1.0, -0.089_484_18, -1.291_485_5],
];

/// LMS to linear sRGB (the inverse of Ottosson's `M1`), each entry the nearest `f32`.
const LMS_TO_LINEAR: [[f32; 3]; 3] = [
    [4.076_741_7, -3.307_711_6, 0.230_969_94],
    [-1.268_438, 2.609_757_4, -0.341_319_4],
    [-0.004_196_086_3, -0.703_418_6, 1.707_614_7],
];

/// Linear sRGB of an OKLab colour `[L, a, b]`: the inverse of [`oklab_from_linear`], by two
/// matrix products and a cube (exact operations only). The result is not clamped; a colour
/// outside the sRGB gamut gives components below 0 or above 1.
#[must_use]
pub fn linear_from_oklab(lab: [f32; 3]) -> [f32; 3] {
    let lms = multiply(&OKLAB_TO_LMS, lab).map(|v| v * v * v);
    multiply(&LMS_TO_LINEAR, lms)
}

/// The sRGB bytes nearest to an OKLab colour ([`linear_from_oklab`], then
/// [`linear_to_srgb`], which clamps to the gamut).
#[must_use]
pub fn srgb_from_oklab(lab: [f32; 3]) -> [u8; 3] {
    linear_from_oklab(lab).map(linear_to_srgb)
}

/// Euclidean distance between two OKLab colours (`sqrt` is IEEE-exact).
#[must_use]
pub fn oklab_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    fn linear_f64(byte: u8) -> f64 {
        let c = f64::from(byte) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn srgb_f64(linear: f64) -> f64 {
        if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        }
    }

    /// Distance between two finite `f32` values in units in the last place.
    fn ulps(a: f32, b: f32) -> u32 {
        let key = |v: f32| {
            let bits = i64::from(v.to_bits());
            if bits < 0x8000_0000 {
                bits
            } else {
                0x8000_0000 - bits
            }
        };
        (key(a) - key(b)).unsigned_abs() as u32
    }

    #[test]
    fn u2_every_srgb_to_linear_entry_is_within_one_unit_of_the_f64_curve() {
        for byte in 0..=255_u8 {
            let exact = linear_f64(byte) as f32;
            assert!(
                ulps(srgb_to_linear(byte), exact) <= 1,
                "{byte}: {} vs {exact}",
                srgb_to_linear(byte)
            );
        }
    }

    #[test]
    fn u2_every_linear_to_srgb_entry_is_within_one_unit_of_the_f64_curve() {
        for step in 0..=LINEAR_STEPS {
            let exact = 255.0 * srgb_f64(f64::from(step) / f64::from(LINEAR_STEPS));
            let entry = f64::from(LINEAR_TO_SRGB[step as usize]);
            assert!((entry - exact).abs() <= 1.0, "{step}: {entry} vs {exact}");
        }
        assert_eq!(linear_to_srgb(-1.0), 0);
        assert_eq!(linear_to_srgb(f32::NAN), 0);
        assert_eq!(linear_to_srgb(2.0), 255);
    }

    #[test]
    fn u2_every_byte_survives_the_round_trip() {
        for byte in 0..=255_u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(byte)), byte);
        }
    }

    #[test]
    fn u2_the_newton_cube_root_is_within_one_unit_of_the_f64_root() {
        let mut checked = 0;
        // Every 97th f32 from 2^-30 to 8, plus edge values: the matte's LMS values lie in 0 to 1.
        let mut bits = (2.0_f32).powi(-30).to_bits();
        while f32::from_bits(bits) < 8.0 {
            let x = f32::from_bits(bits);
            let exact = f64::from(x).cbrt() as f32;
            assert!(ulps(cbrt(x), exact) <= 1, "{x}: {} vs {exact}", cbrt(x));
            assert_eq!(cbrt(-x), -cbrt(x));
            bits += 97;
            checked += 1;
        }
        assert!(checked > 1_000_000);
        for x in [
            f32::MIN_POSITIVE,
            f32::MIN_POSITIVE / 64.0,
            1e-40,
            1.0,
            27.0,
            f32::MAX,
        ] {
            let exact = f64::from(x).cbrt() as f32;
            assert!(ulps(cbrt(x), exact) <= 1, "{x}: {} vs {exact}", cbrt(x));
        }
        assert_eq!(cbrt(0.0), 0.0);
        assert_eq!(cbrt(8.0), 2.0);
        assert!(cbrt(f32::NAN).is_nan());
        assert_eq!(cbrt(f32::INFINITY), f32::INFINITY);
    }

    #[test]
    fn oklab_matches_the_f64_reference_and_the_plans_key() {
        let reference = |rgb: [u8; 3]| -> [f64; 3] {
            let l = rgb.map(linear_f64);
            let m1 = [
                [0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9],
                [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6],
                [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5],
            ];
            let m2 = [
                [0.210_454_255_3, 0.793_617_785_0, -0.004_072_046_8],
                [1.977_998_495_1, -2.428_592_205_0, 0.450_593_709_9],
                [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766_0],
            ];
            let lms = m1.map(|r| (r[0] * l[0] + r[1] * l[1] + r[2] * l[2]).cbrt());
            m2.map(|r| r[0] * lms[0] + r[1] * lms[1] + r[2] * lms[2])
        };
        for rgb in [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 170],
            [11, 16, 27],
            [58, 254, 18],
            [206, 78, 170],
            [1, 2, 3],
        ] {
            let got = oklab_from_srgb(rgb);
            let want = reference(rgb);
            for c in 0..3 {
                assert!(
                    (f64::from(got[c]) - want[c]).abs() < 2e-6,
                    "{rgb:?}: {got:?} vs {want:?}"
                );
            }
        }
        // The plan's key, #FF00AA: OKLab L 0.660, a 0.271, b −0.049 (§3.3).
        let key = oklab_from_srgb([255, 0, 170]);
        assert!((key[0] - 0.660).abs() < 0.001 && (key[1] - 0.271).abs() < 0.001);
        assert!((key[2] + 0.049).abs() < 0.001, "{key:?}");
        // ... and 0.104 from plasma_siphon_dome's nearest colour (§3.3 table, 5-bit bins).
        let d = oklab_distance(key, oklab_from_srgb([0xCE, 0x4E, 0xAA]));
        assert!((d - 0.100).abs() < 0.005, "{d}");
    }

    #[test]
    fn the_inverse_oklab_returns_every_byte_of_a_colour_grid() {
        for r in (0..=255_u8).step_by(15) {
            for g in (0..=255_u8).step_by(17) {
                for b in (0..=255_u8).step_by(51) {
                    let back = srgb_from_oklab(oklab_from_srgb([r, g, b]));
                    for (got, want) in back.iter().zip([r, g, b]) {
                        assert!(got.abs_diff(want) <= 1, "{:?} -> {back:?}", [r, g, b]);
                    }
                }
            }
        }
    }

    #[test]
    fn u2_no_host_transcendental_runs_in_the_production_code() {
        let source = include_str!("colour.rs");
        let tables = include_str!("colour_tables.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("the file has production code");
        for text in [production, tables] {
            for banned in [
                ".powf(",
                ".powi(",
                ".cbrt(",
                ".exp(",
                ".exp2(",
                ".ln(",
                ".log(",
                ".log2(",
                ".log10(",
                ".sin(",
                ".cos(",
                ".tan(",
                ".atan2(",
                ".hypot(",
                ".mul_add(",
                "f32::powf",
                "f64::powf",
                "f32::cbrt",
                "f64::cbrt",
            ] {
                assert!(!text.contains(banned), "`{banned}` in the colour code");
            }
        }
    }
}
