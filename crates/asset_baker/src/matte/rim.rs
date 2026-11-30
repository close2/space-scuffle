//! Edge refinement of a keyed frame's rim (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, Amendment 2, A2.3 to A2.5).
//!
//! # Responsibility
//! For one rim pixel `p` (`α₆(p) > 0` and depth `δ(p) ≤ despill_band_px`, where the depth is
//! the Chebyshev distance to the edge set `E = {α₆ < 255}`, capped at
//! `foreground_radius_px + 1`), [`refine_pixel`] samples a foreground from **donors**: unit
//! pixels of depth at least [`DONOR_MIN_DEPTH`] and at least `separation_min` from the key, in
//! the `(2·foreground_radius_px + 1)²` window centred on `p`. Each donor `Q` is fitted to the
//! observed colour `C` as a two-colour mix with the measured key `K₈` in encoded sRGB bytes
//! (`fit`); a fit is **acceptable** when the mix it predicts lies within `t₀ + rim_fit_margin`
//! of `C` in OKLab. Then:
//! - **Fitted** (an acceptable donor exists; the deepest, best-fitting, nearest, first in scan
//!   order wins): alpha `min(α₆, α_fit)` with `α_fit` snapped to 0 or 255 within the clip's
//!   noise along the donor-key line; colour unmixed in encoded values; key-ward chroma clamped
//!   to the donor's.
//! - **Unfitted** (donors exist, none acceptable): alpha `α₆`; colour unmixed in encoded values;
//!   key-ward chroma clamped to that of the donor with the smallest residual.
//! - **No donor**: alpha `α₆`; colour unmixed in encoded values; D-7's distance-scaled despill
//!   as WP-M2 built it.
//!
//! # How it fits
//! `refine::refine_frame` computes the depth of every pixel and calls [`refine_pixel`] for each
//! rim pixel after `alpha::frame_alpha`; it then pads. [`RimCounts`] reaches the contact sheet
//! and `matte_check` through `matte::KeyedClip`.
//!
//! # Invariants
//! - **Opacity only falls, and only on the rim:** a fitted alpha is `min(α₆, α_fit)`, every
//!   other rim pixel keeps `α₆`, and nothing outside the rim is read for change (A2.6).
//! - **A pixel equal to its donor stays opaque:** its fit is `α_fit = 255` (U-9, the F-1 guard
//!   at the rim).
//! - **Host-independent:** alpha, residual and selection are integer arithmetic (`fit`); the
//!   acceptance, the snap and the despill use only D-1's exact `f32` operations and tables.

pub(super) mod fit;

use super::alpha::{FrameMatte, PixelClass};
use super::measure::KeyMeasurement;
use super::spec::MatteSpec;
use crate::canonical_decode::colour::{oklab_distance, oklab_from_srgb, srgb_from_oklab};
use fit::Candidate;

/// The least depth of a donor: the layer at depth 1 touches the edge set and carries the mixed
/// fringe of the decode (A2.3).
pub const DONOR_MIN_DEPTH: u32 = 2;

/// Which case of A2.5 a pixel falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RimCase {
    /// Not a rim pixel: its bytes are not changed by the refinement.
    #[default]
    NotRim,
    /// An acceptable donor explained the pixel; alpha and colour come from the fit.
    Fitted,
    /// Donors exist but none explains the pixel (three-colour junctions, 4:2:0 chroma at a
    /// colour boundary); alpha stays `α₆`.
    Unfitted,
    /// No donor in the window (thin parts, wide translucent effects); alpha stays `α₆`.
    NoDonor,
}

/// How many rim pixels fell in each case of A2.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RimCounts {
    /// Fitted rim pixels.
    pub fitted: u64,
    /// Unfitted rim pixels.
    pub unfitted: u64,
    /// Rim pixels without a donor.
    pub no_donor: u64,
}

impl RimCounts {
    /// Counts one pixel of `case` (a pixel that is not on the rim is not counted).
    pub fn add(&mut self, case: RimCase) {
        match case {
            RimCase::NotRim => {}
            RimCase::Fitted => self.fitted += 1,
            RimCase::Unfitted => self.unfitted += 1,
            RimCase::NoDonor => self.no_donor += 1,
        }
    }

