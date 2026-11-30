//! The measured key of a clip (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`,
//! D-3 and D-4) and the refusals R-1 and R-2.
//!
//! # Responsibility
//! [`measure_key`] takes the border band of every kept frame (`short_side / BAND_DIVISOR`
//! pixels, as `framing` measures bar colours), converts it to OKLab and takes the per-component
//! median: the **measured key** `K`. It refuses a clip whose `K` is farther than the declared
//! tolerance from the declared key (R-1), whose border noise `n` (the 99th percentile distance
//! of the border pixels to `K`) exceeds `uniformity_p99`, or one of whose frames has a border
//! median more than `n` from `K` (R-2). [`KeyMeasurement`] holds `K` and `n` and derives the
//! ramp `t₀`, `t₁` (D-4).
//!
//! # How it fits
//! `matte::key_clip` measures once per clip, then keys every frame with the same constants, so
//! frames cannot disagree (D-8).
//!
//! # Invariants
//! - The matte keys on the measured colour, never on the declared one.
//! - Medians and percentiles are order statistics of the exact `f32` values (selection with
//!   `total_cmp`), so they do not depend on the selection algorithm or the host.

use super::spec::{KeySpec, MatteSpec};
use super::MatteError;
use crate::canonical_decode::colour::{
    linear_from_oklab, oklab_distance, oklab_from_srgb, srgb_from_oklab,
};
use crate::framing::BAND_DIVISOR;
use image::RgbaImage;

/// The percentile of the border distances that defines a clip's noise `n` (D-3): the 99th.
pub const NOISE_PERCENTILE: usize = 99;

/// The whole of a percentile scale.
const PERCENT: usize = 100;

/// What a clip's border measured (D-3), with the ramp it implies (D-4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyMeasurement {
    /// The measured key `K` in OKLab `[L, a, b]`: the per-component median of the border band.
    pub key_oklab: [f32; 3],
    /// The measured key in linear sRGB (not clamped). Since Amendment 2 the matte unmixes in
    /// encoded values with [`Self::key_srgb`]; this stays for callers that composite in linear
    /// light.
    pub key_linear: [f32; 3],
    /// The clip's noise `n`: the 99th percentile OKLab distance of the border to `K`.
    pub noise: f32,
    /// The ramp start `t₀ = max(n, noise_floor_min)`.
    pub ramp_start: f32,
    /// The ramp end `t₁ = t₀ + soft_width`.
    pub ramp_end: f32,
}

impl KeyMeasurement {
    /// The measurement of a key `key_oklab` with noise `noise` under `spec`'s ramp (D-4).
    #[must_use]
    pub fn new(key_oklab: [f32; 3], noise: f32, spec: &MatteSpec) -> Self {
        let ramp_start = noise.max(spec.noise_floor_min);
        Self {
            key_oklab,
            key_linear: linear_from_oklab(key_oklab),
            noise,
            ramp_start,
            ramp_end: ramp_start + spec.soft_width,
        }
    }

    /// The measured key as the nearest sRGB bytes.
    #[must_use]
    pub fn key_srgb(&self) -> [u8; 3] {
        srgb_from_oklab(self.key_oklab)
    }

    /// `K` in thousandths, rounded to the nearest, as provenance records it (D-10).
    #[must_use]
    pub fn key_oklab_milli(&self) -> [i32; 3] {
        self.key_oklab.map(to_milli)
    }

    /// `n` in thousandths, rounded to the nearest, as provenance records it (D-10).
    #[must_use]
    pub fn noise_milli(&self) -> u32 {
        u32::try_from(to_milli(self.noise)).unwrap_or(0)
    }
}

/// `value` in thousandths, rounded half away from zero (exact operations and a saturating
/// cast).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn to_milli(value: f32) -> i32 {
    (value * super::PER_MILLE as f32).round() as i32
}

/// The border band's thickness of a `width`×`height` frame: `max(1, short_side / BAND_DIVISOR)`.
#[must_use]
pub fn band_px(width: u32, height: u32) -> u32 {
    (width.min(height) / BAND_DIVISOR).max(1)
}

/// Whether `(x, y)` lies in the border band of thickness `band` of a `width`×`height` frame.
#[must_use]
pub fn in_band(x: u32, y: u32, (width, height): (u32, u32), band: u32) -> bool {
    x < band || y < band || x >= width.saturating_sub(band) || y >= height.saturating_sub(band)
}

/// The OKLab colours of the border band of `frame`, in scan order.
fn border_lab(frame: &RgbaImage) -> Vec<[f32; 3]> {
    let size = frame.dimensions();
    let band = band_px(size.0, size.1);
    frame
        .enumerate_pixels()
        .filter(|(x, y, _)| in_band(*x, *y, size, band))
        .map(|(_, _, pixel)| oklab_from_srgb([pixel[0], pixel[1], pixel[2]]))
        .collect()
}

/// The value of rank `rank` (0-based) among `values` in ascending `total_cmp` order.
fn order_statistic(values: &mut [f32], rank: usize) -> f32 {
    let rank = rank.min(values.len().saturating_sub(1));
    match values.get(rank) {
        Some(_) => *values.select_nth_unstable_by(rank, f32::total_cmp).1,
        None => 0.0,
    }
}

