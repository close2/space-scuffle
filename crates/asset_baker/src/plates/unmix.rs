//! The colour stage of a plated frame (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`,
//! D-5 steps 2 to 4): known-backdrop unmixing, the ring hue clamp, the "nothing invented"
//! check (P-4), and premultiplied area scaling to the frame size.
//!
//! # Responsibility
//! - [`unmix_frame`] turns a decoded frame, its plate and its fitted backdrop into straight
//!   RGBA at the clip's own size. A pixel with `α ≥ opaque_alpha` keeps its decoded bytes
//!   (unmixing with `α = 1` is the identity); a partly transparent one gets
//!   `F = (C − (1 − α)·B) / α` in linear light, clamped to `0..=1`; a transparent one is
//!   `(0, 0, 0, 0)`. The pilot divided by `max(α, 0.05)`; that floor biases the premultiplied
//!   contribution `α·F` of faint haze, which is what the client composites, so it is not kept:
//!   the clamp alone bounds F (test U-P1).
//! - [`ring_clamp`] is the pilot's residual-hue clamp: on the ring of `ring_px` around the
//!   pixels below `opaque_alpha`, the component of F's OKLab chroma along the backdrop's
//!   chroma direction is held within `±ring_chroma_limit` of the nearest core pixel's (core:
//!   farther than `ring_px + 2` inside). It runs only on a backdrop whose chroma exceeds
//!   `ring_min_backdrop_chroma`; a neutral grey backdrop has no hue to spill, so on grey it
//!   is a no-op, as in the pilot.
//! - [`count_invented`] is P-4: opaque pixels more than `ring_px + 1` inside the silhouette
//!   must keep the decoded colour exactly.
//! - [`scale_premultiplied`] crops and area-scales straight RGBA in premultiplied linear
//!   integers (16 bits per channel), then returns to straight sRGB bytes, so edges neither
//!   darken nor brighten; pixels whose alpha rounds to 0 are `(0, 0, 0, 0)`.
//!
//! # How it fits
//! [`super::bake_plated_clip`] calls these on each kept frame at the clip's full size, then
//! pads, cross-fades and squares the scaled frames as matte v4's keyed frames are.
//!
//! # Invariants
//! - IEEE `+ − × ÷` in a fixed order, the checked-in sRGB tables and Newton cube root only.
//! - The area weights are the canonical decode's exact rational overlaps
//!   ([`crate::canonical_decode::area_scale`]); the result depends on the input bytes alone.

use super::backdrop::Backdrop;
use super::PlatesSpec;
use crate::canonical_decode::colour::{
    linear_from_oklab, linear_to_srgb, oklab_from_linear, srgb_to_linear,
};
use crate::framing::CropRect;
use crate::matte::grid::{reach, UNREACHED};
use image::{Rgba, RgbaImage};
use std::collections::VecDeque;

/// Unmixes one frame. `rgb` is the decoded frame (packed 8-bit sRGB), `alpha` its plate,
/// both `width·height` pixels; `backdrop` the frame's smoothed fit.
#[must_use]
pub fn unmix_frame(rgb: &[u8], alpha: &[u8], backdrop: &Backdrop, spec: &PlatesSpec) -> RgbaImage {
    let (width, height) = (backdrop.width, backdrop.height);
    let mut out = RgbaImage::new(width, height);
    for (index, (pixel, &a)) in out.pixels_mut().zip(alpha).enumerate() {
        let decoded = [rgb[3 * index], rgb[3 * index + 1], rgb[3 * index + 2]];
        *pixel = if a == 0 {
            Rgba([0, 0, 0, 0])
        } else if a >= spec.opaque_alpha {
            Rgba([decoded[0], decoded[1], decoded[2], a])
        } else {
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            let b = backdrop.at(index % width, index / width);
            let coverage = f64::from(a) / 255.0;
            let channel = |c: usize| {
                let c_lin = f64::from(srgb_to_linear(decoded[c]));
                let f = ((c_lin - (1.0 - coverage) * b[c]) / coverage).clamp(0.0, 1.0);
                linear_to_srgb(narrow(f))
            };
            Rgba([channel(0), channel(1), channel(2), a])
        };
    }
    ring_clamp(&mut out, backdrop, spec);
    out
}

/// `value` as `f32`; every caller passes a value within `0..=1`.
fn narrow(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let narrowed = value as f32;
    narrowed
}

/// The OKLab chroma `(a, b)` of the backdrop at the frame centre, and its length.
fn backdrop_chroma(backdrop: &Backdrop) -> ([f32; 2], f32) {
    let lab = oklab_from_linear(backdrop.centre().map(narrow));
    let chroma = [lab[1], lab[2]];
    (
        chroma,
        (chroma[0] * chroma[0] + chroma[1] * chroma[1]).sqrt(),
    )
}

