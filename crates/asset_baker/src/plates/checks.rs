//! The measured import checks P-3 and P-5 to P-7 of a plate set (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-4).
//!
//! # Responsibility
//! [`CheckAccumulator`] collects, frame by frame, what the checks need: OKLab distances to the
//! fitted backdrop as histograms (band pixels for the noise, transparent pixels for P-5, kept
//! pixels far from the silhouette for P-6) and each frame's opaque share (P-7).
//! [`CheckAccumulator::finish`] turns them into [`PlatesChecks`], the integer figures provenance
//! keeps, and [`PlatesChecks::verdict`] compares them with the limits of `media_style.ron`.
//!
//! # How it fits
//! [`super::bake_plated_clip`] and `asset_baker plates verify` feed every source frame, not only
//! the kept ones, after the backdrop fit is smoothed.
//!
//! # Invariants
//! - Distances are binned at 1/10000 of an OKLab unit, so the noise floor and the shares come
//!   from integer counts and print the same on every host.
//! - The silhouette (alpha ≥ `silhouette_alpha`) is dilated by a square of side
//!   `2·haze_reach_px + 1` (Chebyshev distance), by separable running counts.

use super::backdrop::{Backdrop, MAD_TO_SIGMA};
use super::{PlatesError, PlatesSpec};
use crate::canonical_decode::colour::{oklab_distance, oklab_from_linear, srgb_to_linear};
use serde::{Deserialize, Serialize};

/// Histogram bins per OKLab unit.
pub const BINS_PER_UNIT: u32 = 10_000;

/// Number of bins: distances of 1 and beyond share the last.
const BIN_COUNT: usize = BINS_PER_UNIT as usize + 1;

/// Parts per million, the unit of the recorded shares.
const PPM: u64 = 1_000_000;

/// The figures of P-3 and P-5 to P-7 for one plate set, as provenance records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatesChecks {
    /// P-3: the largest channel difference between the baker's backdrop and the tool's, in
    /// sRGB steps.
    pub backdrop_delta_srgb8: u32,
    /// The baker's noise floor: median + `noise_k`·σ of the band's OKLab distances, in
    /// thousandths.
    pub noise_milli: u32,
    /// P-5: share of transparent pixels farther than `max(noise·k_far, far_min)` from the
    /// backdrop, ppm.
    pub far_transparent_ppm: u32,
    /// P-6: share of kept pixels that lie outside the dilated silhouette within the backdrop's
    /// noise, ppm.
    pub kept_backdrop_ppm: u32,
    /// P-7: the smallest per-frame opaque share, per mille.
    pub coverage_min_permille: u32,
    /// P-7: the largest per-frame opaque share, per mille.
    pub coverage_max_permille: u32,
}

/// Running counts of the checks over the frames of one clip.
#[derive(Debug, Clone)]
pub struct CheckAccumulator {
    band: Vec<u64>,
    transparent: Vec<u64>,
    far_kept: Vec<u64>,
    transparent_total: u64,
    kept_total: u64,
    coverage_permille: Vec<u32>,
}

impl Default for CheckAccumulator {
    fn default() -> Self {
        Self {
            band: vec![0; BIN_COUNT],
            transparent: vec![0; BIN_COUNT],
            far_kept: vec![0; BIN_COUNT],
            transparent_total: 0,
            kept_total: 0,
            coverage_permille: Vec::new(),
        }
    }
}

/// The bin of OKLab distance `d`.
fn bin(d: f32) -> usize {
    // `as` saturates and maps NaN to 0, the same on every host.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = (f64::from(d) * f64::from(BINS_PER_UNIT) + 0.5) as usize;
    index.min(BIN_COUNT - 1)
}

