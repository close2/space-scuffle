//! One frame's alpha (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-4 to
//! D-6) and the refusals R-3 to R-5.
//!
//! # Responsibility
//! [`frame_alpha`] measures each pixel's OKLab distance `d` to the clip's measured key and:
//! 1. refuses a pixel with `d ≥ t₁` inside the edge margin (R-3, `UnitAtEdge`);
//! 2. classes the pixels (D-6): a pixel with `d ≥ t₁` is **opaque, always**; the pixels with
//!    `d < t₁` that are 8-connected to the frame border through pixels with `d < t₁` are the
//!    **background**; an enclosed region of such pixels is a **hole** that keeps its colour
//!    alpha when it holds at least `hole_min_px` pixels and its median distance is at most
//!    `t₀`, and is **forced opaque** otherwise;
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

use super::grid::{self, UNREACHED};
use super::measure::KeyMeasurement;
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
    /// Below `t₁`, enclosed, large and truly backdrop: keyed by the ramp.
    Hole,
    /// Below `t₁`, enclosed, but too small or not backdrop-like: opaque.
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
        if *d >= measurement.ramp_end && super::measure::in_band(x, y, size, margin) {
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

/// D-6: classes every pixel by its distance and its connectivity through key-coloured pixels.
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
    let values = &mut scratch.values;
    let hole_min = spec.hole_min_px as usize;
    grid::components(
        (width, height),
        keyish,
        &mut scratch.label,
        &mut scratch.stack,
        &mut scratch.pixels,
        |_, pixels| {
            let verdict = if pixels.iter().any(|index| on_border(*index)) {
                PixelClass::Background
            } else if pixels.len() >= hole_min {
                values.clear();
                values.extend(pixels.iter().map(|index| distance[*index]));
                let rank = (values.len() - 1) / 2;
                let median = *values.select_nth_unstable_by(rank, f32::total_cmp).1;
                if median <= measurement.ramp_start {
                    PixelClass::Hole
                } else {
                    PixelClass::ForcedOpaque
                }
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
    if share > spec.key_in_unit_max_share || largest > u64::from(spec.hole_min_px) {
        return Err(MatteError::KeyInUnit {
            clip: clip.to_string(),
            frame,
            ambiguous_px: count,
            silhouette_px: silhouette,
            largest_blob_px: largest,
            max_share: spec.key_in_unit_max_share,
            max_blob_px: spec.hole_min_px,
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