/// The residual-hue clamp on the ring (see the module docs); a no-op on a backdrop without
/// chroma.
pub fn ring_clamp(frame: &mut RgbaImage, backdrop: &Backdrop, spec: &PlatesSpec) {
    let (direction, length) = backdrop_chroma(backdrop);
    if length <= spec.ring_min_backdrop_chroma {
        return;
    }
    let unit = [direction[0] / length, direction[1] / length];
    let size = (frame.width() as usize, frame.height() as usize);
    let alphas: Vec<u8> = frame.pixels().map(|p| p[3]).collect();
    let (mut distance, mut source, mut queue) = (Vec::new(), Vec::new(), VecDeque::new());
    reach(
        size,
        |i| alphas[i] < spec.opaque_alpha,
        spec.ring_px + 3,
        (&mut distance, &mut source),
        &mut queue,
    );
    let inside: Vec<u32> = distance.clone();
    let is_core = |i: usize| inside[i] == UNREACHED || inside[i] > spec.ring_px + 2;
    let (mut core_distance, mut core_source) = (Vec::new(), Vec::new());
    reach(
        size,
        is_core,
        RING_CORE_SEARCH_PX,
        (&mut core_distance, &mut core_source),
        &mut queue,
    );
    let labs: Vec<[f32; 3]> = frame
        .pixels()
        .map(|p| oklab_from_linear([p[0], p[1], p[2]].map(srgb_to_linear)))
        .collect();
    let along = |lab: &[f32; 3]| lab[1] * unit[0] + lab[2] * unit[1];
    for (index, pixel) in frame.pixels_mut().enumerate() {
        let on_ring =
            alphas[index] > 0 && inside[index] != UNREACHED && inside[index] <= spec.ring_px;
        if !on_ring {
            continue;
        }
        let reference = usize::try_from(core_source[index])
            .ok()
            .filter(|_| core_source[index] != UNREACHED)
            .map_or(0.0, |core| along(&labs[core]));
        let own = along(&labs[index]);
        let high = reference.max(0.0) + spec.ring_chroma_limit;
        let low = reference.min(0.0) - spec.ring_chroma_limit;
        let shift = own.clamp(low, high) - own;
        if shift == 0.0 {
            continue;
        }
        let mut lab = labs[index];
        lab[1] += shift * unit[0];
        lab[2] += shift * unit[1];
        let [r, g, b] = linear_from_oklab(lab).map(linear_to_srgb);
        *pixel = Rgba([r, g, b, pixel[3]]);
    }
}

/// How far the ring clamp looks for a core pixel, in pixels; a ring pixel with no core within
/// this reach is clamped about zero chroma.
pub const RING_CORE_SEARCH_PX: u32 = 32;

/// P-4: the number of pixels with `α ≥ opaque_alpha` more than `ring_px + 1` pixels inside the
/// silhouette whose colour differs from the decoded frame `rgb`.
#[must_use]
pub fn count_invented(frame: &RgbaImage, rgb: &[u8], spec: &PlatesSpec) -> u64 {
    let size = (frame.width() as usize, frame.height() as usize);
    let (mut distance, mut source, mut queue) = (Vec::new(), Vec::new(), VecDeque::new());
    reach(
        size,
        |i| frame.as_raw()[4 * i + 3] < spec.opaque_alpha,
        spec.ring_px + 2,
        (&mut distance, &mut source),
        &mut queue,
    );
    frame
        .pixels()
        .enumerate()
        .filter(|(index, pixel)| {
            let deep = distance[*index] == UNREACHED || distance[*index] > spec.ring_px + 1;
            deep && pixel[3] >= spec.opaque_alpha && pixel.0[..3] != rgb[3 * index..3 * index + 3]
        })
        .count() as u64
}

/// The taps of one output pixel along one axis (the canonical decode's exact area overlaps).
struct Taps {
    first: usize,
    weights: Vec<u64>,
}

/// The area filter from `source` to `output` pixels along one axis.
fn axis_taps(source: u32, output: u32) -> Vec<Taps> {
    let (s, d) = (u64::from(source), u64::from(output));
    (0..d)
        .map(|i| {
            let (start, end) = (i * s, (i + 1) * s);
            let first = start / d;
            let last = (end - 1) / d;
            Taps {
                first: usize::try_from(first).unwrap_or(usize::MAX),
                weights: (first..=last)
                    .map(|k| end.min((k + 1) * d) - start.max(k * d))
                    .collect(),
            }
        })
        .collect()
}