/// The silhouette of `alpha` dilated by a square of radius `radius`.
#[must_use]
pub fn dilated_silhouette(
    alpha: &[u8],
    (width, height): (u32, u32),
    threshold: u8,
    radius: u32,
) -> Vec<bool> {
    let (w, h, r) = (width as usize, height as usize, radius as usize);
    let mut horizontal = vec![false; w * h];
    for y in 0..h {
        let row = &alpha[y * w..(y + 1) * w];
        let mut prefix = vec![0_u32; w + 1];
        for (x, a) in row.iter().enumerate() {
            prefix[x + 1] = prefix[x] + u32::from(*a >= threshold);
        }
        for x in 0..w {
            let (lo, hi) = (x.saturating_sub(r), (x + r + 1).min(w));
            horizontal[y * w + x] = prefix[hi] > prefix[lo];
        }
    }
    let mut out = vec![false; w * h];
    let mut prefix = vec![0_u32; h + 1];
    for x in 0..w {
        for y in 0..h {
            prefix[y + 1] = prefix[y] + u32::from(horizontal[y * w + x]);
        }
        for y in 0..h {
            let (lo, hi) = (y.saturating_sub(r), (y + r + 1).min(h));
            out[y * w + x] = prefix[hi] > prefix[lo];
        }
    }
    out
}

impl CheckAccumulator {
    /// Adds one frame: its decoded `rgb`, its plate `alpha` and its smoothed `backdrop`.
    pub fn add_frame(&mut self, rgb: &[u8], alpha: &[u8], backdrop: &Backdrop, spec: &PlatesSpec) {
        let size = (backdrop.width, backdrop.height);
        let dilated = dilated_silhouette(alpha, size, spec.silhouette_alpha, spec.haze_reach_px);
        let border = spec.border_px.min(size.0 / 2).min(size.1 / 2);
        let stride = spec.band_stride.max(1);
        let mut opaque = 0_u64;
        for (index, &a) in alpha.iter().enumerate() {
            let index32 = u32::try_from(index).unwrap_or(u32::MAX);
            let (x, y) = (index32 % size.0, index32 / size.0);
            opaque += u64::from(a >= spec.opaque_alpha);
            let in_band =
                (x < border || x >= size.0 - border || y < border || y >= size.1 - border)
                    && x % stride == 0
                    && y % stride == 0;
            let needed = a == 0 || (!dilated[index]);
            if !needed {
                continue;
            }
            let decoded = [rgb[3 * index], rgb[3 * index + 1], rgb[3 * index + 2]];
            let surface = backdrop.at(x, y).map(|v| {
                #[allow(clippy::cast_possible_truncation)]
                let narrowed = v as f32;
                narrowed
            });
            let d = oklab_distance(
                oklab_from_linear(decoded.map(srgb_to_linear)),
                oklab_from_linear(surface),
            );
            if a == 0 {
                self.transparent[bin(d)] += 1;
                self.transparent_total += 1;
                if in_band {
                    self.band[bin(d)] += 1;
                }
            } else {
                self.far_kept[bin(d)] += 1;
            }
        }
        self.kept_total += alpha.iter().filter(|a| **a > 0).count() as u64;
        let total = alpha.len().max(1) as u64;
        self.coverage_permille
            .push(u32::try_from(opaque * 1000 / total).unwrap_or(u32::MAX));
    }

    /// The figures, given the tool's backdrop and the baker's mean centre backdrop (sRGB).
    ///
    /// # Errors
    /// [`PlatesError::BackdropFit`] when no band pixel was transparent in any frame.
    pub fn finish(
        &self,
        tool_srgb8: [u8; 3],
        baker_srgb8: [u8; 3],
        spec: &PlatesSpec,
    ) -> Result<PlatesChecks, PlatesError> {
        let band_total: u64 = self.band.iter().sum();
        if band_total == 0 {
            return Err(PlatesError::BackdropFit {
                frame: 0,
                reason: "no transparent band pixel in any frame".into(),
            });
        }
        let median = quantile_bin(&self.band, band_total);
        let mut deviations = vec![0_u64; BIN_COUNT];
        for (index, count) in self.band.iter().enumerate() {
            deviations[index.abs_diff(median)] += count;
        }
        let mad = quantile_bin(&deviations, band_total);
        let noise_bins = bins_f64(median) + f64::from(spec.noise_k) * MAD_TO_SIGMA * bins_f64(mad);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let noise_bin = (noise_bins + 0.5) as usize;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let far_bin = (noise_bins * f64::from(spec.k_far))
            .max(f64::from(spec.far_min) * f64::from(BINS_PER_UNIT))
            .round_ties_even() as usize;
        let far: u64 = self.transparent.iter().skip(far_bin + 1).sum();
        let near_kept: u64 = self.far_kept.iter().take(noise_bin + 1).sum();
        let share =
            |count: u64, total: u64| u32::try_from(count * PPM / total.max(1)).unwrap_or(u32::MAX);
        let delta = tool_srgb8
            .iter()
            .zip(baker_srgb8)
            .map(|(a, b)| u32::from(a.abs_diff(b)))
            .max()
            .unwrap_or(0);
        Ok(PlatesChecks {
            backdrop_delta_srgb8: delta,
            noise_milli: u32::try_from(noise_bin / 10).unwrap_or(u32::MAX),
            far_transparent_ppm: share(far, self.transparent_total),
            kept_backdrop_ppm: share(near_kept, self.kept_total),
            coverage_min_permille: self.coverage_permille.iter().copied().min().unwrap_or(0),
            coverage_max_permille: self.coverage_permille.iter().copied().max().unwrap_or(0),
        })
    }
}

