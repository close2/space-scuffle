//! Mip chains filtered on premultiplied linear colour, and the content rectangle of an atlas
//! (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2 and D-3).
//!
//! # Responsibility
//! - [`mip_chain`] derives every level of a frame down to 4×4 texels: each level halves the
//!   previous with a 2×2 box filter on **premultiplied linear** colour and stores straight
//!   sRGB again. Filtering straight colour would pull the colour of transparent texels (the
//!   backdrop's, or black) into the edge texels of lower levels.
//! - [`content_rect`] is the union of every frame's texels with alpha > 0, grown by a margin
//!   of `2^m` texels, rounded out to 4-texel blocks and clamped to the frame.
//!
//! # How it fits
//! `gpu_texture` calls both for each atlas before BC7 encoding; the rectangle is recorded in
//! `ss.content_rect` (WP1 stores the whole frame until WP5 trims).
//!
//! # Invariants
//! - A texel whose 2×2 footprint is fully transparent is stored as `[0, 0, 0, 0]`, which is
//!   also what the masters hold at alpha 0 almost everywhere.
//! - Level 0 is the frame itself, byte for byte.

use image::{Rgba, RgbaImage};

/// The smallest level side the chain goes down to: one BC7 block.
pub const MIN_LEVEL_SIDE: u32 = 4;

/// A rectangle inside a frame, in frame pixels (origin top left).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl ContentRect {
    /// The whole `frame_size`-pixel square.
    #[must_use]
    pub const fn full(frame_size: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width: frame_size,
            height: frame_size,
        }
    }

    /// Share of the frame's area the rectangle covers, in per mille (rounded down).
    #[must_use]
    pub fn area_permille(&self, frame_size: u32) -> u64 {
        let frame = u64::from(frame_size) * u64::from(frame_size);
        (u64::from(self.width) * u64::from(self.height) * 1000)
            .checked_div(frame)
            .unwrap_or(0)
    }
}

impl std::fmt::Display for ContentRect {
    /// `x y width height`, the `ss.content_rect` value.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {} {}", self.x, self.y, self.width, self.height)
    }
}