/// The full scale of a premultiplied 16-bit channel.
const FULL: f64 = 65_535.0;

/// Crops `crop` out of the straight frame and area-scales it to `output` (width, height) in
/// premultiplied linear 16-bit integers, returning straight sRGB with 8-bit alpha. `output`
/// must be non-zero and `crop` inside the frame.
#[must_use]
pub fn scale_premultiplied(frame: &RgbaImage, crop: CropRect, output: (u32, u32)) -> RgbaImage {
    // PERFORMANCE RATIONALE:
    // Why: premultiplied linear area scaling of a 1280×720 frame runs once per kept frame of
    // every plated state; floats per tap would cost a conversion per tap.
    // What: each source pixel is converted once to premultiplied linear u16, the separable
    // passes accumulate integer weights in u64, and one rounding division ends each channel.
    // Trade-off: a 16-bit intermediate (below 1/65535 per channel) instead of exact reals; the
    // result is bit-identical on every host.
    let width = frame.width() as usize;
    let premultiplied: Vec<[u64; 4]> = (crop.y..crop.y + crop.height)
        .flat_map(|y| (crop.x..crop.x + crop.width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let p = frame.as_raw()[4 * (y as usize * width + x as usize)..][..4].to_vec();
            let coverage = f64::from(p[3]) / 255.0;
            let channel = |c: usize| {
                let value = f64::from(srgb_to_linear(p[c])) * coverage * FULL;
                round_u64(value)
            };
            [channel(0), channel(1), channel(2), u64::from(p[3]) * 257]
        })
        .collect();
    let columns = axis_taps(crop.width, output.0);
    let rows = axis_taps(crop.height, output.1);
    let crop_width = crop.width as usize;
    let mut horizontal = vec![[0_u64; 4]; output.0 as usize * crop.height as usize];
    for (row, sums) in premultiplied
        .chunks_exact(crop_width)
        .zip(horizontal.chunks_exact_mut(output.0 as usize))
    {
        for (taps, sum) in columns.iter().zip(sums.iter_mut()) {
            for (offset, weight) in taps.weights.iter().enumerate() {
                let pixel = row[taps.first + offset];
                for (acc, value) in sum.iter_mut().zip(pixel) {
                    *acc += weight * value;
                }
            }
        }
    }
    let denominator = u64::from(crop.width) * u64::from(crop.height);
    let mut out = RgbaImage::new(output.0, output.1);
    for (y, taps) in rows.iter().enumerate() {
        for x in 0..output.0 as usize {
            let mut acc = [0_u64; 4];
            for (offset, weight) in taps.weights.iter().enumerate() {
                let pixel = horizontal[(taps.first + offset) * output.0 as usize + x];
                for (sum, value) in acc.iter_mut().zip(pixel) {
                    *sum += weight * value;
                }
            }
            let finish = |sum: u64| (sum + denominator / 2) / denominator;
            let alpha16 = finish(acc[3]);
            let alpha = u8::try_from((alpha16 + 128) / 257).unwrap_or(u8::MAX);
            let pixel = if alpha == 0 {
                Rgba([0, 0, 0, 0])
            } else {
                // Premultiplied linear over 16-bit alpha: the straight linear colour.
                #[allow(clippy::cast_precision_loss)]
                let colour = |c: usize| {
                    let straight = finish(acc[c]) as f64 / alpha16 as f64 * 65_535.0 / FULL;
                    linear_to_srgb(narrow(straight.clamp(0.0, 1.0)))
                };
                Rgba([colour(0), colour(1), colour(2), alpha])
            };
            out.put_pixel(
                u32::try_from(x).unwrap_or(u32::MAX),
                u32::try_from(y).unwrap_or(u32::MAX),
                pixel,
            );
        }
    }
    out
}

/// `value` (non-negative, below 2⁵³) rounded to the nearest integer.
fn round_u64(value: f64) -> u64 {
    // `as` saturates and maps NaN to 0, the same on every host.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = (value + 0.5) as u64;
    rounded
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]
mod tests {
    use super::*;

    fn grey_backdrop(size: (u32, u32)) -> Backdrop {
        let mut b = Backdrop::flat([0.216, 0.216, 0.216], size.0, size.1);
        b.coefficients[0][4] = 0.01;
        b.coefficients[2][1] = -0.008;
        b
    }

    /// Composites straight `f` (linear) at alpha byte `a` over `b`, as 8-bit sRGB.
    fn mix(f: [f64; 3], a: u8, b: [f64; 3]) -> [u8; 3] {
        let coverage = f64::from(a) / 255.0;
        [0, 1, 2].map(|c| linear_to_srgb(narrow(coverage * f[c] + (1.0 - coverage) * b[c])))
    }