impl CheckAccumulator {
    /// For each distance in thousandths of `milli`, the share in ppm of transparent pixels
    /// farther than it from the backdrop: the profile the limits of P-5 are chosen from (WP0).
    #[must_use]
    pub fn transparent_profile(&self, milli: &[u32]) -> Vec<(u32, u32)> {
        milli
            .iter()
            .map(|m| {
                let from = (*m as usize) * (BINS_PER_UNIT as usize) / 1000;
                let far: u64 = self.transparent.iter().skip(from + 1).sum();
                let ppm = far * PPM / self.transparent_total.max(1);
                (*m, u32::try_from(ppm).unwrap_or(u32::MAX))
            })
            .collect()
    }
}

/// A bin index (at most [`BIN_COUNT`]) as `f64`, exactly.
fn bins_f64(bin: usize) -> f64 {
    f64::from(u32::try_from(bin).unwrap_or(u32::MAX))
}

/// The lower median bin of a histogram holding `total` counts.
fn quantile_bin(histogram: &[u64], total: u64) -> usize {
    let target = total.div_ceil(2);
    let mut seen = 0;
    for (index, count) in histogram.iter().enumerate() {
        seen += count;
        if seen >= target {
            return index;
        }
    }
    histogram.len() - 1
}

/// Which check a set of figures fails first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckFailure {
    /// P-3 backdrop agreement.
    BackdropAgreement,
    /// P-5 transparent means backdrop.
    FarTransparent,
    /// P-6 backdrop means transparent.
    KeptBackdrop,
    /// P-7 coverage.
    Coverage,
}

impl PlatesChecks {
    /// The checks these figures fail, in the order P-3, P-5, P-6, P-7 (empty when all pass).
    #[must_use]
    pub fn failures(&self, spec: &PlatesSpec) -> Vec<CheckFailure> {
        let mut failures = Vec::new();
        if self.backdrop_delta_srgb8 > u32::from(spec.backdrop_agreement) {
            failures.push(CheckFailure::BackdropAgreement);
        }
        if self.far_transparent_ppm > spec.max_far_transparent_ppm {
            failures.push(CheckFailure::FarTransparent);
        }
        if self.kept_backdrop_ppm > spec.max_kept_backdrop_ppm {
            failures.push(CheckFailure::KeptBackdrop);
        }
        if self.coverage_min_permille < spec.coverage_min_permille
            || self.coverage_max_permille > spec.coverage_max_permille
        {
            failures.push(CheckFailure::Coverage);
        }
        failures
    }