/// The content rectangle of frames of `frame_size` pixels: the union of their alpha > 0
/// texels, grown by `2^margin_mip` texels on each side, rounded out to 4-texel blocks and
/// clamped to the frame. Frames with no visible texel give the whole frame (nothing is
/// trimmed rather than everything).
#[must_use]
pub fn content_rect<'a>(
    frames: impl IntoIterator<Item = &'a RgbaImage>,
    frame_size: u32,
    margin_mip: u32,
) -> ContentRect {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for frame in frames {
        for (x, y, pixel) in frame.enumerate_pixels() {
            if pixel[3] == 0 {
                continue;
            }
            bounds = Some(match bounds {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    let Some((x0, y0, x1, y1)) = bounds else {
        return ContentRect::full(frame_size);
    };
    let margin = 1_u32.checked_shl(margin_mip).unwrap_or(u32::MAX);
    let side = MIN_LEVEL_SIDE;
    let min = |v: u32| (v.saturating_sub(margin) / side) * side;
    let max =
        |v: u32| (v.saturating_add(1).saturating_add(margin).div_ceil(side) * side).min(frame_size);
    let (left, top) = (min(x0), min(y0));
    ContentRect {
        x: left,
        y: top,
        width: max(x1) - left,
        height: max(y1) - top,
    }
}

/// Number of levels of the chain of a `width` × `height` image: down to [`MIN_LEVEL_SIDE`]
/// on the longer side (one level for an image already that small).
#[must_use]
pub fn chain_length(width: u32, height: u32) -> usize {
    let mut levels = 1;
    let mut side = width.max(height);
    while side > MIN_LEVEL_SIDE {
        side /= 2;
        levels += 1;
    }
    levels
}

/// The decoding table of 8-bit sRGB to linear light.
// PERFORMANCE RATIONALE:
// Why: every texel of every level reads four sRGB texels; `powf` per channel cost most of a
// full encode's filtering time.
// What: the 256 possible inputs are converted once into a table.
// Trade-off: 1 KiB built per chain, and a level of indirection instead of the formula.
fn srgb_to_linear_table() -> [f32; 256] {
    let mut table = [0.0; 256];
    for (slot, byte) in table.iter_mut().zip(0..=u8::MAX) {
        let c = f32::from(byte) / 255.0;
        *slot = if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
    }
    table
}

/// A value in `[0, 1]` as a byte, rounded (out-of-range values clamp).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 and rounded before the cast"
)]
fn unit_to_byte(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Linear light in `[0, 1]` as an 8-bit sRGB value.
fn linear_to_srgb(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let encoded = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    unit_to_byte(encoded)
}

/// Halves `image` with a 2×2 box filter on premultiplied linear colour, storing straight sRGB
/// with the averaged alpha. Sides round down, as KTX2 level sizes do (an odd last row or
/// column is dropped; a side of 1 repeats its texel).
fn halve(image: &RgbaImage, table: &[f32; 256]) -> RgbaImage {
    let (width, height) = ((image.width() / 2).max(1), (image.height() / 2).max(1));
    let (max_x, max_y) = (image.width() - 1, image.height() - 1);
    RgbaImage::from_fn(width, height, |x, y| {
        let mut colour = [0.0_f32; 3];
        let mut alpha = 0.0_f32;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let texel = image.get_pixel((2 * x + dx).min(max_x), (2 * y + dy).min(max_y));
            let a = f32::from(texel[3]) / 255.0;
            alpha += a;
            for (sum, channel) in colour.iter_mut().zip(texel.0) {
                *sum += table[usize::from(channel)] * a;
            }
        }
        if alpha <= 0.0 {
            return Rgba([0, 0, 0, 0]);
        }
        let [r, g, b] = colour.map(|premultiplied| linear_to_srgb(premultiplied / alpha));
        let a = unit_to_byte(alpha / 4.0);
        Rgba([r, g, b, a])
    })
}

/// Every level of `frame` from itself down to [`MIN_LEVEL_SIDE`] texels on the longer side,
/// level 0 first (see the module docs for the filter).
#[must_use]
pub fn mip_chain(frame: &RgbaImage) -> Vec<RgbaImage> {
    let table = srgb_to_linear_table();
    let levels = chain_length(frame.width(), frame.height());
    let mut chain = Vec::with_capacity(levels);
    chain.push(frame.clone());
    while chain.len() < levels {
        let next = halve(&chain[chain.len() - 1], &table);
        chain.push(next);
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_512_frame_has_eight_levels_down_to_4x4() {
        let chain = mip_chain(&RgbaImage::new(512, 512));
        assert_eq!(chain.len(), 8);
        assert_eq!(chain[7].dimensions(), (4, 4));
        assert_eq!(chain_length(4, 4), 1);
        assert_eq!(chain_length(200, 100), 7);
    }

    #[test]
    fn premultiplied_filtering_keeps_backdrop_colour_out_of_edges() {
        // Left half opaque red; right half fully transparent but green (a backdrop's colour).
        let frame = RgbaImage::from_fn(8, 8, |x, _| {
            if x < 3 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 255, 0, 0])
            }
        });
        let chain = mip_chain(&frame);
        let level1 = &chain[1];
        // The edge texel covers one red and one transparent column: red at half alpha, with
        // none of the transparent texels' green.
        let edge = level1.get_pixel(1, 0);
        assert_eq!(edge.0, [255, 0, 0, 128]);
        // A footprint with no visible texel is stored as transparent black.
        assert_eq!(level1.get_pixel(3, 0).0, [0, 0, 0, 0]);
        // Level 0 is the frame, byte for byte.
        assert_eq!(chain[0], frame);
    }

    #[test]
    fn filtering_averages_in_linear_light() {
        // Black and white average to linear 0.5, sRGB 188, not 128.
        let frame = RgbaImage::from_fn(8, 8, |x, _| {
            let v = if x % 2 == 0 { 0 } else { 255 };
            Rgba([v, v, v, 255])
        });
        let chain = mip_chain(&frame);
        assert_eq!(chain[1].get_pixel(0, 0).0, [188, 188, 188, 255]);
    }

    #[test]
    fn content_rect_unions_frames_and_rounds_out_with_the_margin() {
        let mut first = RgbaImage::new(64, 64);
        first.put_pixel(20, 30, Rgba([1, 2, 3, 255]));
        let mut second = RgbaImage::new(64, 64);
        second.put_pixel(41, 33, Rgba([1, 2, 3, 1]));
        // Union 20..=41 x 30..=33; margin 8: 12..=49 x 22..=41; blocks: 12..52 x 20..44.
        let rect = content_rect([&first, &second], 64, 3);
        assert_eq!(
            rect,
            ContentRect {
                x: 12,
                y: 20,
                width: 40,
                height: 24
            }
        );
        assert_eq!(rect.to_string(), "12 20 40 24");
        assert_eq!(
            rect.x % 4 + rect.y % 4 + rect.width % 4 + rect.height % 4,
            0
        );
    }

    #[test]
    fn content_rect_clamps_to_the_frame_and_keeps_empty_atlases_whole() {
        let mut corner = RgbaImage::new(64, 64);
        corner.put_pixel(1, 62, Rgba([0, 0, 0, 9]));
        assert_eq!(
            content_rect([&corner], 64, 3),
            ContentRect {
                x: 0,
                y: 52,
                width: 12,
                height: 12
            }
        );
        let opaque = RgbaImage::from_pixel(64, 64, Rgba([5, 5, 5, 255]));
        assert_eq!(content_rect([&opaque], 64, 3), ContentRect::full(64));
        assert_eq!(
            content_rect([&RgbaImage::new(64, 64)], 64, 3),
            ContentRect::full(64)
        );
        assert_eq!(ContentRect::full(64).area_permille(64), 1000);
    }
}
