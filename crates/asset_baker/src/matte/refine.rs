//! Unmixing, despill and edge padding of a keyed frame (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-7).
//!
//! # Responsibility
//! [`refine_frame`] writes the frame's straight-alpha pixels:
//! - **Unmix** where `0 < α < 1`: `F = clamp((C − (1 − α)·K) / α)` in linear RGB with the
//!   clip's measured key `K`, which removes the backdrop from edge pixels exactly under the
//!   compositing model `C = α·F + (1 − α)·K`. The stored `α` is the quantised one, so
//!   compositing the stored pixel over `K` gives `C` back.
//! - **Despill** only within `despill_band_px` of a pixel with `α < 1`: the component of the
//!   pixel's OKLab chroma along the key's chroma direction `û` is removed, at most down to 0,
//!   scaled by `clamp(1 − d / separation_min, 0, 1)` with `d` the distance of the pixel's
//!   colour, after unmixing, to the key. A pixel at least `separation_min` from the key keeps
//!   its colour, and so does an edge pixel whose unmixed colour is a genuine red or violet.
//! - **Padding:** a pixel with `α = 0` within `pad_px` of a visible pixel takes the nearest
//!   visible pixel's colour (so bilinear sampling does not pull in the key); every other
//!   `α = 0` pixel is `(0, 0, 0, 0)`.
//!
//! # How it fits
//! `matte::key_clip` calls it after `alpha::frame_alpha` on the same frame.
//!
//! # Invariants
//! - A pixel with `α = 1` farther than `despill_band_px` from every pixel with `α < 1` keeps
//!   its bytes exactly; so does a despill candidate whose scale or key-ward chroma is zero.
//! - Only exact `f32` operations and the checked-in colour tables run here.

use super::alpha::{FrameMatte, FrameScratch};
use super::grid::{self, UNREACHED};
use super::measure::KeyMeasurement;
use super::spec::MatteSpec;
use crate::canonical_decode::colour::{
    linear_to_srgb, oklab_distance, oklab_from_srgb, srgb_from_oklab, srgb_to_linear,
};
use image::{Rgba, RgbaImage};

/// The keyed frame: `frame`'s colours with `matte`'s alpha, unmixed, despilled and padded.
#[must_use]
pub fn refine_frame(
    frame: &RgbaImage,
    matte: &FrameMatte,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    scratch: &mut FrameScratch,
) -> RgbaImage {
    let (width, height) = frame.dimensions();
    let size = (width as usize, height as usize);
    let mut out = frame.clone();
    for (pixel, alpha) in out.pixels_mut().zip(&matte.alpha) {
        pixel[3] = *alpha;
        if *alpha > 0 && *alpha < u8::MAX {
            *pixel = unmix(*pixel, measurement.key_linear);
        }
    }
    despill(&mut out, matte, measurement, spec, size, scratch);
    pad(&mut out, spec.pad_px, size, scratch);
    out
}

/// `F = clamp((C − (1 − α)·K) / α)` per linear channel, for the stored alpha `pixel[3]`.
#[must_use]
pub fn unmix(pixel: Rgba<u8>, key_linear: [f32; 3]) -> Rgba<u8> {
    let alpha = f32::from(pixel[3]) / f32::from(u8::MAX);
    let channel = |c: usize| {
        let observed = srgb_to_linear(pixel[c]);
        linear_to_srgb(((observed - (1.0 - alpha) * key_linear[c]) / alpha).clamp(0.0, 1.0))
    };
    Rgba([channel(0), channel(1), channel(2), pixel[3]])
}

/// The despill of D-7 on every visible pixel within `despill_band_px` of a pixel with `α < 1`.
fn despill(
    out: &mut RgbaImage,
    matte: &FrameMatte,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    size: (usize, usize),
    scratch: &mut FrameScratch,
) {
    let [_, key_a, key_b] = measurement.key_oklab;
    let chroma = (key_a * key_a + key_b * key_b).sqrt();
    if chroma == 0.0 {
        // A grey key has no chroma direction to remove.
        return;
    }
    let direction = [key_a / chroma, key_b / chroma];
    grid::reach(
        size,
        |index| matte.alpha[index] < u8::MAX,
        spec.despill_band_px,
        (&mut scratch.distance, &mut scratch.source),
        &mut scratch.queue,
    );
    for (index, pixel) in out.pixels_mut().enumerate() {
        if pixel[3] == 0 || scratch.distance[index] == UNREACHED {
            continue;
        }
        let mut lab = oklab_from_srgb([pixel[0], pixel[1], pixel[2]]);
        let distance = oklab_distance(lab, measurement.key_oklab);
        let scale = (1.0 - distance / spec.separation_min).clamp(0.0, 1.0);
        let along = lab[1] * direction[0] + lab[2] * direction[1];
        if scale == 0.0 || along <= 0.0 {
            continue;
        }
        lab[1] -= scale * along * direction[0];
        lab[2] -= scale * along * direction[1];
        let [r, g, b] = srgb_from_oklab(lab);
        *pixel = Rgba([r, g, b, pixel[3]]);
    }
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
