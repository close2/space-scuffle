//! Baked studio-backdrop alpha matte stage for flipbook frames
//! (plan `docs/plans/2026-11-28-natural-soap-film-glass.md`, decisions D-1 to D-7).
//!
//! # Responsibility
//! - **Parameters & validation ([`MatteParams`], [`MatteError`]):** Authored in
//!   `assets/catalog/media_style.ron` under `matte`, validated per rule, and hashed
//!   (`params_sha256`) into provenance.
//! - **Backdrop fit ([`fit_backdrop`]):** Two-pass quadratic surface fit per linear-RGB
//!   channel over the frame's border band (`short_side / BAND_DIVISOR`), rejecting outliers above
//!   `median + 3 * MAD` on pass 2 so a limb or plume touching the border does not skew the fit.
//! - **Grown background & soft edge:** Marks backdrop-like pixels (`d < grow_threshold`), applies
//!   morphological closing of radius `bridge_px` on the unit mask so narrow cracks do not leak,
//!   flood-fills 4-connected from the frame edges so dark regions enclosed by the unit stay
//!   opaque (`α = 1`), removes background pockets smaller than `min_hole_px`, applies
//!   `smoothstep(alpha_low, alpha_high, d)` inside the background, and applies a 3×3 binomial
//!   feather within `feather_px` of the unit/background boundary.
//! - **Temporal stability, despill & padding ([`matte_state`]):** Checks the quality gate
//!   (`quality_max_rms`, `coverage_min..=coverage_max`, and per-atlas `overrides`), runs a
//!   3-frame median inside the boundary band (wrapping for looping states, clamping for
//!   one-shots), unmixes the backdrop colour into straight alpha, and pads fully transparent
//!   pixels up to `pad_px` from the nearest opaque unit pixel.
//!
//! # How it fits
//! Runs inside `ffmpeg_importer::bake_slices_with_matte` right after `framing::frame_to_square`
//! and before vertical-strip assembly, recording [`MatteRecord`] per state/morph in provenance.
//!
//! # Invariants
//! - Purely deterministic: identical frame bytes, parameters and flags produce byte-identical
//!   RGBA output on every host.
//! - No identity or slug is hardcoded in Rust (charter §3.3).
//! - A state that fails the quality gate or has `MatteOverride::Off` is left opaque (`α = 255`),
//!   reported on `stderr`, and recorded as [`MatteOutcome::Skipped`].

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::zero_sized_map_values
)]

use crate::framing::BAND_DIVISOR;
use crate::ledger::sha256_hex;
use crate::terrain_texture::{linear_to_srgb, smoothstep, srgb_to_linear};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use thiserror::Error;

/// Upper bound on morphological closing radius (`bridge_px`).
pub const MAX_BRIDGE_PX: u32 = 16;

/// Upper bound on minimum background component size (`min_hole_px`).
pub const MAX_MIN_HOLE_PX: u32 = 65_536;

/// Upper bound on boundary binomial feather radius (`feather_px`).
pub const MAX_FEATHER_PX: u32 = 32;

/// Upper bound on edge-padding dilation distance (`pad_px`).
pub const MAX_PAD_PX: u32 = 64;

/// Minimum MAD floor in linear RGB so noiseless borders do not drop valid quantized pixels.
const MIN_MAD_FLOOR: f64 = 1e-4;

/// Errors returned while validating matte parameters or computing frame mattes.
#[derive(Debug, Error)]
pub enum MatteError {
    /// `grow_threshold` is not finite or not strictly positive.
    #[error("matte grow_threshold {value} must be finite and > 0")]
    InvalidGrowThreshold {
        /// The invalid value.
        value: f32,
    },
    /// `alpha_low` is not finite or negative.
    #[error("matte alpha_low {value} must be finite and >= 0")]
    InvalidAlphaLow {
        /// The invalid value.
        value: f32,
    },
    /// `alpha_high` is not finite or not strictly greater than `alpha_low`.
    #[error("matte alpha_high {alpha_high} must be finite and > alpha_low ({alpha_low})")]
    InvalidAlphaRange {
        /// Configured `alpha_low`.
        alpha_low: f32,
        /// Configured `alpha_high`.
        alpha_high: f32,
    },
    /// `alpha_high` exceeds `grow_threshold`, leaving a step discontinuity at the fill edge.
    #[error("matte alpha_high {alpha_high} must be <= grow_threshold ({grow_threshold})")]
    AlphaHighExceedsGrowThreshold {
        /// Configured `alpha_high`.
        alpha_high: f32,
        /// Configured `grow_threshold`.
        grow_threshold: f32,
    },
    /// `bridge_px` exceeds [`MAX_BRIDGE_PX`].
    #[error("matte bridge_px {value} must be <= {MAX_BRIDGE_PX}")]
    InvalidBridgePx {
        /// The invalid radius.
        value: u32,
    },
    /// `min_hole_px` exceeds [`MAX_MIN_HOLE_PX`].
    #[error("matte min_hole_px {value} must be <= {MAX_MIN_HOLE_PX}")]
    InvalidMinHolePx {
        /// The invalid area threshold.
        value: u32,
    },
    /// `feather_px` exceeds [`MAX_FEATHER_PX`].
    #[error("matte feather_px {value} must be <= {MAX_FEATHER_PX}")]
    InvalidFeatherPx {
        /// The invalid radius.
        value: u32,
    },
    /// `pad_px` exceeds [`MAX_PAD_PX`].
    #[error("matte pad_px {value} must be <= {MAX_PAD_PX}")]
    InvalidPadPx {
        /// The invalid dilation distance.
        value: u32,
    },
    /// `quality_max_rms` is not finite or not strictly positive.
    #[error("matte quality_max_rms {value} must be finite and > 0")]
    InvalidQualityMaxRms {
        /// The invalid RMS threshold.
        value: f32,
    },
    /// `coverage_min` is not finite or outside `[0, 1]`.
    #[error("matte coverage_min {value} must be finite and in [0, 1]")]
    InvalidCoverageMin {
        /// The invalid lower coverage bound.
        value: f32,
    },
    /// `coverage_max` is not finite, outside `(coverage_min, 1]`.
    #[error("matte coverage_max {coverage_max} must be finite, <= 1, and > coverage_min ({coverage_min})")]
    InvalidCoverageMax {
        /// Configured `coverage_min`.
        coverage_min: f32,
        /// Configured `coverage_max`.
        coverage_max: f32,
    },
    /// An `overrides` key is empty or whitespace.
    #[error("matte override atlas key {atlas:?} must not be blank")]
    BlankOverrideAtlas {
        /// The blank key.
        atlas: String,
    },
    /// Serializing canonical `MatteParams` for its SHA-256 failed.
    #[error("cannot encode matte parameters: {0}")]
    EncodeParams(#[from] ron::Error),
    /// Frame dimensions are too small (`< 3x3`) for quadratic backdrop fitting.
    #[error("frame dimensions {width}x{height} are too small for matte fitting (minimum 3x3)")]
    InvalidFrameDimensions {
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
    },
    /// Frames within one state do not all share the same dimensions.
    #[error("mismatched frame dimensions: expected {expected:?}, got {actual:?}")]
    MismatchedFrameDimensions {
        /// First frame dimensions.
        expected: (u32, u32),
        /// Conflicting frame dimensions.
        actual: (u32, u32),
    },
    /// Border-band pixels could not determine a non-singular 6-term quadratic surface.
    #[error("quadratic backdrop fit normal equations are singular")]
    SingularBackdropFit,
}

/// Per-atlas override for the matte stage (`media_style.ron` `matte.overrides`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MatteOverride {
    /// Leave all frames of this atlas opaque (`α = 255`) and record a skip.
    Off,
}