    #[test]
    fn unmixing_recovers_straight_and_premultiplied_colour() {
        // U-P1: synthetic mixes over a quadratic backdrop.
        let size = (16, 1);
        let backdrop = grey_backdrop(size);
        let spec = PlatesSpec::for_tests();
        for f in [
            [0.9, 0.1, 0.05],
            [0.02, 0.6, 0.8],
            [0.5, 0.5, 0.5],
            [0.0, 0.0, 0.0],
        ] {
            for a in [5_u8, 26, 64, 128, 200, 250] {
                let mut rgb = Vec::new();
                for x in 0..size.0 {
                    rgb.extend(mix(f, a, backdrop.at(x, 0)));
                }
                let alpha = vec![a; size.0 as usize];
                let out = unmix_frame(&rgb, &alpha, &backdrop, &spec);
                for pixel in out.pixels() {
                    let coverage = f64::from(a) / 255.0;
                    for c in 0..3 {
                        let got = f64::from(srgb_to_linear(pixel[c]));
                        // Premultiplied α·F, what the client composites, for every α: within
                        // the input's half sRGB step plus α times the output's (at most
                        // 0.0046 linear each), whatever α is.
                        assert!(
                            (coverage * got - coverage * f[c]).abs() <= 0.0046 * (1.0 + coverage),
                            "premultiplied f {f:?} a {a} c {c}: {got}"
                        );
                        // Straight F in linear light: the 8-bit input's rounding (at most
                        // half an sRGB step, 0.0045 linear) is divided by α, and the output
                        // byte rounds once more.
                        if a >= 26 {
                            let bound = 0.0046 / coverage + 0.0046;
                            assert!(
                                (got - f[c]).abs() <= bound,
                                "straight f {f:?} a {a} c {c}: {got} (bound {bound})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn opaque_pixels_keep_their_bytes_and_transparent_ones_are_zero() {
        let size = (3, 1);
        let backdrop = grey_backdrop(size);
        let rgb = vec![10, 20, 30, 40, 50, 60, 70, 80, 90];
        let out = unmix_frame(&rgb, &[255, 0, 254], &backdrop, &PlatesSpec::for_tests());
        assert_eq!(out.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [0, 0, 0, 0]);
        assert_eq!(out.get_pixel(2, 0).0, [70, 80, 90, 254]);
        assert_eq!(count_invented(&out, &rgb, &PlatesSpec::for_tests()), 0);
    }

    #[test]
    fn the_ring_clamp_removes_a_complementary_fringe_but_not_the_core() {
        // U-P3 on a magenta backdrop: a rim pixel over-subtracted toward green is clamped
        // back, and a pixel deep inside is unchanged.
        let size = (24, 1);
        let backdrop = Backdrop::flat([0.9, 0.0, 0.4], size.0, size.1);
        let spec = PlatesSpec::for_tests();
        let mut frame = RgbaImage::from_pixel(size.0, size.1, Rgba([120, 120, 120, 255]));
        frame.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        frame.put_pixel(1, 0, Rgba([40, 200, 40, 128]));
        let before_core = *frame.get_pixel(20, 0);
        ring_clamp(&mut frame, &backdrop, &spec);
        let rim = frame.get_pixel(1, 0);
        assert!(rim[1] < 200, "the green fringe is reduced: {rim:?}");
        assert_eq!(*frame.get_pixel(20, 0), before_core);
        // On grey the clamp does nothing.
        let mut grey = RgbaImage::from_pixel(size.0, size.1, Rgba([120, 120, 120, 255]));
        grey.put_pixel(1, 0, Rgba([40, 200, 40, 128]));
        let copy = grey.clone();
        ring_clamp(&mut grey, &grey_backdrop(size), &spec);
        assert_eq!(grey, copy);
    }

    #[test]
    fn premultiplied_scaling_keeps_edge_colour() {
        // A red pixel at half alpha next to a transparent one: the scaled pixel is red at a
        // quarter alpha, never darkened toward black.
        let mut frame = RgbaImage::new(2, 1);
        frame.put_pixel(0, 0, Rgba([255, 0, 0, 128]));
        let out = scale_premultiplied(
            &frame,
            CropRect {
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            },
            (1, 1),
        );
        assert_eq!(out.get_pixel(0, 0).0, [255, 0, 0, 64]);
        let transparent = scale_premultiplied(
            &RgbaImage::new(4, 4),
            CropRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            (2, 2),
        );
        assert!(transparent.pixels().all(|p| p.0 == [0, 0, 0, 0]));
    }
}
