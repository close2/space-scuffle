//! The integer two-colour fit of one rim pixel against one donor (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, Amendment 2, A2.4), and the
//! total order that selects among donors.
//!
//! # Responsibility
//! [`fit`] projects the observed colour `C` onto the line from the measured key `K₈` to a donor
//! `Q`, all in encoded sRGB bytes: with `w = C − K₈` and `v = Q − K₈`, the projection
//! `a = clamp(w·v, 0, v·v)` gives `α_fit = round(255·a / v·v)` and the squared residual times
//! `v·v`, `w·w·v·v − a·(2·w·v − a)`. [`Candidate::better_fit`] and
//! [`Candidate::better_unfitted`] order candidates by depth, residual (an exact rational,
//! compared by cross-multiplication in `i128`), Chebyshev distance and scan index.
//! [`mix`] and [`unmix`] are the encoded-space compositing model and its inverse.
//!
//! # How it fits
//! `rim` calls these for every candidate donor of a rim pixel; the acceptance test and the snap,
//! which need OKLab, stay in `rim`.
//!
//! # Invariants
//! - **No floating point.** Every value here is an integer: alpha, residual and order are exact
//!   on every host. A unit test of `rim` reads this file and fails if a float type appears
//!   (U-10).
//! - Every product stays far inside `i64`: components lie in `−255..=255`, so `v·v`, `w·v` and
//!   `w·w` are at most `195,075` in size and the residual numerator below `2⁴¹`.

use std::cmp::Ordering;

/// The largest byte value, as the integer type of the fit.
const FULL: i64 = 255;

/// `round(numerator / denominator)` for a positive denominator, halves rounded up.
#[must_use]
pub fn round_div(numerator: i64, denominator: i64) -> i64 {
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

/// The integer fit of one observed colour against one donor (A2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    /// `round(255·a / vv)`, `0..=255`.
    pub alpha: i64,
    /// The squared residual times `vv`: `ww·vv − a·(2·wv − a)`, never negative.
    pub residual: i64,
    /// `vv = v·v`, positive.
    pub vv: i64,
}

/// The difference `colour − key` per channel.
#[must_use]
pub fn offset(colour: [u8; 3], key: [u8; 3]) -> [i64; 3] {
    [0, 1, 2].map(|c| i64::from(colour[c]) - i64::from(key[c]))
}

/// The fit of the observed colour `observed` against the donor `donor` on the key `key`, all
/// encoded sRGB bytes; `None` when the donor equals the key (no line to project on).
#[must_use]
pub fn fit(observed: [u8; 3], donor: [u8; 3], key: [u8; 3]) -> Option<Fit> {
    let w = offset(observed, key);
    let v = offset(donor, key);
    let dot = |p: [i64; 3], q: [i64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let (vv, wv, ww) = (dot(v, v), dot(w, v), dot(w, w));
    if vv == 0 {
        return None;
    }
    let a = wv.clamp(0, vv);
    Some(Fit {
        alpha: (2 * FULL * a + vv) / (2 * vv),
        residual: ww * vv - a * (2 * wv - a),
        vv,
    })
}

/// The encoded mix `K₈ + round(alpha·(Q − K₈)/255)` of a donor `donor` at `alpha` (0 to 255)
/// over the key `key`.
#[must_use]
pub fn mix(donor: [u8; 3], key: [u8; 3], alpha: i64) -> [u8; 3] {
    let v = offset(donor, key);
    [0, 1, 2].map(|c| to_byte(i64::from(key[c]) + round_div(alpha * v[c], FULL)))
}

/// The encoded unmix `clamp(K₈ + round((C − K₈)·255/alpha))` of the observed colour at
/// `alpha` (1 to 255) over the key: the straight colour that, mixed over the key at `alpha`,
/// gives `observed` back within rounding. `alpha` 255 returns `observed`.
#[must_use]
pub fn unmix(observed: [u8; 3], key: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == u8::MAX || alpha == 0 {
        return observed;
    }
    let w = offset(observed, key);
    let alpha = i64::from(alpha);
    [0, 1, 2].map(|c| to_byte(i64::from(key[c]) + round_div(w[c] * FULL, alpha)))
}

/// The gamut floor `α_g(C) = ⌈255 · max_c (C_c − K₈,c) / (B_c − K₈,c)⌉` of an observed colour
/// over the key (Amendment 3, A3.5), with `B_c` 255 where `C_c > K₈,c` and 0 where
/// `C_c < K₈,c`, and a channel equal to the key's skipped: the least alpha at which the
/// compositing model `C = αF + (1 − α)K` has an in-gamut `F`. In exact integers, `0..=255`.
#[must_use]
pub fn gamut_floor(observed: [u8; 3], key: [u8; 3]) -> i64 {
    (0..3)
        .map(|c| {
            let (seen, back) = (i64::from(observed[c]), i64::from(key[c]));
            let (rise, room) = if seen > back {
                (seen - back, FULL - back)
            } else {
                (back - seen, back)
            };
            if rise == 0 || room == 0 {
                0
            } else {
                (FULL * rise + room - 1) / room
            }
        })
        .max()
        .unwrap_or(0)
}

/// `value` clamped to a byte.
fn to_byte(value: i64) -> u8 {
    u8::try_from(value.clamp(0, FULL)).unwrap_or(u8::MAX)
}

/// One donor of a rim pixel with its fit and its order keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// The donor's scan index.
    pub index: usize,
    /// The donor's depth (capped Chebyshev distance to the edge set).
    pub depth: u32,
    /// The Chebyshev distance from the rim pixel to the donor.
    pub reach: u32,
    /// The fit.
    pub fit: Fit,
}

impl Candidate {
    /// Compares the residuals `residual / vv` of two candidates exactly.
    fn residual_order(&self, other: &Self) -> Ordering {
        let left = i128::from(self.fit.residual) * i128::from(other.fit.vv);
        let right = i128::from(other.fit.residual) * i128::from(self.fit.vv);
        left.cmp(&right)
    }

    /// Whether `self` precedes `other` among acceptable donors: larger depth, then smaller
    /// residual, then smaller reach, then lower scan index (A2.4's selection).
    #[must_use]
    pub fn better_fit(&self, other: &Self) -> bool {
        other
            .depth
            .cmp(&self.depth)
            .then_with(|| self.residual_order(other))
            .then_with(|| self.reach.cmp(&other.reach))
            .then_with(|| self.index.cmp(&other.index))
            == Ordering::Less
    }

    /// Whether `self` precedes `other` as the despill reference of an unfitted pixel: smaller
    /// residual, then larger depth, then smaller reach, then lower scan index (A2.5).
    #[must_use]
    pub fn better_unfitted(&self, other: &Self) -> bool {
        self.residual_order(other)
            .then_with(|| other.depth.cmp(&self.depth))
            .then_with(|| self.reach.cmp(&other.reach))
            .then_with(|| self.index.cmp(&other.index))
            == Ordering::Less
    }
}