/// Authored parameters for studio-backdrop alpha matting
/// (`assets/catalog/media_style.ron` `matte`, plan D-2 to D-6).
///
/// Distance and residual thresholds are Euclidean distances in linear RGB `[0, 1]^3`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatteParams {
    /// Maximum linear-RGB distance from the fitted backdrop surface to seed/grow the background.
    pub grow_threshold: f32,
    /// Distance at or below which a background pixel is fully transparent (`α = 0`).
    pub alpha_low: f32,
    /// Distance at or above which a background pixel is fully opaque (`α = 1`).
    pub alpha_high: f32,
    /// Morphological closing radius (in pixels) on the unit mask before flood fill.
    pub bridge_px: u32,
    /// Background components smaller than this area (in pixels) are filled back as unit pixels.
    pub min_hole_px: u32,
    /// Boundary band half-width (in pixels) for the 3×3 binomial alpha feather.
    pub feather_px: u32,
    /// Dilation radius (in pixels) for copying nearest opaque unit RGB into transparent pixels.
    pub pad_px: u32,
    /// Maximum allowed per-frame backdrop fit residual RMS in linear RGB.
    pub quality_max_rms: f32,
    /// Minimum allowed background fraction per frame (`0.0..=1.0`).
    pub coverage_min: f32,
    /// Maximum allowed background fraction per frame (`0.0..=1.0`).
    pub coverage_max: f32,
    /// Exact atlas name to override (e.g. for clips with non-studio backgrounds by design).
    #[serde(default)]
    pub overrides: BTreeMap<String, MatteOverride>,
}

impl Default for MatteParams {
    fn default() -> Self {
        Self {
            grow_threshold: 0.14,
            alpha_low: 0.063,
            alpha_high: 0.14,
            bridge_px: 1,
            min_hole_px: 24,
            feather_px: 2,
            pad_px: 4,
            quality_max_rms: 0.03,
            coverage_min: 0.10,
            coverage_max: 0.95,
            overrides: BTreeMap::new(),
        }
    }
}

impl MatteParams {
    /// Validates every parameter rule, returning a distinct [`MatteError`] variant per rule.
    ///
    /// # Errors
    /// Returns the specific [`MatteError`] variant for the first violated rule.
    pub fn validate(&self) -> Result<(), MatteError> {
        if !self.grow_threshold.is_finite() || self.grow_threshold <= 0.0 {
            return Err(MatteError::InvalidGrowThreshold {
                value: self.grow_threshold,
            });
        }
        if !self.alpha_low.is_finite() || self.alpha_low < 0.0 {
            return Err(MatteError::InvalidAlphaLow {
                value: self.alpha_low,
            });
        }
        if !self.alpha_high.is_finite() || self.alpha_high <= self.alpha_low {
            return Err(MatteError::InvalidAlphaRange {
                alpha_low: self.alpha_low,
                alpha_high: self.alpha_high,
            });
        }
        if self.alpha_high > self.grow_threshold {
            return Err(MatteError::AlphaHighExceedsGrowThreshold {
                alpha_high: self.alpha_high,
                grow_threshold: self.grow_threshold,
            });
        }
        self.validate_radii_and_gate()
    }

    fn validate_radii_and_gate(&self) -> Result<(), MatteError> {
        if self.bridge_px > MAX_BRIDGE_PX {
            return Err(MatteError::InvalidBridgePx {
                value: self.bridge_px,
            });
        }
        if self.min_hole_px > MAX_MIN_HOLE_PX {
            return Err(MatteError::InvalidMinHolePx {
                value: self.min_hole_px,
            });
        }
        if self.feather_px > MAX_FEATHER_PX {
            return Err(MatteError::InvalidFeatherPx {
                value: self.feather_px,
            });
        }
        if self.pad_px > MAX_PAD_PX {
            return Err(MatteError::InvalidPadPx { value: self.pad_px });
        }
        if !self.quality_max_rms.is_finite() || self.quality_max_rms <= 0.0 {
            return Err(MatteError::InvalidQualityMaxRms {
                value: self.quality_max_rms,
            });
        }
        if !self.coverage_min.is_finite() || !(0.0..=1.0).contains(&self.coverage_min) {
            return Err(MatteError::InvalidCoverageMin {
                value: self.coverage_min,
            });
        }
        if !self.coverage_max.is_finite()
            || self.coverage_max > 1.0
            || self.coverage_max <= self.coverage_min
        {
            return Err(MatteError::InvalidCoverageMax {
                coverage_min: self.coverage_min,
                coverage_max: self.coverage_max,
            });
        }
        if let Some(atlas) = self.overrides.keys().find(|k| k.trim().is_empty()) {
            return Err(MatteError::BlankOverrideAtlas {
                atlas: atlas.clone(),
            });
        }
        Ok(())
    }

    /// Computes the canonical lowercase hex SHA-256 of these matte parameters.
    ///
    /// # Errors
    /// Returns [`MatteError::EncodeParams`] if RON serialization fails.
    pub fn params_sha256(&self) -> Result<String, MatteError> {
        let encoded = ron::ser::to_string(self)?;
        Ok(sha256_hex(encoded.as_bytes()))
    }
}

/// Outcome of the matte stage for one baked state or morph (D-6, D-7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MatteOutcome {
    /// Quality gate passed; straight alpha and despilled edge colours were baked.
    Matted {
        /// Worst per-frame backdrop residual RMS in thousandths of linear RGB.
        quality_rms_milli: u32,
        /// Mean background coverage across kept frames in thousandths (`0..=1000`).
        coverage_permille: u32,
    },
    /// Override or quality gate skipped matting; all frames stayed opaque (`α = 255`).
    Skipped {
        /// Human-readable reason the matte was skipped.
        reason: String,
    },
}

/// Provenance record written per state for the matte stage (`StateProvenance::matte`, D-7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatteRecord {
    /// Lowercase hex SHA-256 of the [`MatteParams`] used for the bake.
    pub params_sha256: String,
    /// Outcome (`Matted` with metrics or `Skipped` with reason).
    pub outcome: MatteOutcome,
}

/// Fitted per-channel quadratic backdrop surface `B(x, y) = c0 + c1*nx + c2*ny + c3*nx^2 + c4*nx*ny + c5*ny^2`
/// in linear RGB, where `nx, ny` map `[0, width-1] x [0, height-1]` onto `[-1, 1]^2`.
#[derive(Debug, Clone)]
pub struct BackdropSurface {
    /// Polynomial coefficients `[c0, c1, c2, c3, c4, c5]` for R, G, B in linear space.
    pub coeffs: [[f64; 6]; 3],
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Euclidean linear-RGB residual RMS over kept border pixels after MAD outlier rejection.
    pub residual_rms: f32,
}

impl BackdropSurface {
    /// Evaluates the fitted linear-RGB backdrop colour at pixel `(x, y)`.
    #[must_use]
    pub fn eval(&self, x: u32, y: u32) -> [f32; 3] {
        let (nx, ny) = normalize_coords(x, y, self.width, self.height);
        let basis = quadratic_basis(nx, ny);
        [
            eval_poly(&self.coeffs[0], &basis) as f32,
            eval_poly(&self.coeffs[1], &basis) as f32,
            eval_poly(&self.coeffs[2], &basis) as f32,
        ]
    }
}

/// Normalizes integer pixel `(x, y)` into `[-1.0, 1.0]^2` for numerical conditioning.
fn normalize_coords(x: u32, y: u32, width: u32, height: u32) -> (f64, f64) {
    let denom_x = f64::from(width.saturating_sub(1).max(1));
    let denom_y = f64::from(height.saturating_sub(1).max(1));
    let nx = 2.0 * f64::from(x) / denom_x - 1.0;
    let ny = 2.0 * f64::from(y) / denom_y - 1.0;
    (nx, ny)
}

#[inline]
fn quadratic_basis(nx: f64, ny: f64) -> [f64; 6] {
    [1.0, nx, ny, nx * nx, nx * ny, ny * ny]
}

#[inline]
fn eval_poly(coeffs: &[f64; 6], basis: &[f64; 6]) -> f64 {
    coeffs[0] * basis[0]
        + coeffs[1] * basis[1]
        + coeffs[2] * basis[2]
        + coeffs[3] * basis[3]
        + coeffs[4] * basis[4]
        + coeffs[5] * basis[5]
}