    /// Adds every count of `other`.
    pub fn merge(&mut self, other: Self) {
        self.fitted += other.fitted;
        self.unfitted += other.unfitted;
        self.no_donor += other.no_donor;
    }

    /// All rim pixels counted.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.fitted + self.unfitted + self.no_donor
    }
}

/// Everything [`refine_pixel`] reads of one frame.
pub(super) struct RimFrame<'a> {
    /// The observed frame's raw RGBA bytes, before any change.
    pub raw: &'a [u8],
    /// Width and height in pixels.
    pub size: (usize, usize),
    /// The D-6 alpha, distances and classes.
    pub matte: &'a FrameMatte,
    /// Each pixel's depth, capped at `foreground_radius_px + 1`.
    pub depth: &'a [u32],
}

/// The clip constants of the refinement.
pub(super) struct RimConstants {
    /// The measured key as encoded bytes, `K₈`, quantised once per clip.
    key: [u8; 3],
    /// The measured key in OKLab.
    key_oklab: [f32; 3],
    /// The key's unit chroma direction `û`; `None` for a grey key, which has none.
    direction: Option<[f32; 2]>,
    /// `t₀`.
    ramp_start: f32,
    /// `t₀ + rim_fit_margin`.
    accept: f32,
    /// `separation_min`.
    separation_min: f32,
    /// `foreground_radius_px`.
    radius: usize,
}

impl RimConstants {
    /// The constants of a clip measured as `measurement` under `spec`.
    pub(super) fn new(measurement: &KeyMeasurement, spec: &MatteSpec) -> Self {
        let [_, a, b] = measurement.key_oklab;
        let chroma = (a * a + b * b).sqrt();
        Self {
            key: measurement.key_srgb(),
            key_oklab: measurement.key_oklab,
            direction: (chroma > 0.0).then(|| [a / chroma, b / chroma]),
            ramp_start: measurement.ramp_start,
            accept: measurement.ramp_start + spec.rim_fit_margin,
            separation_min: spec.separation_min,
            radius: spec.foreground_radius_px as usize,
        }
    }
}

/// The refined pixel: its case and its straight RGBA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RimPixel {
    /// The case of A2.5.
    pub case: RimCase,
    /// Encoded colour and straight alpha.
    pub rgba: [u8; 4],
}

impl RimFrame<'_> {
    fn rgb(&self, index: usize) -> [u8; 3] {
        [
            self.raw[4 * index],
            self.raw[4 * index + 1],
            self.raw[4 * index + 2],
        ]
    }

    fn is_donor(&self, index: usize, constants: &RimConstants) -> bool {
        self.matte.class[index] == PixelClass::Unit
            && self.depth[index] >= DONOR_MIN_DEPTH
            && self.matte.distance[index] >= constants.separation_min
    }
}

/// The best acceptable donor and the best donor by residual of the rim pixel `index`.
fn select(
    frame: &RimFrame<'_>,
    constants: &RimConstants,
    index: usize,
) -> (Option<Candidate>, Option<Candidate>) {
    let (width, height) = frame.size;
    let (x, y) = (index % width, index / width);
    let observed = frame.rgb(index);
    let observed_lab = oklab_from_srgb(observed);
    let radius = constants.radius;
    let (mut best, mut nearest): (Option<Candidate>, Option<Candidate>) = (None, None);
    for wy in y.saturating_sub(radius)..=(y + radius).min(height - 1) {
        for wx in x.saturating_sub(radius)..=(x + radius).min(width - 1) {
            let donor = wy * width + wx;
            if !frame.is_donor(donor, constants) {
                continue;
            }
            let Some(fit) = fit::fit(observed, frame.rgb(donor), constants.key) else {
                continue;
            };
            let reach = u32::try_from(wx.abs_diff(x).max(wy.abs_diff(y))).unwrap_or(u32::MAX);
            let candidate = Candidate {
                index: donor,
                depth: frame.depth[donor],
                reach,
                fit,
            };
            if nearest.is_none_or(|n| candidate.better_unfitted(&n)) {
                nearest = Some(candidate);
            }
            if best.is_none_or(|b| candidate.better_fit(&b)) {
                let predicted = fit::mix(frame.rgb(donor), constants.key, fit.alpha);
                let residual = oklab_distance(observed_lab, oklab_from_srgb(predicted));
                if residual <= constants.accept {
                    best = Some(candidate);
                }
            }
        }
    }
    (best, nearest)
}

