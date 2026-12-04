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
//!
//! It also measures the clip's **luma noise** `n_Y` (Amendment 3, A3.3): the 99th percentile
//! of `|Y′(p) − Y′(K₈)|` over the same border, in whole levels rounded up, at least
//! [`LUMA_NOISE_FLOOR`], with the luma weights of the clip's own matrix ([`KeyInputs`]).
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
use crate::canonical_decode::yuv::{YuvMatrix, LUMA_WEIGHT_ONE};
use crate::framing::{DecodeGeometry, BAND_DIVISOR};
use image::RgbaImage;

/// The percentile of the border distances that defines a clip's noise `n` (D-3): the 99th.
pub const NOISE_PERCENTILE: usize = 99;

/// The whole of a percentile scale.
const PERCENT: usize = 100;

/// The 0-based rank of the [`NOISE_PERCENTILE`]th percentile among `count` values sorted in
/// ascending order: `⌈99 · count / 100⌉ − 1`, or 0 for no values. The border noise `n` (D-3), the
/// luma noise (A3.3) and a hole's interior test H-2 (Amendment 7, A7.3) all take this order
/// statistic.
#[must_use]
pub fn noise_rank(count: usize) -> usize {
    (NOISE_PERCENTILE * count)
        .div_ceil(PERCENT)
        .saturating_sub(1)
}

/// The least luma noise, in levels (A3.3): a pure key pixel's luma recomputed from bytes each
/// rounded by ½ is off by at most ½ (the weights sum to 1), and the area scaler's rounding adds
/// ½.
pub const LUMA_NOISE_FLOOR: u32 = 1;

/// Per mille in a whole, for the scale-lock enlargement of [`KeyInputs::chroma_reach`].
const PERMILLE: u64 = 1000;

/// The source pixels 4:2:0 chroma reaches beyond a luma edge (A3.3): one from the encoder's 2×2
/// block and one from the decoder's interpolation.
const CHROMA_REACH_SOURCE_PX: u64 = 2;

/// What the decode tells the matte about a clip (Amendment 3, A3.3): the luma weights of its
/// matrix and how far, in pixels of the keyed frame, its 4:2:0 chroma reaches past a luma edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInputs {
    /// `(Kr, Kg, Kb)` in units of 2⁻¹⁶ ([`YuvMatrix::luma_weights`]).
    pub luma_weights: [u32; 3],
    /// The chroma reach `r_c`, in pixels of the keyed frame.
    pub chroma_reach_px: u32,
}

impl KeyInputs {
    /// The inputs of a clip decoded with `matrix` at `geometry`, whose scale lock enlarged it by
    /// `scale_permille` (0 without one).
    #[must_use]
    pub fn new(matrix: YuvMatrix, geometry: DecodeGeometry, scale_permille: u32) -> Self {
        Self {
            luma_weights: matrix.luma_weights(),
            chroma_reach_px: Self::chroma_reach(geometry, scale_permille),
        }
    }

    /// `r_c = ⌈2 · W_out · (1000 + m) / (1000 · W_crop)⌉` bake pixels, in integers: 1 for a
    /// 1280×720 letterbox at 512 px, 2 for a 720-pixel centre crop at 512 px (A3.3).
    #[must_use]
    pub fn chroma_reach(geometry: DecodeGeometry, scale_permille: u32) -> u32 {
        let numerator = CHROMA_REACH_SOURCE_PX
            * u64::from(geometry.width)
            * (PERMILLE + u64::from(scale_permille));
        let denominator = PERMILLE * u64::from(geometry.crop.width.max(1));
        u32::try_from(numerator.div_ceil(denominator)).unwrap_or(u32::MAX)
    }

    /// `Y′` of encoded bytes under these weights, in units of 2⁻¹⁶ levels.
    #[must_use]
    pub fn luma(&self, rgb: [u8; 3]) -> u32 {
        (0..3)
            .map(|c| self.luma_weights[c] * u32::from(rgb[c]))
            .sum()
    }
}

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
    /// The decode's luma weights and chroma reach (A3.3).
    pub inputs: KeyInputs,
    /// The luma noise `n_Y`, in whole levels, at least [`LUMA_NOISE_FLOOR`] (A3.3).
    pub luma_noise: u32,
}

