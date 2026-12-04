//! One frame's alpha (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-4 to
//! D-6, with D-6's hole rule as Amendment 7, A7.3, restates it) and the refusals R-3 to R-5.
//!
//! # Responsibility
//! [`frame_alpha`] measures each pixel's OKLab distance `d` to the clip's measured key and:
//! 1. refuses a pixel with `d ≥ t₁` inside the edge margin (R-3, `UnitAtEdge`);
//! 2. classes the pixels (D-6): a pixel with `d ≥ t₁` is **opaque, always**; the pixels with
//!    `d < t₁` that are 8-connected to the frame border through pixels with `d < t₁` are the
//!    **background**; an enclosed region `C` of such pixels is a **hole** that keeps its colour
//!    alpha when (H-1) at least one of its pixels lies within `t₀` of the key, the backdrop
//!    seen through the unit, and (H-2) its interior `C°`, the pixels farther than
//!    `key_in_unit_clearance_px` (Chebyshev) from every pixel outside `C`, is empty or has a
//!    99th percentile distance (`measure::NOISE_PERCENTILE`) of at most `t₀`, so no unit
//!    texture lies beyond the band where the area filter and 4:2:0 chroma mix it with its
//!    neighbours; it is **forced opaque** otherwise. No size enters the rule (A7.1);
//! 3. gives background and hole pixels the linear ramp `α = clamp((d − t₀) / (t₁ − t₀), 0, 1)`
//!    (D-5) and every other pixel α = 1;
//! 4. refuses a frame whose silhouette holds too many near-key pixels away from its edge (R-4,
//!    `KeyInUnit`): pixels of the filled silhouette with `t₀ < d < separation_min`, or forced
//!    opaque, farther than `key_in_unit_clearance_px` from every transparent pixel;
//! 5. refuses a frame whose opaque share lies outside `coverage_min` to `coverage_max` (R-5).
//!
//! # How it fits
//! `matte::key_clip` calls [`frame_alpha`] on each kept frame with the clip's
//! [`KeyMeasurement`]; `refine` then unmixes, despills and pads with the returned
//! [`FrameMatte`].
//!
//! # Invariants
//! - **Only key-coloured pixels conduct background**, so a dark plate or a shadowed joint can
//!   never carry background into the unit (the fix of review finding F-1, pinned by U-4).
//! - No morphological operation exists here: nothing lowers the alpha of a pixel with `d ≥ t₁`.
//! - **The hole rule uses only the clip's own numbers**: `t₀`, `key_in_unit_clearance_px` and
//!   the noise percentile. A key-near unit part (no pixel within `t₀`, or texture beyond the
//!   mixing band) stays forced opaque, and R-4 refuses it as before (A7.3's table).

use super::grid::{self, UNREACHED};
use super::measure::{self, KeyMeasurement};
use super::spec::MatteSpec;
use super::MatteError;
use crate::canonical_decode::colour::{oklab_distance, oklab_from_srgb};
use image::RgbaImage;
use std::collections::VecDeque;

/// The pixel classes of D-6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelClass {
    /// At least `t₁` from the key: unit colour, opaque.
    Unit,
    /// Below `t₁`, connected to the border through such pixels: keyed by the ramp.
    Background,
    /// Below `t₁`, enclosed, holding the backdrop within `t₀` and flat beyond the mixing band
    /// (H-1 and H-2): keyed by the ramp.
    Hole,
    /// Below `t₁`, enclosed, but without a pixel within `t₀` or textured beyond the mixing
    /// band: opaque, and counted by R-4.
    ForcedOpaque,
}

/// The alpha of one frame and the distances it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameMatte {
    /// Straight alpha per pixel, in scan order, `0` to `255`.
    pub alpha: Vec<u8>,
    /// OKLab distance of each pixel to the measured key, in scan order.
    pub distance: Vec<f32>,
    /// The class of each pixel, in scan order.
    pub class: Vec<PixelClass>,
    /// Pixels with alpha 255.
    pub opaque_px: u64,
}

/// Buffers reused across the frames of one clip.
#[derive(Debug, Default)]
pub struct FrameScratch {
    pub(super) label: Vec<u32>,
    pub(super) stack: Vec<usize>,
    pub(super) pixels: Vec<usize>,
    pub(super) values: Vec<f32>,
    pub(super) distance: Vec<u32>,
    pub(super) source: Vec<u32>,
    pub(super) queue: VecDeque<usize>,
    pub(super) depth: Vec<u32>,
    pub(super) luma_edge: Vec<u32>,
    pub(super) cases: Vec<super::rim::RimCase>,
}