/// `α_fit` snapped to the noise floor (A2.4): with `s = t₀ / d(Q)`, at least `255·(1 − s)`
/// becomes 255 and at most `255·s` becomes 0.
fn snap(alpha_fit: i64, donor_distance: f32, ramp_start: f32) -> u8 {
    let alpha = u8::try_from(alpha_fit.clamp(0, 255)).unwrap_or(u8::MAX);
    let share = ramp_start / donor_distance;
    let full = f32::from(u8::MAX);
    if f32::from(alpha) >= full * (1.0 - share) {
        u8::MAX
    } else if f32::from(alpha) <= full * share {
        0
    } else {
        alpha
    }
}

/// The refinement of the rim pixel `index` (see the module docs). `alpha6` is its D-6 alpha.
pub(super) fn refine_pixel(
    frame: &RimFrame<'_>,
    constants: &RimConstants,
    index: usize,
) -> RimPixel {
    let alpha6 = frame.matte.alpha[index];
    let observed = frame.rgb(index);
    let (best, nearest) = select(frame, constants, index);
    let (case, alpha, limit) = match (best, nearest) {
        (Some(best), _) => {
            let fitted = snap(
                best.fit.alpha,
                frame.matte.distance[best.index],
                constants.ramp_start,
            );
            (RimCase::Fitted, alpha6.min(fitted), Some(best.index))
        }
        (None, Some(nearest)) => (RimCase::Unfitted, alpha6, Some(nearest.index)),
        (None, None) => (RimCase::NoDonor, alpha6, None),
    };
    let unmixed = fit::unmix(observed, constants.key, alpha);
    let colour = if alpha == 0 {
        unmixed
    } else {
        match limit {
            Some(donor) => despill_to_donor(unmixed, frame.rgb(donor), constants),
            None => despill_scaled(unmixed, constants),
        }
    };
    let [r, g, b] = colour;
    RimPixel {
        case,
        rgba: [r, g, b, alpha],
    }
}

/// The key-ward chroma `κ = (a, b)·û` of an OKLab colour.
fn keyward(lab: [f32; 3], direction: [f32; 2]) -> f32 {
    lab[1] * direction[0] + lab[2] * direction[1]
}

/// `colour` with `amount·û` taken from its OKLab chroma, or `colour` itself when nothing is
/// taken.
fn remove(colour: [u8; 3], mut lab: [f32; 3], amount: f32, direction: [f32; 2]) -> [u8; 3] {
    if amount <= 0.0 {
        return colour;
    }
    lab[1] -= amount * direction[0];
    lab[2] -= amount * direction[1];
    srgb_from_oklab(lab)
}

/// A2.5's despill of a fitted or unfitted pixel: key-ward chroma above the donor's
/// `λ = max(0, κ(Q))` is removed, with no distance scale.
fn despill_to_donor(colour: [u8; 3], donor: [u8; 3], constants: &RimConstants) -> [u8; 3] {
    let Some(direction) = constants.direction else {
        return colour;
    };
    let lab = oklab_from_srgb(colour);
    let limit = keyward(oklab_from_srgb(donor), direction).max(0.0);
    remove(colour, lab, keyward(lab, direction) - limit, direction)
}