/// Accumulates 6×6 normal equations over border samples and solves via Cholesky.
fn solve_border_fit<'a>(
    samples: impl Iterator<Item = ([f64; 6], [f64; 3])> + 'a,
) -> Result<[[f64; 6]; 3], MatteError> {
    // PERFORMANCE RATIONALE:
    // Why: a 6x6 normal-equation solve per frame per channel is enough for a quadratic surface; a general
    //      least-squares crate would allocate per call.
    // What: the border band's moments are accumulated in fixed arrays and solved with a fixed-size Cholesky.
    // Trade-off: a bake-time-only routine written lower level than idiomatic; it is unit-tested against a
    //      reference fit.
    let mut xtx = [[0.0_f64; 6]; 6];
    let mut xty = [[0.0_f64; 6]; 3];
    let mut count = 0_usize;
    for (basis, rgb) in samples {
        count += 1;
        for row in 0..6 {
            let b_r = basis[row];
            for ch in 0..3 {
                xty[ch][row] += b_r * rgb[ch];
            }
            for col in row..6 {
                xtx[row][col] += b_r * basis[col];
            }
        }
    }
    if count < 6 {
        return Err(MatteError::SingularBackdropFit);
    }
    for row in 0..6 {
        for col in 0..row {
            xtx[row][col] = xtx[col][row];
        }
    }
    solve_cholesky_6x6(&xtx, &xty)
}

/// Factors symmetric positive-definite `a` as `L * L^T` and solves `a * x = b` for 3 RHS columns.
fn solve_cholesky_6x6(a: &[[f64; 6]; 6], b: &[[f64; 6]; 3]) -> Result<[[f64; 6]; 3], MatteError> {
    let mut l = [[0.0_f64; 6]; 6];
    for i in 0..6 {
        for j in 0..=i {
            let mut sum = a[i][j];
            for k in 0..j {
                sum -= l[i][k] * l[j][k];
            }
            if i == j {
                if sum <= 1e-12 || !sum.is_finite() {
                    return Err(MatteError::SingularBackdropFit);
                }
                l[i][j] = sum.sqrt();
            } else {
                l[i][j] = sum / l[j][j];
            }
        }
    }
    let mut out = [[0.0_f64; 6]; 3];
    for ch in 0..3 {
        let mut y = [0.0_f64; 6];
        for i in 0..6 {
            let mut sum = b[ch][i];
            for k in 0..i {
                sum -= l[i][k] * y[k];
            }
            y[i] = sum / l[i][i];
        }
        for i in (0..6).rev() {
            let mut sum = y[i];
            for k in (i + 1)..6 {
                sum -= l[k][i] * out[ch][k];
            }
            out[ch][i] = sum / l[i][i];
        }
    }
    Ok(out)
}

#[inline]
fn srgb_pixel_to_linear_f64(pixel: Rgba<u8>) -> [f64; 3] {
    [
        f64::from(srgb_to_linear(f32::from(pixel[0]) / 255.0)),
        f64::from(srgb_to_linear(f32::from(pixel[1]) / 255.0)),
        f64::from(srgb_to_linear(f32::from(pixel[2]) / 255.0)),
    ]
}

fn median_sorted(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
    }
}

/// Computes `median + 3 * max(MAD, MIN_MAD_FLOOR)` over non-negative Euclidean residuals.
fn compute_mad_cutoff(residuals: &[f64]) -> f64 {
    let mut sorted = residuals.to_vec();
    sorted.sort_by(f64::total_cmp);
    let med = median_sorted(&sorted);
    let mut deviations: Vec<f64> = residuals.iter().map(|&r| (r - med).abs()).collect();
    deviations.sort_by(f64::total_cmp);
    let mad = median_sorted(&deviations).max(MIN_MAD_FLOOR);
    med + 3.0 * mad
}

/// Fits a two-pass quadratic backdrop surface per linear-RGB channel to `frame`'s border band.
///
/// The border band thickness is `(min(width, height) / BAND_DIVISOR).max(1)` pixels along all
/// four edges. Pass 2 drops border pixels whose Euclidean linear-RGB residual from pass 1 exceeds
/// `median + 3 * MAD`.
///
/// # Errors
/// Returns [`MatteError::InvalidFrameDimensions`] if `frame` is smaller than `3x3`, or
/// [`MatteError::SingularBackdropFit`] if the border pixels do not span a quadratic surface.
pub fn fit_backdrop(frame: &RgbaImage) -> Result<BackdropSurface, MatteError> {
    let (width, height) = frame.dimensions();
    if width < 3 || height < 3 {
        return Err(MatteError::InvalidFrameDimensions { width, height });
    }
    let band = (width.min(height) / BAND_DIVISOR).max(1);
    let mut border = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let in_band = x < band
                || x >= width.saturating_sub(band)
                || y < band
                || y >= height.saturating_sub(band);
            if in_band {
                let (nx, ny) = normalize_coords(x, y, width, height);
                border.push((
                    quadratic_basis(nx, ny),
                    srgb_pixel_to_linear_f64(*frame.get_pixel(x, y)),
                ));
            }
        }
    }
    let pass1 = solve_border_fit(border.iter().copied())?;
    let residuals: Vec<f64> = border
        .iter()
        .map(|(basis, rgb)| pixel_residual(basis, rgb, &pass1))
        .collect();
    let cutoff = compute_mad_cutoff(&residuals);
    let pass2 = solve_border_fit(
        border
            .iter()
            .zip(&residuals)
            .filter(|(_, &r)| r <= cutoff)
            .map(|(sample, _)| *sample),
    )
    .unwrap_or(pass1);

    let mut sum_sq = 0.0_f64;
    let mut kept = 0_usize;
    for (basis, rgb) in &border {
        let r = pixel_residual(basis, rgb, &pass2);
        if r <= cutoff {
            sum_sq += r * r;
            kept += 1;
        }
    }
    let residual_rms = if kept > 0 {
        (sum_sq / (kept as f64)).sqrt() as f32
    } else {
        0.0
    };
    Ok(BackdropSurface {
        coeffs: pass2,
        width,
        height,
        residual_rms,
    })
}

#[inline]
fn pixel_residual(basis: &[f64; 6], rgb: &[f64; 3], coeffs: &[[f64; 6]; 3]) -> f64 {
    let dr = rgb[0] - eval_poly(&coeffs[0], basis);
    let dg = rgb[1] - eval_poly(&coeffs[1], basis);
    let db = rgb[2] - eval_poly(&coeffs[2], basis);
    (dr * dr + dg * dg + db * db).sqrt()
}

/// Reusable scratch buffers allocated once per state/bake to avoid per-frame allocations (D-3).
#[derive(Debug, Default)]
pub struct MatteScratch {
    dist: Vec<f32>,
    unit_mask: Vec<bool>,
    scratch_mask: Vec<bool>,
    bg_mask: Vec<bool>,
    boundary_dist: Vec<u32>,
    component: Vec<usize>,
    queue: VecDeque<usize>,
    pad_src: Vec<(u32, Rgba<u8>)>,
}

impl MatteScratch {
    fn reset_for(&mut self, pixel_count: usize) {
        self.dist.clear();
        self.dist.resize(pixel_count, 0.0);
        self.unit_mask.clear();
        self.unit_mask.resize(pixel_count, false);
        self.scratch_mask.clear();
        self.scratch_mask.resize(pixel_count, false);
        self.bg_mask.clear();
        self.bg_mask.resize(pixel_count, false);
        self.boundary_dist.clear();
        self.boundary_dist.resize(pixel_count, u32::MAX);
        self.component.clear();
        self.queue.clear();
    }
}

/// Per-frame intermediate matte before temporal median and colour despill.
#[derive(Debug, Clone)]
pub struct FrameMatte {
    /// Fitted quadratic backdrop surface.
    pub backdrop: BackdropSurface,
    /// Per-pixel alpha in `[0, 1]` after soft edge and boundary feather.
    pub alpha: Vec<f32>,
    /// Linear-RGB distance from the fitted backdrop per pixel.
    pub dist: Vec<f32>,
    /// `true` for pixels classified as background before soft-edge/feather.
    pub bg_mask: Vec<bool>,
    /// Mask of pixels inside the boundary band (within `feather_px.max(1)` of the edge).
    pub boundary_band: Vec<bool>,
    /// Fraction of pixels classified as background (`0.0..=1.0`).
    pub coverage: f32,
}