/// One quantisation step of alpha: `255`.
const ALPHA_STEPS: f32 = 255.0;

/// A share or alpha in `0..=1` as a byte, rounded to the nearest step.
#[must_use]
pub fn quantise(unit: f32) -> u8 {
    // `as` saturates and maps NaN to 0, the same on every host.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = (unit.clamp(0.0, 1.0) * ALPHA_STEPS + 0.5) as u8;
    byte
}

/// The colour alpha of a pixel `distance` from the key on the ramp `t₀`, `t₁` (D-5).
#[must_use]
pub fn ramp_alpha(distance: f32, measurement: &KeyMeasurement) -> f32 {
    let width = measurement.ramp_end - measurement.ramp_start;
    ((distance - measurement.ramp_start) / width).clamp(0.0, 1.0)
}

/// Pulls the alpha of `frame` (see the module docs). `at` names the clip and the frame index
/// in errors.
///
/// # Errors
/// R-3 [`MatteError::UnitAtEdge`], R-4 [`MatteError::KeyInUnit`] and R-5
/// [`MatteError::CoverageOutOfRange`].
pub fn frame_alpha(
    frame: &RgbaImage,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    scratch: &mut FrameScratch,
    at: (&str, usize),
) -> Result<FrameMatte, MatteError> {
    let (width, height) = frame.dimensions();
    let distance: Vec<f32> = frame
        .pixels()
        .map(|p| oklab_distance(oklab_from_srgb([p[0], p[1], p[2]]), measurement.key_oklab))
        .collect();
    check_edge(&distance, (width, height), measurement, spec, at)?;
    let size = (width as usize, height as usize);
    let class = classify(&distance, size, measurement, spec, scratch);
    let alpha: Vec<u8> = class
        .iter()
        .zip(&distance)
        .map(|(class, d)| match class {
            PixelClass::Background | PixelClass::Hole => quantise(ramp_alpha(*d, measurement)),
            PixelClass::Unit | PixelClass::ForcedOpaque => u8::MAX,
        })
        .collect();
    let matte = FrameMatte {
        opaque_px: alpha.iter().map(|a| u64::from(*a == u8::MAX)).sum(),
        alpha,
        distance,
        class,
    };
    check_key_in_unit(&matte, size, measurement, spec, scratch, at)?;
    check_coverage(&matte, spec, at)?;
    Ok(matte)
}

/// R-3: the first pixel in scan order with `d ≥ t₁` within `edge_margin_permille` of the
/// frame's height from any edge.
fn check_edge(
    distance: &[f32],
    (width, height): (u32, u32),
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    (clip, frame): (&str, usize),
) -> Result<(), MatteError> {
    let margin =
        u64::from(height) * u64::from(spec.edge_margin_permille) / u64::from(super::PER_MILLE);
    let margin = u32::try_from(margin).unwrap_or(u32::MAX);
    if margin == 0 {
        return Ok(());
    }
    let size = (width, height);
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    for ((x, y), d) in pixels.zip(distance) {
        if *d >= measurement.ramp_end && measure::in_band(x, y, size, margin) {
            return Err(MatteError::UnitAtEdge {
                clip: clip.to_string(),
                frame,
                x,
                y,
                distance: *d,
                margin_px: margin,
            });
        }
    }
    Ok(())
}

/// D-6: classes every pixel by its distance and its connectivity through key-coloured pixels,
/// with Amendment 7's hole rule (H-1 and H-2, see the module docs).
///
/// The interior of every enclosed component comes from one search per frame: the Chebyshev
/// distance to the nearest unit pixel (`d ≥ t₁`) up to `key_in_unit_clearance_px`. For a pixel
/// of an enclosed component `C` that is its distance to `∂C`: the nearest pixel outside `C` is
/// a unit pixel, because a key-coloured pixel next to `C`'s nearest ring would belong to `C`.
fn classify(
    distance: &[f32],
    (width, height): (usize, usize),
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    scratch: &mut FrameScratch,
) -> Vec<PixelClass> {
    let keyish = |index: usize| distance[index] < measurement.ramp_end;
    let mut class = vec![PixelClass::Unit; distance.len()];
    let on_border = |index: usize| {
        let (x, y) = (index % width, index / width);
        x == 0 || y == 0 || x + 1 == width || y + 1 == height
    };
    grid::reach(
        (width, height),
        |index| !keyish(index),
        spec.key_in_unit_clearance_px,
        (&mut scratch.distance, &mut scratch.source),
        &mut scratch.queue,
    );
    let to_unit = &scratch.distance;
    let values = &mut scratch.values;
    let t0 = measurement.ramp_start;
    grid::components(
        (width, height),
        keyish,
        &mut scratch.label,
        &mut scratch.stack,
        &mut scratch.pixels,
        |_, pixels| {
            let verdict = if pixels.iter().any(|index| on_border(*index)) {
                PixelClass::Background
            } else if is_hole(pixels, distance, to_unit, t0, values) {
                PixelClass::Hole
            } else {
                PixelClass::ForcedOpaque
            };
            for index in pixels {
                class[*index] = verdict;
            }
        },
    );
    class
}