/// D-7's despill as WP-M2 built it, for a pixel without a donor: the positive key-ward chroma,
/// scaled by `clamp(1 − d / separation_min, 0, 1)` with `d` the colour's distance to the key.
fn despill_scaled(colour: [u8; 3], constants: &RimConstants) -> [u8; 3] {
    let Some(direction) = constants.direction else {
        return colour;
    };
    let lab = oklab_from_srgb(colour);
    let distance = oklab_distance(lab, constants.key_oklab);
    let scale = (1.0 - distance / constants.separation_min).clamp(0.0, 1.0);
    let along = keyward(lab, direction);
    if along <= 0.0 {
        return colour;
    }
    remove(colour, lab, scale * along, direction)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::fit::{fit, mix, round_div, unmix, Candidate, Fit};

    /// U-10: hand-computed fits. Key `(255, 0, 170)`.
    #[test]
    fn u10_the_integer_fit_matches_hand_computed_values() {
        let key = [255, 0, 170];
        // Grey 128 donor; observed exactly half way in encoded values, rounded.
        // v = (−127, 128, −42), vv = 16129 + 16384 + 1764 = 34277.
        // C = (191, 64, 149): w = (−64, 64, −21), wv = 8128 + 8192 + 882 = 17202, ww = 8633.
        // α = ⌊(510·17202 + 34277) / 68554⌋ = ⌊8807297 / 68554⌋ = 128.
        // residual = 8633·34277 − 17202·(34404 − 17202) = 295913341 − 295908804 = 4537.
        assert_eq!(
            fit([191, 64, 149], [128, 128, 128], key),
            Some(Fit {
                alpha: 128,
                residual: 4537,
                vv: 34277
            })
        );
        // The donor itself: α 255, residual 0.
        assert_eq!(
            fit([128, 128, 128], [128, 128, 128], key),
            Some(Fit {
                alpha: 255,
                residual: 0,
                vv: 34277
            })
        );
        // A colour on the far side of the key: a clamps to 0, residual = ww·vv.
        // Donor (255, 100, 170): v = (0, 100, 0), vv = 10000; C = (255, 0, 200): w = (0, 0, 30),
        // wv = 0, ww = 900 → α 0, residual 9_000_000.
        assert_eq!(
            fit([255, 0, 200], [255, 100, 170], key),
            Some(Fit {
                alpha: 0,
                residual: 9_000_000,
                vv: 10_000
            })
        );
        assert_eq!(fit([1, 2, 3], key, key), None);
        assert_eq!(round_div(5, 2), 3);
        assert_eq!(round_div(-5, 2), -2);
        assert_eq!(round_div(-7, 2), -3);
        assert_eq!(mix([128, 128, 128], key, 128), [191, 64, 149]);
        assert_eq!(unmix([191, 64, 149], key, 128), [128, 128, 128]);
        assert_eq!(unmix([191, 64, 149], key, 255), [191, 64, 149]);
    }

    fn candidate(index: usize, depth: u32, reach: u32, residual: i64, vv: i64) -> Candidate {
        Candidate {
            index,
            depth,
            reach,
            fit: Fit {
                alpha: 0,
                residual,
                vv,
            },
        }
    }

    /// U-10: the order is depth, then the exact residual, then distance, then scan index; the
    /// unfitted order puts the residual first.
    #[test]
    fn u10_ties_break_by_depth_residual_distance_and_scan_index() {
        let deep = candidate(9, 4, 3, 300, 100);
        let shallow = candidate(1, 2, 1, 0, 100);
        assert!(deep.better_fit(&shallow) && !shallow.better_fit(&deep));
        assert!(shallow.better_unfitted(&deep));
        // 2/3 < 3/4 exactly, though the numerators order the other way.
        let two_thirds = candidate(5, 3, 1, 200, 300);
        let three_quarters = candidate(4, 3, 1, 150, 200);
        assert!(two_thirds.better_fit(&three_quarters));
        // Equal residual as rationals (1/2 and 2/4): the nearer wins, then the first.
        let near = candidate(7, 3, 1, 1, 2);
        let far = candidate(2, 3, 2, 2, 4);
        assert!(near.better_fit(&far) && !far.better_fit(&near));
        let first = candidate(2, 3, 1, 2, 4);
        assert!(first.better_fit(&near) && !near.better_fit(&first));
        assert!(!first.better_fit(&first), "a strict order");
    }

    /// U-10: the alpha, residual and order of the fit use no floating point (the acceptance and
    /// the snap, in `rim.rs`, do, with D-1's exact operations).
    #[test]
    fn u10_the_fit_holds_no_float() {
        let source = include_str!("rim/fit.rs");
        let code: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for word in ["f32", "f64", "powf", "sqrt", "as f"] {
            assert!(!code.contains(word), "rim/fit.rs uses {word}");
        }
    }
}
