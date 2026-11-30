//! Refinement of a keyed frame's rim and edge padding (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-7 as Amendment 2 replaces it
//! for the edge band).
//!
//! # Responsibility
//! [`refine_frame`] writes the frame's straight-alpha pixels:
//! - **The rim** (`α₆ > 0` and within `despill_band_px` of a pixel with `α₆ < 1`, the ramp
//!   pixels included): `rim` fits each pixel as a mix of a nearby donor and the measured key,
//!   lowers its alpha where the fit is accepted, unmixes its colour **in encoded sRGB values**
//!   (the space the decode's area scaler and 4:2:0 chroma mix in, A2.1 cause 3) and limits its
//!   key-ward chroma to its donor's (A2.5). Every pixel with `0 < α₆ < 1` is on the rim, so this
//!   is the only unmixing.
//! - **Padding:** a pixel with `α = 0` within `pad_px` of a visible pixel takes the nearest
//!   visible pixel's colour (so bilinear sampling does not pull in the key); every other
//!   `α = 0` pixel is `(0, 0, 0, 0)`.
//!
//! # How it fits
//! `matte::key_clip` calls it after `alpha::frame_alpha` on the same frame, with the clip's
//! constants.
//!
//! # Invariants
//! - A visible pixel off the rim keeps its bytes exactly, alpha 255 included; no pixel's alpha
//!   rises above `α₆`.
//! - Only integer arithmetic, exact `f32` operations and the checked-in colour tables run here.

use super::alpha::{FrameMatte, FrameScratch};
use super::grid::{self, UNREACHED};
use super::measure::KeyMeasurement;
use super::rim::{self, RimCase, RimConstants, RimCounts, RimFrame};
use super::spec::MatteSpec;
use image::{Rgba, RgbaImage};

/// The keyed frame: `frame`'s colours with `matte`'s alpha, its rim refined and its transparent
/// pixels padded, and the count of each rim case. The case of every pixel is left in
/// `scratch.cases`.
#[must_use]
pub fn refine_frame(
    frame: &RgbaImage,
    matte: &FrameMatte,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    scratch: &mut FrameScratch,
) -> (RgbaImage, RimCounts) {
    let (width, height) = frame.dimensions();
    let size = (width as usize, height as usize);
    let cap = spec.foreground_radius_px + 1;
    grid::reach(
        size,
        |index| matte.alpha[index] < u8::MAX,
        spec.foreground_radius_px,
        (&mut scratch.distance, &mut scratch.source),
        &mut scratch.queue,
    );
    scratch.depth.clear();
    scratch.depth.extend(
        scratch
            .distance
            .iter()
            .map(|d| if *d == UNREACHED { cap } else { *d }),
    );
    let constants = RimConstants::new(measurement, spec);
    let raw = frame.as_raw();
    grid::reach(
        size,
        |index| {
            matte.alpha[index] == u8::MAX
                && constants.luma_distinct([raw[4 * index], raw[4 * index + 1], raw[4 * index + 2]])
        },
        constants.chroma_reach(),
        (&mut scratch.distance, &mut scratch.source),
        &mut scratch.queue,
    );
    scratch.luma_edge.clear();
    scratch.luma_edge.extend_from_slice(&scratch.distance);
    let rim_frame = RimFrame {
        raw,
        size,
        matte,
        depth: &scratch.depth,
        luma_edge: &scratch.luma_edge,
    };
    let mut out = frame.clone();
    let mut counts = RimCounts::default();
    scratch.cases.clear();
    for (index, pixel) in out.pixels_mut().enumerate() {
        let alpha = matte.alpha[index];
        let case = if alpha > 0 && scratch.depth[index] <= spec.despill_band_px {
            let refined = rim::refine_pixel(&rim_frame, &constants, index);
            *pixel = Rgba(refined.rgba);
            refined.case
        } else {
            pixel[3] = alpha;
            RimCase::NotRim
        };
        counts.add(case);
        scratch.cases.push(case);
    }
    pad(&mut out, spec.pad_px, size, scratch);
    (out, counts)
}

/// The padding of D-7 on a frame refined elsewhere (the keyed cross-fade of A3.2 pads each
/// blended frame again): transparent pixels within `pad_px` of a visible one take the nearest
/// visible pixel's colour, every other transparent pixel is `(0, 0, 0, 0)`.
pub fn pad_frame(frame: &mut RgbaImage, pad_px: u32) {
    let size = (frame.width() as usize, frame.height() as usize);
    pad(frame, pad_px, size, &mut FrameScratch::default());
}

/// The padding of D-7: transparent pixels near a visible one take its colour, the rest are
/// `(0, 0, 0, 0)`.
fn pad(out: &mut RgbaImage, pad_px: u32, size: (usize, usize), scratch: &mut FrameScratch) {
    let visible: Vec<bool> = out.pixels().map(|pixel| pixel[3] > 0).collect();
    grid::reach(
        size,
        |index| visible[index],
        pad_px,
        (&mut scratch.distance, &mut scratch.source),
        &mut scratch.queue,
    );
    let sources: Vec<Option<[u8; 3]>> = scratch
        .source
        .iter()
        .map(|source| {
            let index = usize::try_from(*source)
                .ok()
                .filter(|_| *source != UNREACHED)?;
            let pixel = out.as_raw().get(4 * index..4 * index + 3)?;
            Some([pixel[0], pixel[1], pixel[2]])
        })
        .collect();
    for (pixel, source) in out.pixels_mut().zip(sources) {
        if pixel[3] > 0 {
            continue;
        }
        *pixel = match source {
            Some([r, g, b]) => Rgba([r, g, b, 0]),
            None => Rgba([0, 0, 0, 0]),
        };
    }
}