impl KeyMeasurement {
    /// The measurement of a key `key_oklab` with noise `noise` under `spec`'s ramp (D-4), for
    /// a clip with the decode `inputs` and the luma noise `luma_noise` (levels).
    #[must_use]
    pub fn new(
        key_oklab: [f32; 3],
        (noise, luma_noise): (f32, u32),
        spec: &MatteSpec,
        inputs: KeyInputs,
    ) -> Self {
        let ramp_start = noise.max(spec.noise_floor_min);
        Self {
            key_oklab,
            key_linear: linear_from_oklab(key_oklab),
            noise,
            ramp_start,
            ramp_end: ramp_start + spec.soft_width,
            inputs,
            luma_noise: luma_noise.max(LUMA_NOISE_FLOOR),
        }
    }

    /// The measurement of a flat, noise-free key with BT.601 weights and no chroma reach, for
    /// synthetic frames that never passed a codec.
    #[must_use]
    pub fn flat(key_oklab: [f32; 3], spec: &MatteSpec) -> Self {
        let inputs = KeyInputs {
            luma_weights: YuvMatrix::Bt601.luma_weights(),
            chroma_reach_px: 0,
        };
        Self::new(key_oklab, (0.0, LUMA_NOISE_FLOOR), spec, inputs)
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

/// The border figures of D-3 for a clip's kept `frames` (or one still), measured without
/// refusing anything: what [`measure_key`] refuses on, and what `asset_baker key-check` prints
/// next to its limits (plan `2026-12-03-swarm-media` A1.4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderFigures {
    /// The measured key `K`: the per-component median of the border band of every frame, in
    /// OKLab `[L, a, b]`.
    pub key_oklab: [f32; 3],
    /// R-1's distance from `K` to the declared key, in OKLab.
    pub declared_distance: f32,
    /// The noise `n`: the 99th percentile OKLab distance of the border pixels to `K` (R-2).
    pub noise: f32,
    /// The largest distance of one frame's border median to `K`, with that frame's index
    /// (the first such frame on a tie); `None` for no frames.
    pub largest_drift: Option<(usize, f32)>,
    /// The first frame whose border median lies farther than `n` from `K` (R-2's per-frame
    /// rule), with its distance; `None` when every frame lies within `n`.
    pub first_drift_over_noise: Option<(usize, f32)>,
}

impl BorderFigures {
    /// `K` as the nearest sRGB bytes.
    #[must_use]
    pub fn key_srgb(&self) -> [u8; 3] {
        srgb_from_oklab(self.key_oklab)
    }
}

/// Measures the border figures of `frames` against the declared `key` (D-3 steps 1, 2, 4 and
/// 5), refusing nothing.
///
/// # Errors
/// [`MatteError::NoFrames`] and [`MatteError::FrameSizeMismatch`].
pub fn border_figures(
    frames: &[RgbaImage],
    key: &KeySpec,
    clip: &str,
) -> Result<BorderFigures, MatteError> {
    require_uniform(frames, clip)?;
    let per_frame: Vec<Vec<[f32; 3]>> = frames.iter().map(border_lab).collect();
    let all: Vec<[f32; 3]> = per_frame.iter().flatten().copied().collect();
    let mut scratch = Vec::with_capacity(all.len());
    let measured = median_lab(&all, &mut scratch);
    let declared_distance = oklab_distance(measured, oklab_from_srgb(key.srgb));
    scratch.clear();
    scratch.extend(all.iter().map(|colour| oklab_distance(*colour, measured)));
    let rank = noise_rank(scratch.len());
    let noise = order_statistic(&mut scratch, rank);
    let mut largest_drift: Option<(usize, f32)> = None;
    let mut first_drift_over_noise = None;
    for (frame, colours) in per_frame.iter().enumerate() {
        let drift = oklab_distance(median_lab(colours, &mut scratch), measured);
        if largest_drift.is_none_or(|(_, largest)| drift > largest) {
            largest_drift = Some((frame, drift));
        }
        if first_drift_over_noise.is_none() && drift > noise {
            first_drift_over_noise = Some((frame, drift));
        }
    }
    Ok(BorderFigures {
        key_oklab: measured,
        declared_distance,
        noise,
        largest_drift,
        first_drift_over_noise,
    })
}

/// Measures the key of a clip's kept `frames` against the declared `key` (D-3): the figures of
/// [`border_figures`], then the refusals in D-3's order.
///
/// # Errors
/// [`MatteError::NoFrames`], [`MatteError::FrameSizeMismatch`], R-1
/// [`MatteError::KeyMismatch`] and R-2 [`MatteError::BackdropNotUniform`].
pub fn measure_key(
    frames: &[RgbaImage],
    key: &KeySpec,
    spec: &MatteSpec,
    inputs: KeyInputs,
    clip: &str,
) -> Result<KeyMeasurement, MatteError> {
    let figures = border_figures(frames, key, clip)?;
    let measured = figures.key_oklab;
    if figures.declared_distance > key.declared_tolerance {
        return Err(MatteError::KeyMismatch {
            clip: clip.to_string(),
            measured_srgb: srgb_from_oklab(measured),
            measured_oklab: measured,
            declared_srgb: key.srgb,
            distance: figures.declared_distance,
            tolerance: key.declared_tolerance,
        });
    }
    let noise = figures.noise;
    if noise > spec.uniformity_p99 {
        return Err(MatteError::BackdropNotUniform {
            clip: clip.to_string(),
            frame: None,
            measured: noise,
            limit: spec.uniformity_p99,
        });
    }
    if let Some((frame, drift)) = figures.first_drift_over_noise {
        return Err(MatteError::BackdropNotUniform {
            clip: clip.to_string(),
            frame: Some(frame),
            measured: drift,
            limit: noise,
        });
    }
    let luma_noise = luma_noise(frames, srgb_from_oklab(measured), inputs);
    Ok(KeyMeasurement::new(
        measured,
        (noise, luma_noise),
        spec,
        inputs,
    ))
}

/// A3.3's luma noise: the 99th percentile of `|Y′(p) − Y′(K₈)|` over the border band of every
/// frame, in whole levels rounded up, at least [`LUMA_NOISE_FLOOR`].
fn luma_noise(frames: &[RgbaImage], key: [u8; 3], inputs: KeyInputs) -> u32 {
    let key_luma = inputs.luma(key);
    let mut values: Vec<u32> = Vec::new();
    for frame in frames {
        let size = frame.dimensions();
        let band = band_px(size.0, size.1);
        values.extend(
            frame
                .enumerate_pixels()
                .filter(|(x, y, _)| in_band(*x, *y, size, band))
                .map(|(_, _, p)| inputs.luma([p[0], p[1], p[2]]).abs_diff(key_luma)),
        );
    }
    let rank = noise_rank(values.len());
    let p99 = if values.is_empty() {
        0
    } else {
        {
            let last = values.len() - 1;
            *values.select_nth_unstable(rank.min(last)).1
        }
    };
    p99.div_ceil(LUMA_WEIGHT_ONE).max(LUMA_NOISE_FLOOR)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::matte::{test_inputs, test_spec};
    use image::Rgba;

    #[test]
    fn the_chroma_reach_is_one_for_a_letterbox_and_two_for_a_centre_crop() {
        use crate::framing::BakeFraming;
        let letterbox = BakeFraming::Letterbox {
            feather_permille: 0,
        }
        .decode_geometry(1280, 720, 512);
        assert_eq!(KeyInputs::chroma_reach(letterbox, 0), 1);
        let crop = BakeFraming::CenterCrop.decode_geometry(1280, 720, 512);
        assert_eq!(KeyInputs::chroma_reach(crop, 0), 2);
        assert_eq!(KeyInputs::chroma_reach(crop, 500), 3, "a 1.5x enlargement");
    }

    #[test]
    fn the_luma_noise_is_the_border_p99_in_whole_levels_with_a_floor_of_one() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let flat_frames = vec![flat(key, (64, 64))];
        let m = measure_key(&flat_frames, &spec.key, &spec, test_inputs(), "flat").expect("ok");
        assert_eq!(m.luma_noise, LUMA_NOISE_FLOOR);
        // Every border pixel 3 levels of green brighter: Y′ rises by 3·Kg, about 1.76 levels.
        let mut noisy = flat([key[0], key[1] + 3, key[2]], (64, 64));
        for y in 8..56 {
            for x in 8..56 {
                noisy.put_pixel(x, y, Rgba([key[0], key[1], key[2], 255]));
            }
        }
        let inputs = test_inputs();
        let rise = inputs.luma([key[0], key[1] + 3, key[2]]) - inputs.luma(key);
        let measured = luma_noise(&[noisy], key, inputs);
        assert_eq!(measured, rise.div_ceil(LUMA_WEIGHT_ONE));
        assert_eq!(measured, 2);
    }