    /// `Ok` when every check passes, else the typed refusal of the first that fails, carrying
    /// the measured figures and the limit.
    ///
    /// # Errors
    /// [`PlatesError::BackdropDisagrees`], [`PlatesError::FarTransparent`],
    /// [`PlatesError::KeptBackdrop`] or [`PlatesError::Coverage`].
    pub fn verdict(&self, spec: &PlatesSpec, clip: &str) -> Result<(), PlatesError> {
        let clip = clip.to_string();
        match self.failures(spec).first() {
            None => Ok(()),
            Some(CheckFailure::BackdropAgreement) => Err(PlatesError::BackdropDisagrees {
                clip,
                delta: self.backdrop_delta_srgb8,
                limit: u32::from(spec.backdrop_agreement),
            }),
            Some(CheckFailure::FarTransparent) => Err(PlatesError::FarTransparent {
                clip,
                ppm: self.far_transparent_ppm,
                limit: spec.max_far_transparent_ppm,
            }),
            Some(CheckFailure::KeptBackdrop) => Err(PlatesError::KeptBackdrop {
                clip,
                ppm: self.kept_backdrop_ppm,
                limit: spec.max_kept_backdrop_ppm,
            }),
            Some(CheckFailure::Coverage) => Err(PlatesError::Coverage {
                clip,
                min: self.coverage_min_permille,
                max: self.coverage_max_permille,
                limits: (spec.coverage_min_permille, spec.coverage_max_permille),
            }),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn grey_frame(size: (u32, u32)) -> (Vec<u8>, Backdrop) {
        let backdrop = Backdrop::flat([f64::from(srgb_to_linear(128)); 3], size.0, size.1);
        (vec![128; (3 * size.0 * size.1) as usize], backdrop)
    }

    fn figures(rgb: &[u8], alpha: &[u8], backdrop: &Backdrop) -> PlatesChecks {
        let spec = PlatesSpec::for_tests();
        let mut acc = CheckAccumulator::default();
        acc.add_frame(rgb, alpha, backdrop, &spec);
        acc.finish([128; 3], [128; 3], &spec).unwrap()
    }

    #[test]
    fn a_clean_matte_passes_every_check() {
        let size = (64, 48);
        let (mut rgb, backdrop) = grey_frame(size);
        let mut alpha = vec![0; 64 * 48];
        for y in 16..32 {
            for x in 24..40 {
                let i = y * 64 + x;
                alpha[i] = 255;
                rgb[3 * i..3 * i + 3].copy_from_slice(&[200, 40, 40]);
            }
        }
        let checks = figures(&rgb, &alpha, &backdrop);
        assert_eq!(checks.far_transparent_ppm, 0);
        assert_eq!(checks.kept_backdrop_ppm, 0);
        assert_eq!(checks.failures(&PlatesSpec::for_tests()), vec![]);
    }

    #[test]
    fn each_check_refuses_its_case() {
        // U-P4 for P-3, P-5, P-6 and P-7.
        let spec = PlatesSpec::for_tests();
        let size = (64, 48);
        let (mut rgb, backdrop) = grey_frame(size);
        let mut alpha = vec![0; 64 * 48];
        for y in 16..32 {
            for x in 24..40 {
                alpha[y * 64 + x] = 255;
                rgb[3 * (y * 64 + x)..3 * (y * 64 + x) + 3].copy_from_slice(&[200, 40, 40]);
            }
        }
        // P-5: a red part of the subject cut away (transparent but far from the backdrop).
        let mut cut = rgb.clone();
        for x in 0..20 {
            cut[3 * (40 * 64 + x)..3 * (40 * 64 + x) + 3].copy_from_slice(&[200, 40, 40]);
        }
        let checks = figures(&cut, &alpha, &backdrop);
        assert!(matches!(
            checks.verdict(&spec, "c"),
            Err(PlatesError::FarTransparent { .. })
        ));
        // P-6: a floor of backdrop kept far from the subject.
        let mut floor = alpha.clone();
        for x in 0..64 {
            floor[47 * 64 + x] = 120;
        }
        let checks = figures(&rgb, &floor, &backdrop);
        assert!(matches!(
            checks.verdict(&spec, "c"),
            Err(PlatesError::KeptBackdrop { .. })
        ));
        // P-7: an empty frame of pure backdrop.
        let (empty_rgb, _) = grey_frame(size);
        let checks = figures(&empty_rgb, &vec![0; 64 * 48], &backdrop);
        assert!(matches!(
            checks.verdict(&spec, "c"),
            Err(PlatesError::Coverage { .. })
        ));
        // P-3: the tool's backdrop is another colour.
        let mut acc = CheckAccumulator::default();
        acc.add_frame(&rgb, &alpha, &backdrop, &spec);
        let checks = acc.finish([150, 128, 128], [128; 3], &spec).unwrap();
        assert!(matches!(
            checks.verdict(&spec, "c"),
            Err(PlatesError::BackdropDisagrees { delta: 22, .. })
        ));
    }

    #[test]
    fn dilation_is_a_square_of_the_given_radius() {
        let mut alpha = vec![0; 49];
        alpha[24] = 255;
        let dilated = dilated_silhouette(&alpha, (7, 7), 128, 2);
        let set: Vec<usize> = (0..49).filter(|i| dilated[*i]).collect();
        assert_eq!(set.len(), 25);
        assert!(dilated[8] && dilated[40] && !dilated[0]);
    }
}