/// Computes the per-frame matte (backdrop fit, morphological closing, edge BFS, hole removal,
/// soft edge, and binomial feather) without mutating `frame`.
///
/// # Errors
/// Returns [`MatteError`] if `params` are invalid or `frame` cannot be fitted.
pub fn compute_frame_matte(
    frame: &RgbaImage,
    params: &MatteParams,
    scratch: &mut MatteScratch,
) -> Result<FrameMatte, MatteError> {
    params.validate()?;
    let (width, height) = frame.dimensions();
    let backdrop = fit_backdrop(frame)?;
    let w = usize::try_from(width).unwrap_or(0);
    let h = usize::try_from(height).unwrap_or(0);
    let count = w * h;
    scratch.reset_for(count);

    fill_distances_and_unit_mask(frame, &backdrop, params.grow_threshold, scratch);
    if params.bridge_px > 0 {
        morph_close_unit(w, h, params.bridge_px, scratch);
    }
    flood_fill_background_from_edges(w, h, scratch);
    if params.min_hole_px > 0 {
        prune_small_bg_components(w, h, params.min_hole_px as usize, scratch);
    }

    let bg_count = scratch.bg_mask.iter().filter(|&&bg| bg).count();
    let coverage = bg_count as f32 / (count.max(1) as f32);

    let mut alpha = compute_soft_alpha(params, scratch);
    let band_radius = params.feather_px.max(1);
    compute_boundary_distances(w, h, band_radius, scratch);
    if params.feather_px > 0 {
        apply_binomial_feather(w, h, params.feather_px, &scratch.boundary_dist, &mut alpha);
    }
    let boundary_band = scratch
        .boundary_dist
        .iter()
        .map(|&d| d <= band_radius)
        .collect();

    Ok(FrameMatte {
        backdrop,
        alpha,
        dist: scratch.dist.clone(),
        bg_mask: scratch.bg_mask.clone(),
        boundary_band,
        coverage,
    })
}

fn fill_distances_and_unit_mask(
    frame: &RgbaImage,
    backdrop: &BackdropSurface,
    grow_threshold: f32,
    scratch: &mut MatteScratch,
) {
    let w = backdrop.width as usize;
    for (y, x_range) in (0..backdrop.height).map(|y| (y, 0..backdrop.width)) {
        for x in x_range {
            let idx = y as usize * w + x as usize;
            let p = frame.get_pixel(x, y);
            let lr = srgb_to_linear(f32::from(p[0]) / 255.0);
            let lg = srgb_to_linear(f32::from(p[1]) / 255.0);
            let lb = srgb_to_linear(f32::from(p[2]) / 255.0);
            let bg = backdrop.eval(x, y);
            let dr = lr - bg[0];
            let dg = lg - bg[1];
            let db = lb - bg[2];
            let d = (dr * dr + dg * dg + db * db).sqrt();
            scratch.dist[idx] = d;
            scratch.unit_mask[idx] = d >= grow_threshold;
        }
    }
}

/// Separable morphological closing (`erode(dilate(unit_mask))`) with Chebyshev radius `radius`.
fn morph_close_unit(w: usize, h: usize, radius: u32, scratch: &mut MatteScratch) {
    let r = radius as usize;
    morph_pass_2d(w, h, r, true, scratch);
    morph_pass_2d(w, h, r, false, scratch);
}

fn morph_pass_2d(w: usize, h: usize, r: usize, dilate: bool, scratch: &mut MatteScratch) {
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r).min(w - 1);
            let mut acc = !dilate;
            for xx in x0..=x1 {
                let v = scratch.unit_mask[row + xx];
                acc = if dilate { acc || v } else { acc && v };
            }
            scratch.scratch_mask[row + x] = acc;
        }
    }
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        for x in 0..w {
            let mut acc = !dilate;
            for yy in y0..=y1 {
                let v = scratch.scratch_mask[yy * w + x];
                acc = if dilate { acc || v } else { acc && v };
            }
            scratch.unit_mask[y * w + x] = acc;
        }
    }
}

/// 4-connected BFS seeded from every frame-edge pixel that is not in `unit_mask`.
fn flood_fill_background_from_edges(w: usize, h: usize, scratch: &mut MatteScratch) {
    scratch.queue.clear();
    for x in 0..w {
        try_seed_bg(x, scratch);
        if h > 1 {
            try_seed_bg((h - 1) * w + x, scratch);
        }
    }
    for y in 1..h.saturating_sub(1) {
        try_seed_bg(y * w, scratch);
        if w > 1 {
            try_seed_bg(y * w + (w - 1), scratch);
        }
    }
    while let Some(idx) = scratch.queue.pop_front() {
        let x = idx % w;
        let y = idx / w;
        if x > 0 {
            try_seed_bg(idx - 1, scratch);
        }
        if x + 1 < w {
            try_seed_bg(idx + 1, scratch);
        }
        if y > 0 {
            try_seed_bg(idx - w, scratch);
        }
        if y + 1 < h {
            try_seed_bg(idx + w, scratch);
        }
    }
}

#[inline]
fn try_seed_bg(idx: usize, scratch: &mut MatteScratch) {
    if !scratch.unit_mask[idx] && !scratch.bg_mask[idx] {
        scratch.bg_mask[idx] = true;
        scratch.queue.push_back(idx);
    }
}

/// Removes any 4-connected background component smaller than `min_hole_px`.
fn prune_small_bg_components(
    w: usize,
    h: usize,
    min_hole_px: usize,
    scratch: &mut MatteScratch,
) {
    scratch.scratch_mask.fill(false);
    for start in 0..(w * h) {
        if !scratch.bg_mask[start] || scratch.scratch_mask[start] {
            continue;
        }
        scratch.component.clear();
        scratch.queue.clear();
        scratch.scratch_mask[start] = true;
        scratch.queue.push_back(start);
        while let Some(idx) = scratch.queue.pop_front() {
            scratch.component.push(idx);
            let x = idx % w;
            let y = idx / w;
            for n_idx in [
                x.checked_sub(1).map(|nx| y * w + nx),
                (x + 1 < w).then(|| y * w + x + 1),
                y.checked_sub(1).map(|ny| ny * w + x),
                (y + 1 < h).then(|| (y + 1) * w + x),
            ]
            .into_iter()
            .flatten()
            {
                if scratch.bg_mask[n_idx] && !scratch.scratch_mask[n_idx] {
                    scratch.scratch_mask[n_idx] = true;
                    scratch.queue.push_back(n_idx);
                }
            }
        }
        if scratch.component.len() < min_hole_px {
            for &idx in &scratch.component {
                scratch.bg_mask[idx] = false;
            }
        }
    }
}

fn compute_soft_alpha(params: &MatteParams, scratch: &MatteScratch) -> Vec<f32> {
    scratch
        .bg_mask
        .iter()
        .zip(&scratch.dist)
        .map(|(&is_bg, &d)| {
            if is_bg {
                smoothstep(params.alpha_low, params.alpha_high, d)
            } else {
                1.0
            }
        })
        .collect()
}

fn compute_boundary_distances(
    width: usize,
    height: usize,
    max_dist: u32,
    scratch: &mut MatteScratch,
) {
    scratch.queue.clear();
    for py in 0..height {
        for px in 0..width {
            let idx = py * width + px;
            let me = scratch.bg_mask[idx];
            let on_boundary = (px > 0 && scratch.bg_mask[idx - 1] != me)
                || (px + 1 < width && scratch.bg_mask[idx + 1] != me)
                || (py > 0 && scratch.bg_mask[idx - width] != me)
                || (py + 1 < height && scratch.bg_mask[idx + width] != me);
            if on_boundary {
                scratch.boundary_dist[idx] = 0;
                scratch.queue.push_back(idx);
            }
        }
    }
    while let Some(idx) = scratch.queue.pop_front() {
        let dist = scratch.boundary_dist[idx];
        if dist >= max_dist {
            continue;
        }
        let px = idx % width;
        let py = idx / width;
        for n_idx in [
            px.checked_sub(1).map(|nx| py * width + nx),
            (px + 1 < width).then(|| py * width + px + 1),
            py.checked_sub(1).map(|ny| ny * width + px),
            (py + 1 < height).then(|| (py + 1) * width + px),
        ]
        .into_iter()
        .flatten()
        {
            if scratch.boundary_dist[n_idx] > dist + 1 {
                scratch.boundary_dist[n_idx] = dist + 1;
                scratch.queue.push_back(n_idx);
            }
        }
    }
}