    fn flat(rgb: [u8; 3], size: (u32, u32)) -> RgbaImage {
        RgbaImage::from_pixel(size.0, size.1, Rgba([rgb[0], rgb[1], rgb[2], 255]))
    }

    #[test]
    fn a_flat_key_measures_itself_with_no_noise() {
        let spec = test_spec();
        let frames = vec![flat(spec.key.srgb, (64, 36)); 3];
        let m = measure_key(&frames, &spec.key, &spec, test_inputs(), "flat")
            .expect("a flat key passes");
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
        let m = measure_key(&[frame], &spec.key, &spec, test_inputs(), "touch").expect("measures");
        assert_eq!(m.key_srgb(), spec.key.srgb);
        assert!(m.noise < 1e-6);
    }

    #[test]
    fn border_figures_report_what_measure_key_refuses_on() {
        let spec = test_spec();
        // 120 frames whose whole border is a dim mauve, far from the key, then one frame of
        // the key itself: under 1 % of the border pixels, so the noise stays 0 while that
        // frame's median drifts.
        let mauve = flat([0x73, 0x2b, 0x3f], (64, 36));
        let mut frames = vec![mauve; 120];
        frames.push(flat(spec.key.srgb, (64, 36)));
        let figures = border_figures(&frames, &spec.key, "mauve").expect("measures");
        assert_eq!(figures.key_srgb(), [0x73, 0x2b, 0x3f]);
        assert!(figures.declared_distance > spec.key.declared_tolerance);
        let (frame, drift) = figures.largest_drift.expect("frames");
        assert_eq!(frame, 120);
        assert!(drift > figures.noise);
        assert_eq!(figures.first_drift_over_noise.map(|(f, _)| f), Some(120));
        assert!(matches!(
            measure_key(
                &[flat([0x73, 0x2b, 0x3f], (64, 36))],
                &spec.key,
                &spec,
                test_inputs(),
                "m"
            ),
            Err(MatteError::KeyMismatch { .. })
        ));
        let clean = border_figures(&vec![flat(spec.key.srgb, (64, 36)); 2], &spec.key, "k")
            .expect("measures");
        assert!(clean.declared_distance < 1e-6);
        assert_eq!(clean.first_drift_over_noise, None);
        assert_eq!(clean.largest_drift.map(|(f, _)| f), Some(0));
        assert!(matches!(
            border_figures(&[], &spec.key, "none"),
            Err(MatteError::NoFrames { .. })
        ));
    }

    #[test]
    fn the_band_follows_the_framing_divisor() {
        assert_eq!(band_px(512, 288), 4);
        assert_eq!(band_px(10, 10), 1);
        assert!(in_band(0, 5, (10, 10), 1) && in_band(9, 5, (10, 10), 1));
        assert!(!in_band(5, 5, (10, 10), 1));
    }
}