/// Amendment 7's hole test of the enclosed component `pixels`: H-1, a pixel within `t0` of the
/// key; and H-2, the 99th percentile distance of its interior (the pixels `to_unit` leaves
/// [`UNREACHED`]) at most `t0`, or an empty interior. `values` is scratch space.
fn is_hole(
    pixels: &[usize],
    distance: &[f32],
    to_unit: &[u32],
    t0: f32,
    values: &mut Vec<f32>,
) -> bool {
    if !pixels.iter().any(|index| distance[*index] <= t0) {
        return false;
    }
    values.clear();
    values.extend(
        pixels
            .iter()
            .filter(|index| to_unit[**index] == UNREACHED)
            .map(|index| distance[*index]),
    );
    if values.is_empty() {
        return true;
    }
    let rank = measure::noise_rank(values.len());
    let p99 = *values.select_nth_unstable_by(rank, f32::total_cmp).1;
    p99 <= t0
}

/// R-4: near-key pixels inside the filled silhouette, away from every transparent pixel.
fn check_key_in_unit(
    matte: &FrameMatte,
    size: (usize, usize),
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    scratch: &mut FrameScratch,
    (clip, frame): (&str, usize),
) -> Result<(), MatteError> {
    let transparent = |index: usize| {
        matches!(
            matte.class[index],
            PixelClass::Background | PixelClass::Hole
        )
    };
    grid::reach(
        size,
        transparent,
        spec.key_in_unit_clearance_px,
        (&mut scratch.distance, &mut scratch.source),
        &mut scratch.queue,
    );
    let clear = &scratch.distance;
    let ambiguous = |index: usize| {
        let d = matte.distance[index];
        let near_key = match matte.class[index] {
            PixelClass::ForcedOpaque => true,
            PixelClass::Unit => d > measurement.ramp_start && d < spec.separation_min,
            PixelClass::Background | PixelClass::Hole => false,
        };
        near_key && clear[index] == UNREACHED
    };
    let mut count = 0_u64;
    let mut largest = 0_u64;
    grid::components(
        size,
        ambiguous,
        &mut scratch.label,
        &mut scratch.stack,
        &mut scratch.pixels,
        |_, pixels| {
            count += pixels.len() as u64;
            largest = largest.max(pixels.len() as u64);
        },
    );
    let silhouette = matte
        .class
        .iter()
        .filter(|class| **class != PixelClass::Background)
        .count() as u64;
    #[allow(clippy::cast_precision_loss)]
    let share = count as f32 / silhouette.max(1) as f32;
    if share > spec.key_in_unit_max_share || largest > u64::from(spec.key_in_unit_max_blob_px) {
        return Err(MatteError::KeyInUnit {
            clip: clip.to_string(),
            frame,
            ambiguous_px: count,
            silhouette_px: silhouette,
            largest_blob_px: largest,
            max_share: spec.key_in_unit_max_share,
            max_blob_px: spec.key_in_unit_max_blob_px,
        });
    }
    Ok(())
}

/// R-5: the frame's opaque share.
fn check_coverage(
    matte: &FrameMatte,
    spec: &MatteSpec,
    (clip, frame): (&str, usize),
) -> Result<(), MatteError> {
    #[allow(clippy::cast_precision_loss)]
    let coverage = matte.opaque_px as f32 / matte.alpha.len().max(1) as f32;
    if coverage < spec.coverage_min || coverage > spec.coverage_max {
        return Err(MatteError::CoverageOutOfRange {
            clip: clip.to_string(),
            frame,
            coverage,
            min: spec.coverage_min,
            max: spec.coverage_max,
        });
    }
    Ok(())
}