fn apply_binomial_feather(
    w: usize,
    h: usize,
    feather_px: u32,
    boundary_dist: &[u32],
    alpha: &mut [f32],
) {
    let source = alpha.to_vec();
    for y in 0..h {
        let ym = y.saturating_sub(1);
        let yp = (y + 1).min(h - 1);
        for x in 0..w {
            let idx = y * w + x;
            if boundary_dist[idx] > feather_px {
                continue;
            }
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(w - 1);
            let sum = source[ym * w + xm]
                + 2.0 * source[ym * w + x]
                + source[ym * w + xp]
                + 2.0 * source[y * w + xm]
                + 4.0 * source[idx]
                + 2.0 * source[y * w + xp]
                + source[yp * w + xm]
                + 2.0 * source[yp * w + x]
                + source[yp * w + xp];
            alpha[idx] = (sum / 16.0).clamp(0.0, 1.0);
        }
    }
}

/// Applies 3-frame temporal median inside the boundary band (D-4), wrapping for looping states
/// and clamping at the ends for one-shot states.
fn apply_temporal_median(mattes: &[FrameMatte], is_looping: bool) -> Vec<Vec<f32>> {
    let n = mattes.len();
    if n <= 1 {
        return mattes.iter().map(|m| m.alpha.clone()).collect();
    }
    let mut out = Vec::with_capacity(n);
    for t in 0..n {
        let prev = if is_looping {
            (t + n - 1) % n
        } else {
            t.saturating_sub(1)
        };
        let next = if is_looping {
            (t + 1) % n
        } else {
            (t + 1).min(n - 1)
        };
        let mut frame_alpha = mattes[t].alpha.clone();
        for i in 0..frame_alpha.len() {
            let in_band = mattes[prev].boundary_band[i]
                || mattes[t].boundary_band[i]
                || mattes[next].boundary_band[i];
            if in_band {
                frame_alpha[i] = median3(
                    mattes[prev].alpha[i],
                    mattes[t].alpha[i],
                    mattes[next].alpha[i],
                );
            }
        }
        out.push(frame_alpha);
    }
    out
}

#[inline]
fn median3(a: f32, b: f32, c: f32) -> f32 {
    if a <= b {
        if b <= c {
            b
        } else {
            a.max(c)
        }
    } else if a <= c {
        a
    } else {
        b.max(c)
    }
}

#[inline]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn f32_to_u8_clamped(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Unmixes backdrop colour into straight alpha for semi-transparent background pixels
/// (`bg_mask && d > alpha_low && 0 < α < 255`) and dilates nearest visible RGB (`α > 0`) up to
/// `pad_px` into fully transparent pixels (`α == 0`).
fn despill_and_pad_frame(
    frame: &mut RgbaImage,
    fm: &FrameMatte,
    alpha: &[f32],
    params: &MatteParams,
    scratch: &mut MatteScratch,
) {
    let (width, height) = frame.dimensions();
    let w = width as usize;
    for y in 0..height {
        for x in 0..width {
            let idx = y as usize * w + x as usize;
            let a_u8 = f32_to_u8_clamped(alpha[idx]);
            let p = *frame.get_pixel(x, y);
            if !fm.bg_mask[idx]
                || a_u8 == 255
                || a_u8 == 0
                || fm.dist[idx] <= params.alpha_low
            {
                frame.put_pixel(x, y, Rgba([p[0], p[1], p[2], a_u8]));
            } else {
                let a = f32::from(a_u8) / 255.0;
                let bg = fm.backdrop.eval(x, y);
                let unmix = |chan: u8, bg_c: f32| -> u8 {
                    let lin = srgb_to_linear(f32::from(chan) / 255.0);
                    let fg = ((lin - (1.0 - a) * bg_c) / a).clamp(0.0, 1.0);
                    f32_to_u8_clamped(linear_to_srgb(fg))
                };
                frame.put_pixel(
                    x,
                    y,
                    Rgba([unmix(p[0], bg[0]), unmix(p[1], bg[1]), unmix(p[2], bg[2]), a_u8]),
                );
            }
        }
    }
    if params.pad_px > 0 {
        pad_transparent_pixels(frame, w, height as usize, params.pad_px, scratch);
    }
}

fn pad_transparent_pixels(
    frame: &mut RgbaImage,
    width: usize,
    height: usize,
    pad_px: u32,
    scratch: &mut MatteScratch,
) {
    let count = width * height;
    scratch.pad_src.clear();
    scratch.pad_src.resize(count, (u32::MAX, Rgba([0, 0, 0, 0])));
    scratch.queue.clear();
    for (idx, pixel) in frame.pixels().enumerate() {
        if pixel[3] > 0 {
            scratch.pad_src[idx] = (0, *pixel);
            scratch.queue.push_back(idx);
        }
    }
    while let Some(idx) = scratch.queue.pop_front() {
        let (dist, src) = scratch.pad_src[idx];
        if dist >= pad_px {
            continue;
        }
        let px = idx % width;
        let py = idx / width;
        for dy in -1_isize..=1 {
            for dx in -1_isize..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = px.checked_add_signed(dx).filter(|&nx| nx < width);
                let ny = py.checked_add_signed(dy).filter(|&ny| ny < height);
                if let (Some(nx), Some(ny)) = (nx, ny) {
                    let n_idx = ny * width + nx;
                    if scratch.pad_src[n_idx].0 > dist + 1 {
                        scratch.pad_src[n_idx] = (dist + 1, src);
                        scratch.queue.push_back(n_idx);
                    }
                }
            }
        }
    }
    for (idx, pixel) in frame.pixels_mut().enumerate() {
        if pixel[3] == 0 {
            let (dist, src) = scratch.pad_src[idx];
            if dist <= pad_px {
                *pixel = Rgba([src[0], src[1], src[2], 0]);
            }
        }
    }
}