/// The per-component lower median (rank `(n − 1) / 2`) of `colours`.
fn median_lab(colours: &[[f32; 3]], scratch: &mut Vec<f32>) -> [f32; 3] {
    let rank = colours.len().saturating_sub(1) / 2;
    [0, 1, 2].map(|component| {
        scratch.clear();
        scratch.extend(colours.iter().map(|colour| colour[component]));
        order_statistic(scratch, rank)
    })
}

/// Checks that every frame has the size of the first.
fn require_uniform(frames: &[RgbaImage], clip: &str) -> Result<(u32, u32), MatteError> {
    let first = frames.first().ok_or_else(|| MatteError::NoFrames {
        clip: clip.to_string(),
    })?;
    let size = first.dimensions();
    if let Some((frame, other)) = frames
        .iter()
        .enumerate()
        .find(|(_, frame)| frame.dimensions() != size)
    {
        return Err(MatteError::FrameSizeMismatch {
            clip: clip.to_string(),
            frame,
            width: other.width(),
            height: other.height(),
            first_width: size.0,
            first_height: size.1,
        });
    }
    Ok(size)
}

/// Measures the key of a clip's kept `frames` against the declared `key` (D-3).
///
/// # Errors
/// [`MatteError::NoFrames`], [`MatteError::FrameSizeMismatch`], R-1
/// [`MatteError::KeyMismatch`] and R-2 [`MatteError::BackdropNotUniform`].
pub fn measure_key(
    frames: &[RgbaImage],
    key: &KeySpec,
    spec: &MatteSpec,
    clip: &str,
) -> Result<KeyMeasurement, MatteError> {
    require_uniform(frames, clip)?;
    let per_frame: Vec<Vec<[f32; 3]>> = frames.iter().map(border_lab).collect();
    let all: Vec<[f32; 3]> = per_frame.iter().flatten().copied().collect();
    let mut scratch = Vec::with_capacity(all.len());
    let measured = median_lab(&all, &mut scratch);
    let declared = oklab_from_srgb(key.srgb);
    let distance = oklab_distance(measured, declared);
    if distance > key.declared_tolerance {
        return Err(MatteError::KeyMismatch {
            clip: clip.to_string(),
            measured_srgb: srgb_from_oklab(measured),
            measured_oklab: measured,
            declared_srgb: key.srgb,
            distance,
            tolerance: key.declared_tolerance,
        });
    }
    scratch.clear();
    scratch.extend(all.iter().map(|colour| oklab_distance(*colour, measured)));
    let rank = (NOISE_PERCENTILE * scratch.len())
        .div_ceil(PERCENT)
        .saturating_sub(1);
    let noise = order_statistic(&mut scratch, rank);
    if noise > spec.uniformity_p99 {
        return Err(MatteError::BackdropNotUniform {
            clip: clip.to_string(),
            frame: None,
            measured: noise,
            limit: spec.uniformity_p99,
        });
    }
    for (frame, colours) in per_frame.iter().enumerate() {
        let drift = oklab_distance(median_lab(colours, &mut scratch), measured);
        if drift > noise {
            return Err(MatteError::BackdropNotUniform {
                clip: clip.to_string(),
                frame: Some(frame),
                measured: drift,
                limit: noise,
            });
        }
    }
    Ok(KeyMeasurement::new(measured, noise, spec))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::matte::test_spec;
    use image::Rgba;

    fn flat(rgb: [u8; 3], size: (u32, u32)) -> RgbaImage {
        RgbaImage::from_pixel(size.0, size.1, Rgba([rgb[0], rgb[1], rgb[2], 255]))
    }

    #[test]
    fn a_flat_key_measures_itself_with_no_noise() {
        let spec = test_spec();
        let frames = vec![flat(spec.key.srgb, (64, 36)); 3];
        let m = measure_key(&frames, &spec.key, &spec, "flat").expect("a flat key passes");
        assert_eq!(m.key_srgb(), spec.key.srgb);
        assert_eq!(m.noise, 0.0_f32.max(m.noise));
        assert!(m.noise < 1e-6);
        assert_eq!(m.ramp_start, spec.noise_floor_min);
        assert_eq!(m.ramp_end, spec.noise_floor_min + spec.soft_width);
    }

    #[test]
    fn the_border_median_and_noise_ignore_a_subject_on_under_one_percent_of_the_band() {
        let spec = test_spec();
        // Two of the 252 border pixels (under 1 %) touch: neither the median nor the 99th
        // percentile moves.
        let mut frame = flat(spec.key.srgb, (64, 64));
        for x in 0..2 {
            frame.put_pixel(x + 30, 0, Rgba([10, 10, 10, 255]));
        }
        let m = measure_key(&[frame], &spec.key, &spec, "touch").expect("measures");
        assert_eq!(m.key_srgb(), spec.key.srgb);
        assert!(m.noise < 1e-6);
    }

    #[test]
    fn the_band_follows_the_framing_divisor() {
        assert_eq!(band_px(512, 288), 4);
        assert_eq!(band_px(10, 10), 1);
        assert!(in_band(0, 5, (10, 10), 1) && in_band(9, 5, (10, 10), 1));
        assert!(!in_band(5, 5, (10, 10), 1));
    }
}