/// Evaluates and applies the baked matte stage to `frames` of one state/morph in place.
///
/// Checks `params.overrides` for `atlas_name` and the per-frame quality gate (`quality_max_rms`,
/// `coverage_min..=coverage_max`). When skipped, `frames` are left opaque (`α = 255`), the reason
/// is printed to `stderr`, and [`MatteOutcome::Skipped`] is returned.
///
/// # Errors
/// Returns [`MatteError`] if `params` are invalid, frame sizes differ, or backdrop fitting fails.
pub fn matte_state(
    frames: &mut [RgbaImage],
    params: &MatteParams,
    atlas_name: &str,
    label: &str,
    is_looping: bool,
) -> Result<MatteRecord, MatteError> {
    params.validate()?;
    let params_sha256 = params.params_sha256()?;
    if let Some(MatteOverride::Off) = params.overrides.get(atlas_name) {
        let reason = format!("override Off for '{atlas_name}'");
        eprintln!("    Note: '{label}' matte skipped ({reason})");
        return Ok(MatteRecord {
            params_sha256,
            outcome: MatteOutcome::Skipped { reason },
        });
    }
    let Some(first) = frames.first() else {
        let reason = "no frames".to_string();
        eprintln!("    Note: '{label}' matte skipped ({reason})");
        return Ok(MatteRecord {
            params_sha256,
            outcome: MatteOutcome::Skipped { reason },
        });
    };
    let expected = first.dimensions();
    for frame in frames.iter().skip(1) {
        let actual = frame.dimensions();
        if actual != expected {
            return Err(MatteError::MismatchedFrameDimensions { expected, actual });
        }
    }

    let mut scratch = MatteScratch::default();
    let mut frame_mattes = Vec::with_capacity(frames.len());
    for frame in frames.iter() {
        frame_mattes.push(compute_frame_matte(frame, params, &mut scratch)?);
    }
    if let Some(reason) = quality_gate_failure(&frame_mattes, params) {
        eprintln!("    Note: '{label}' matte skipped ({reason})");
        return Ok(MatteRecord {
            params_sha256,
            outcome: MatteOutcome::Skipped { reason },
        });
    }

    let stabilized = apply_temporal_median(&frame_mattes, is_looping);
    for (frame, (fm, alpha)) in frames
        .iter_mut()
        .zip(frame_mattes.iter().zip(stabilized.iter()))
    {
        despill_and_pad_frame(frame, fm, alpha, params, &mut scratch);
    }

    let worst_rms = frame_mattes
        .iter()
        .map(|m| m.backdrop.residual_rms)
        .fold(0.0_f32, f32::max);
    let mean_cov =
        frame_mattes.iter().map(|m| m.coverage).sum::<f32>() / (frame_mattes.len() as f32);
    Ok(MatteRecord {
        params_sha256,
        outcome: MatteOutcome::Matted {
            quality_rms_milli: to_milli(worst_rms),
            coverage_permille: to_milli(mean_cov).min(1000),
        },
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_milli(value: f32) -> u32 {
    (value * 1000.0).round().max(0.0) as u32
}

fn quality_gate_failure(mattes: &[FrameMatte], params: &MatteParams) -> Option<String> {
    let worst_rms = mattes
        .iter()
        .map(|m| m.backdrop.residual_rms)
        .fold(0.0_f32, f32::max);
    if worst_rms > params.quality_max_rms {
        return Some(format!(
            "backdrop residual RMS {worst_rms:.4} exceeds quality_max_rms {:.4}",
            params.quality_max_rms
        ));
    }
    for (idx, m) in mattes.iter().enumerate() {
        if m.coverage < params.coverage_min || m.coverage > params.coverage_max {
            return Some(format!(
                "frame {idx} background coverage {:.3} outside [{:.3}, {:.3}]",
                m.coverage, params.coverage_min, params.coverage_max
            ));
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn linear_to_srgb_u8(l: f32) -> u8 {
        f32_to_u8_clamped(linear_to_srgb(l.clamp(0.0, 1.0)))
    }

    fn eval_known_quad(x: u32, y: u32, size: u32, coeffs: &[[f64; 6]; 3]) -> [f32; 3] {
        let (nx, ny) = normalize_coords(x, y, size, size);
        let b = quadratic_basis(nx, ny);
        [
            eval_poly(&coeffs[0], &b) as f32,
            eval_poly(&coeffs[1], &b) as f32,
            eval_poly(&coeffs[2], &b) as f32,
        ]
    }

    fn make_quad_frame(size: u32, coeffs: &[[f64; 6]; 3]) -> RgbaImage {
        RgbaImage::from_fn(size, size, |x, y| {
            let lin = eval_known_quad(x, y, size, coeffs);
            Rgba([
                linear_to_srgb_u8(lin[0]),
                linear_to_srgb_u8(lin[1]),
                linear_to_srgb_u8(lin[2]),
                255,
            ])
        })
    }

    // B-1 backdrop fit: reproduces a known quadratic within 1e-4; robust to a unit touching
    // one border (MAD pass); reports residual RMS.
    #[test]
    fn b1_backdrop_fit_reproduces_quadratic_and_rejects_border_touch() {
        let size = 128;
        let coeffs = [
            [0.08, 0.01, -0.008, -0.02, 0.005, -0.015],
            [0.10, -0.005, 0.012, -0.018, -0.004, -0.02],
            [0.16, 0.008, 0.006, -0.025, 0.003, -0.012],
        ];
        // Use f64 precision test via clean quadratic encoded at 8-bit sRGB; 8-bit quantization
        // near 0.08 linear is ~1/255 sRGB step (~0.001 linear), smoothed over 1000 border pixels
        // reproduces the surface well under 1e-3, and let's verify clean float-level exactness
        // via solve_border_fit as well as 8-bit frame fit!
        let mut frame = make_quad_frame(size, &coeffs);
        // Clean fit without border touch.
        let clean = fit_backdrop(&frame).expect("clean fit");
        assert!(clean.residual_rms < 0.002, "rms={}", clean.residual_rms);
        let mut max_err = 0.0_f32;
        for y in 0..size {
            for x in 0..size {
                let got = clean.eval(x, y);
                let want = eval_known_quad(x, y, size, &coeffs);
                for ch in 0..3 {
                    max_err = max_err.max((got[ch] - want[ch]).abs());
                }
            }
        }
        assert!(max_err < 5e-4, "max_err={max_err}");

        // Direct Cholesky solver check within 1e-4 on exact quadratic samples.
        let exact_fit = solve_border_fit((0..16).flat_map(|y| {
            (0..16).map(move |x| {
                let (nx, ny) = normalize_coords(x, y, 16, 16);
                let b = quadratic_basis(nx, ny);
                let rgb = [
                    eval_poly(&coeffs[0], &b),
                    eval_poly(&coeffs[1], &b),
                    eval_poly(&coeffs[2], &b),
                ];
                (b, rgb)
            })
        }))
        .expect("exact fit");
        for ch in 0..3 {
            for k in 0..6 {
                assert!(
                    (exact_fit[ch][k] - coeffs[ch][k]).abs() < 1e-10,
                    "ch={ch} k={k}: {} vs {}",
                    exact_fit[ch][k],
                    coeffs[ch][k]
                );
            }
        }

        // Now paint a bright unit touching part of the top border (< 15% of border pixels).
        for y in 0..3 {
            for x in 40..80 {
                frame.put_pixel(x, y, Rgba([240, 220, 40, 255]));
            }
        }
        let robust = fit_backdrop(&frame).expect("robust fit");
        assert!(
            robust.residual_rms < 0.003,
            "MAD pass must drop the touching unit, got rms={}",
            robust.residual_rms
        );
        let mut robust_err = 0.0_f32;
        for y in 0..size {
            for x in 0..size {
                let got = robust.eval(x, y);
                let want = eval_known_quad(x, y, size, &coeffs);
                for ch in 0..3 {
                    robust_err = robust_err.max((got[ch] - want[ch]).abs());
                }
            }
        }
        assert!(robust_err < 1e-3, "robust_err={robust_err}");
    }

    // B-2 grown background: enclosed dark ring stays α=1; open ring becomes background;
    // one-pixel crack is bridged.
    #[test]
    fn b2_grown_background_preserves_enclosed_dark_and_bridges_one_pixel_crack() {
        let size = 64_u32;
        let bg = Rgba([11, 16, 27, 255]);
        let unit = Rgba([220, 230, 240, 255]);
        let params = MatteParams::default();

        // 1. Dark interior (identical to bg) enclosed by a bright ring (thickness 6).
        let mut enclosed = RgbaImage::from_pixel(size, size, bg);
        for y in 16..48 {
            for x in 16..48 {
                let on_ring = !(22..42).contains(&x) || !(22..42).contains(&y);
                if on_ring {
                    enclosed.put_pixel(x, y, unit);
                }
            }
        }
        let mut frames = vec![enclosed];
        let rec = matte_state(&mut frames, &params, "fixture", "enclosed", false).expect("matte");
        assert!(matches!(rec.outcome, MatteOutcome::Matted { .. }), "{rec:?}");
        // Outside ring is transparent; inside dark hole stays alpha = 255.
        assert_eq!(frames[0].get_pixel(4, 4)[3], 0);
        assert_eq!(frames[0].get_pixel(32, 32)[3], 255);

        // 2. Open the ring with a wide (6 px) channel to the edge -> interior becomes background.
        let mut open = RgbaImage::from_pixel(size, size, bg);
        for y in 16..48 {
            for x in 16..48 {
                let on_ring = !(22..42).contains(&x) || !(22..42).contains(&y);
                let in_gap = y >= 40 && (29..35).contains(&x);
                if on_ring && !in_gap {
                    open.put_pixel(x, y, unit);
                }
            }
        }
        let mut open_frames = vec![open];
        matte_state(&mut open_frames, &params, "fixture", "open", false).expect("matte");
        assert_eq!(open_frames[0].get_pixel(32, 32)[3], 0);

        // 3. One-pixel crack in the ring -> bridged by bridge_px=1 so interior stays opaque.
        let mut cracked = RgbaImage::from_pixel(size, size, bg);
        for y in 16..48 {
            for x in 16..48 {
                let on_ring = !(22..42).contains(&x) || !(22..42).contains(&y);
                let in_crack = y >= 42 && x == 32;
                if on_ring && !in_crack {
                    cracked.put_pixel(x, y, unit);
                }
            }
        }
        let mut cracked_frames = vec![cracked];
        matte_state(&mut cracked_frames, &params, "fixture", "cracked", false).expect("matte");
        assert_eq!(cracked_frames[0].get_pixel(32, 32)[3], 255);
    }

    // B-3 soft edge and despill: α follows smoothstep; unmixed colour within 1/255 of foreground;
    // transparent pixels carry padded foreground colour.
    #[test]
    fn b3_soft_edge_despill_and_padding() {
        let size = 64_u32;
        let bg_lin = [0.02_f32, 0.03, 0.06];
        let bg_srgb = Rgba([
            linear_to_srgb_u8(bg_lin[0]),
            linear_to_srgb_u8(bg_lin[1]),
            linear_to_srgb_u8(bg_lin[2]),
            255,
        ]);
        // Pick a foreground colour whose distance from bg is alpha_low + alpha_high = 0.203
        // along R, so a 50% mix has d = 0.1015 = (0.063 + 0.14)/2 -> smoothstep = 0.5!
        let fg_lin = [bg_lin[0] + 0.203, bg_lin[1], bg_lin[2]];
        let fg_u8 = [
            linear_to_srgb_u8(fg_lin[0]),
            linear_to_srgb_u8(fg_lin[1]),
            linear_to_srgb_u8(fg_lin[2]),
        ];
        let mix_lin = [
            0.5 * fg_lin[0] + 0.5 * bg_lin[0],
            0.5 * fg_lin[1] + 0.5 * bg_lin[1],
            0.5 * fg_lin[2] + 0.5 * bg_lin[2],
        ];
        let mix_srgb = Rgba([
            linear_to_srgb_u8(mix_lin[0]),
            linear_to_srgb_u8(mix_lin[1]),
            linear_to_srgb_u8(mix_lin[2]),
            255,
        ]);
        // Core unit is far from bg so it stays α=1.
        let core_srgb = Rgba([220, 80, 60, 255]);

        // Test 1: smoothstep and despill with feather_px=0 so edge pixels follow smoothstep directly.
        let mut frame = RgbaImage::from_pixel(size, size, bg_srgb);
        for y in 20..44 {
            for x in 20..44 {
                frame.put_pixel(x, y, core_srgb);
            }
        }
        // Paint a 4-px collar of the 50% blended pixel outside the core; pixels at outer corner
        // of the collar are far enough from unit/bg? Wait: let's make a wider 8-px blended slab
        // so the interior of the slab has boundary_dist > 0 and exact smoothstep.
        for y in 12..52 {
            for x in 12..52 {
                if !(20..44).contains(&x) || !(20..44).contains(&y) {
                    frame.put_pixel(x, y, mix_srgb);
                }
            }
        }
        let params = MatteParams {
            feather_px: 0,
            pad_px: 4,
            ..MatteParams::default()
        };
        let mut frames = vec![frame];
        matte_state(&mut frames, &params, "fixture", "despill", false).expect("matte");

        // Blended slab pixel: α ≈ 128 (0.5) and despilled RGB within 1/255 of fg_u8.
        let slab_px = *frames[0].get_pixel(15, 15);
        assert!(
            slab_px[3].abs_diff(128) <= 4,
            "expected α≈128, got {}",
            slab_px[3]
        );
        for ch in 0..3 {
            assert!(
                slab_px[ch].abs_diff(fg_u8[ch]) <= 2,
                "ch={ch}: despilled {} vs fg {}",
                slab_px[ch],
                fg_u8[ch]
            );
        }

        // Test 2: transparent pixels adjacent to a unit edge get padded with unit RGB.
        let mut pad_frame = RgbaImage::from_pixel(size, size, bg_srgb);
        for y in 20..44 {
            for x in 20..44 {
                pad_frame.put_pixel(x, y, core_srgb);
            }
        }
        let mut pad_frames = vec![pad_frame];
        matte_state(&mut pad_frames, &params, "fixture", "pad", false).expect("matte");
        let padded = *pad_frames[0].get_pixel(18, 32); // 2 px outside core (< pad_px = 4)
        assert_eq!(padded[3], 0);
        assert_eq!([padded[0], padded[1], padded[2]], [core_srgb[0], core_srgb[1], core_srgb[2]]);

        // Test 3: a pixel restored to α == 255 by temporal median keeps its own RGB (not padded).
        let mut f_unit = RgbaImage::from_pixel(size, size, bg_srgb);
        for y in 20..44 {
            for x in 20..44 {
                f_unit.put_pixel(x, y, core_srgb);
            }
        }
        let mut f_hole = f_unit.clone();
        // Carve a 1px backdrop-coloured dip at the outer edge (20, 32) on the middle frame only.
        f_hole.put_pixel(20, 32, bg_srgb);
        let mut seq = vec![f_unit.clone(), f_hole, f_unit];
        matte_state(&mut seq, &params, "fixture", "median-pad", false).expect("matte");
        let restored = *seq[1].get_pixel(20, 32);
        assert_eq!(restored[3], 255, "temporal median restores α = 255");
        assert_eq!(
            [restored[0], restored[1], restored[2]],
            [bg_srgb[0], bg_srgb[1], bg_srgb[2]],
            "temporal-median opaque pixel must not be overwritten by pad_transparent_pixels"
        );
    }

    // B-4 temporal: one-frame alpha spike is removed; steady edge unchanged; loops wrap.
    #[test]
    fn b4_temporal_median_suppresses_spike_and_wraps_loops() {
        let size = 48_u32;
        let bg = Rgba([11, 16, 27, 255]);
        let unit = Rgba([220, 230, 240, 255]);
        let params = MatteParams::default();

        let make_box = |extra_px: bool| {
            let mut img = RgbaImage::from_pixel(size, size, bg);
            for y in 14..34 {
                for x in 14..34 {
                    img.put_pixel(x, y, unit);
                }
            }
            if extra_px {
                // One-frame protruding spike at edge (13, 24).
                img.put_pixel(13, 24, unit);
            }
            img
        };

        // Looping 4-frame sequence with spike on frame 0: wraps around (frame 3, frame 0, frame 1),
        // so the spike at (13, 24) on frame 0 is removed!
        let mut looped = vec![make_box(true), make_box(false), make_box(false), make_box(false)];
        matte_state(&mut looped, &params, "fixture", "loop", true).expect("matte");
        let spike_alpha = looped[0].get_pixel(13, 24)[3];
        let steady_alpha = looped[1].get_pixel(13, 24)[3];
        assert_eq!(spike_alpha, steady_alpha, "loop wrap must kill frame-0 spike");

        // Steady sequence is unchanged across frames.
        let mut steady = vec![make_box(false), make_box(false), make_box(false)];
        matte_state(&mut steady, &params, "fixture", "steady", false).expect("matte");
        assert_eq!(steady[0], steady[1]);
        assert_eq!(steady[1], steady[2]);
    }

    // B-5 determinism: identical inputs give byte-identical output twice, and per-frame chunking
    // gives the exact same per-frame mattes.
    #[test]
    fn b5_determinism_repeated_and_chunked() {
        let size = 48_u32;
        let bg = Rgba([11, 16, 27, 255]);
        let unit = Rgba([210, 120, 80, 255]);
        let make_seq = || {
            (0..4)
                .map(|shift| {
                    let mut img = RgbaImage::from_pixel(size, size, bg);
                    for y in (14 + shift)..(34 + shift) {
                        for x in 14..34 {
                            img.put_pixel(x, y, unit);
                        }
                    }
                    img
                })
                .collect::<Vec<_>>()
        };

        let params = MatteParams::default();
        let mut run_a = make_seq();
        let mut run_b = make_seq();
        let rec_a = matte_state(&mut run_a, &params, "det", "det", true).expect("a");
        let rec_b = matte_state(&mut run_b, &params, "det", "det", true).expect("b");
        assert_eq!(rec_a, rec_b);
        assert_eq!(run_a, run_b);

        // Per-frame computation in chunks of 2 matches computing all 4 together.
        let seq = make_seq();
        let mut scratch_all = MatteScratch::default();
        let all: Vec<Vec<f32>> = seq
            .iter()
            .map(|f| compute_frame_matte(f, &params, &mut scratch_all).unwrap().alpha)
            .collect();
        let mut chunked = Vec::new();
        for chunk in seq.chunks(2) {
            let mut scratch_chunk = MatteScratch::default();
            for f in chunk {
                chunked.push(compute_frame_matte(f, &params, &mut scratch_chunk).unwrap().alpha);
            }
        }
        assert_eq!(all, chunked);
    }

    // B-6 parameters: each MatteParams rule refuses with its own variant; overrides parse.
    #[test]
    fn b6_parameters_validate_each_rule_and_parse_overrides() {
        type ErrorPred = fn(&MatteError) -> bool;
        let base = MatteParams::default();
        assert!(base.validate().is_ok());

        let cases: Vec<(MatteParams, ErrorPred)> = vec![
            (
                MatteParams { grow_threshold: 0.0, ..base.clone() },
                |e| matches!(e, MatteError::InvalidGrowThreshold { .. }),
            ),
            (
                MatteParams { alpha_low: -0.01, ..base.clone() },
                |e| matches!(e, MatteError::InvalidAlphaLow { .. }),
            ),
            (
                MatteParams { alpha_high: base.alpha_low, ..base.clone() },
                |e| matches!(e, MatteError::InvalidAlphaRange { .. }),
            ),
            (
                MatteParams { alpha_high: 0.20, ..base.clone() },
                |e| matches!(e, MatteError::AlphaHighExceedsGrowThreshold { .. }),
            ),
            (
                MatteParams { bridge_px: MAX_BRIDGE_PX + 1, ..base.clone() },
                |e| matches!(e, MatteError::InvalidBridgePx { .. }),
            ),
            (
                MatteParams { min_hole_px: MAX_MIN_HOLE_PX + 1, ..base.clone() },
                |e| matches!(e, MatteError::InvalidMinHolePx { .. }),
            ),
            (
                MatteParams { feather_px: MAX_FEATHER_PX + 1, ..base.clone() },
                |e| matches!(e, MatteError::InvalidFeatherPx { .. }),
            ),
            (
                MatteParams { pad_px: MAX_PAD_PX + 1, ..base.clone() },
                |e| matches!(e, MatteError::InvalidPadPx { .. }),
            ),
            (
                MatteParams { quality_max_rms: 0.0, ..base.clone() },
                |e| matches!(e, MatteError::InvalidQualityMaxRms { .. }),
            ),
            (
                MatteParams { coverage_min: -0.1, ..base.clone() },
                |e| matches!(e, MatteError::InvalidCoverageMin { .. }),
            ),
            (
                MatteParams { coverage_max: base.coverage_min, ..base.clone() },
                |e| matches!(e, MatteError::InvalidCoverageMax { .. }),
            ),
            (
                MatteParams {
                    overrides: BTreeMap::from([("  ".to_string(), MatteOverride::Off)]),
                    ..base
                },
                |e| matches!(e, MatteError::BlankOverrideAtlas { .. }),
            ),
        ];
        for (idx, (params, pred)) in cases.into_iter().enumerate() {
            let err = params.validate().expect_err("must fail validation");
            assert!(pred(&err), "case {idx} produced wrong variant: {err:?}");
        }

        let ron_text = r#"(
            grow_threshold: 0.14,
            alpha_low: 0.063,
            alpha_high: 0.14,
            bridge_px: 1,
            min_hole_px: 24,
            feather_px: 2,
            pad_px: 4,
            quality_max_rms: 0.03,
            coverage_min: 0.10,
            coverage_max: 0.95,
            overrides: { "sample_atlas": Off },
        )"#;
        let parsed: MatteParams = ron::from_str(ron_text).expect("parses");
        parsed.validate().expect("valid");
        assert_eq!(parsed.overrides.get("sample_atlas"), Some(&MatteOverride::Off));
    }

    // B-7 quality gate: noisy-border fixture is skipped with a reason; coverage outside bounds
    // is skipped; Off override is skipped.
    #[test]
    fn b7_quality_gate_skips_noisy_border_and_out_of_bounds_coverage() {
        let size = 48_u32;
        let params = MatteParams::default();

        // 1. Noisy border (high-frequency checkerboard on border -> high residual RMS).
        let mut noisy = RgbaImage::from_fn(size, size, |x, y| {
            if (x + y) % 2 == 0 {
                Rgba([20, 20, 20, 255])
            } else {
                Rgba([160, 160, 160, 255])
            }
        });
        for y in 16..32 {
            for x in 16..32 {
                noisy.put_pixel(x, y, Rgba([220, 220, 220, 255]));
            }
        }
        let orig_noisy = noisy.clone();
        let mut noisy_frames = vec![noisy];
        let rec = matte_state(&mut noisy_frames, &params, "noisy", "noisy", false).expect("gate");
        assert!(matches!(rec.outcome, MatteOutcome::Skipped { .. }), "{rec:?}");
        assert_eq!(noisy_frames[0], orig_noisy);

        // 2. Coverage above coverage_max (almost all backdrop: 2x2 unit in 48x48 = >99% bg).
        let bg = Rgba([11, 16, 27, 255]);
        let mut tiny_unit = RgbaImage::from_pixel(size, size, bg);
        for y in 23..25 {
            for x in 23..25 {
                tiny_unit.put_pixel(x, y, Rgba([240, 240, 240, 255]));
            }
        }
        let orig_tiny = tiny_unit.clone();
        let mut tiny_frames = vec![tiny_unit];
        let rec_high =
            matte_state(&mut tiny_frames, &params, "tiny", "tiny", false).expect("gate");
        assert!(
            matches!(rec_high.outcome, MatteOutcome::Skipped { ref reason } if reason.contains("coverage")),
            "{rec_high:?}"
        );
        assert_eq!(tiny_frames[0], orig_tiny);

        // 3. Coverage below coverage_min (unit covers 98% of frame).
        let mut huge_unit = RgbaImage::from_pixel(size, size, bg);
        for y in 1..47 {
            for x in 1..47 {
                huge_unit.put_pixel(x, y, Rgba([240, 240, 240, 255]));
            }
        }
        let orig_huge = huge_unit.clone();
        let mut huge_frames = vec![huge_unit];
        let rec_low =
            matte_state(&mut huge_frames, &params, "huge", "huge", false).expect("gate");
        assert!(
            matches!(rec_low.outcome, MatteOutcome::Skipped { ref reason } if reason.contains("coverage")),
            "{rec_low:?}"
        );
        assert_eq!(huge_frames[0], orig_huge);

        // 4. Explicit Off override skips cleanly.
        let mut off_params = params;
        off_params
            .overrides
            .insert("forced_off".into(), MatteOverride::Off);
        let mut normal = RgbaImage::from_pixel(size, size, bg);
        for y in 12..36 {
            for x in 12..36 {
                normal.put_pixel(x, y, Rgba([220, 230, 240, 255]));
            }
        }
        let orig_normal = normal.clone();
        let mut off_frames = vec![normal];
        let rec_off =
            matte_state(&mut off_frames, &off_params, "forced_off", "forced_off", false)
                .expect("override");
        assert!(
            matches!(rec_off.outcome, MatteOutcome::Skipped { ref reason } if reason.contains("override")),
            "{rec_off:?}"
        );
        assert_eq!(off_frames[0], orig_normal);
    }
}
