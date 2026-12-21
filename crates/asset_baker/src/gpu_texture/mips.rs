//! Mip chains filtered on premultiplied linear colour, and the content rectangle of an atlas
//! (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2 and D-3).
//!
//! # Responsibility
//! - [`mip_chain`] derives every level of a frame down to 4×4 texels: each level halves the
//!   previous with a 2×2 box filter on **premultiplied linear** colour and stores straight
//!   sRGB again. Filtering straight colour would pull the colour of transparent texels (the
//!   backdrop's, or black) into the edge texels of lower levels.
//! - [`content_rect`] is the union of every frame's texels with alpha > 0, grown by a margin
//!   of `2^m` texels, rounded out to the trim granule [`trim_granule`] (`4 · 2^m` texels: one
//!   BC7 block of level `m`) and clamped to the frame (plan WP5).
//! - [`ContentRect::crop`] cuts a frame to the rectangle, [`ContentRect::untrim`] places a
//!   level of a trimmed chain back into a transparent frame of that level, and
//!   [`ContentRect::visible_outside`] finds a visible texel the rectangle would drop.
//!
//! # How it fits
//! `gpu_texture` calls these for each identity before BC7 encoding: every level of a GPU file
//! holds only the rectangle, which `ss.content_rect` records in frame pixels; the client's
//! bubble shader maps the frame's UV into it.
//!
//! # Why the granule is a block of level `m`
//! A rectangle whose edges lie on multiples of `4 · 2^m` frame texels starts every level
//! `j <= m` on a whole texel and a whole BC7 block of that level. Level `j` of the trimmed
//! chain is then exactly the rectangle's part of level `j` of the untrimmed chain (the box
//! filter is local), encoded into the same blocks, so a bubble sampled at any level down to
//! `m` draws the same texels trimmed or not; and a budget tier that uploads from level
//! `j <= m` starts on whole blocks, as block-compressed textures require.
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
    /// Parses an `ss.content_rect` value: `x y width height`, four unsigned integers separated
    /// by single spaces; `None` for anything else.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let mut fields = value.split(' ').map(str::parse::<u32>);
        let mut next = || fields.next()?.ok();
        let rect = Self {
            x: next()?,
            y: next()?,
            width: next()?,
            height: next()?,
        };
        fields.next().is_none().then_some(rect)
    }

    /// Whether the rectangle is non-empty and lies inside a `width` × `height` frame.
    #[must_use]
    pub fn fits(&self, width: u32, height: u32) -> bool {
        self.width > 0
            && self.height > 0
            && self
                .x
                .checked_add(self.width)
                .is_some_and(|right| right <= width)
            && self
                .y
                .checked_add(self.height)
                .is_some_and(|bottom| bottom <= height)
    }

    /// The rectangle's part of `frame` (which it must fit, [`Self::fits`]).
    #[must_use]
    pub fn crop(&self, frame: &RgbaImage) -> RgbaImage {
        image::imageops::crop_imm(frame, self.x, self.y, self.width, self.height).to_image()
    }

    /// The first texel of `frame` with alpha > 0 outside the rectangle, as `(x, y)`: content a
    /// trimmed file would drop.
    #[must_use]
    pub fn visible_outside(&self, frame: &RgbaImage) -> Option<(u32, u32)> {
        frame
            .enumerate_pixels()
            .find(|(x, y, pixel)| {
                let inside = (self.x..self.x.saturating_add(self.width)).contains(x)
                    && (self.y..self.y.saturating_add(self.height)).contains(y);
                pixel[3] != 0 && !inside
            })
            .map(|(x, y, _)| (x, y))
    }

    /// Level `level` of a trimmed chain (`trimmed`) placed back into a transparent frame of
    /// that level (`frame_size >> level` texels a side) at the rectangle's position, for
    /// drawing beside an untrimmed chain. Exact down to the trim margin's level (see the module
    /// docs); below it the position rounds down.
    #[must_use]
    pub fn untrim(&self, trimmed: &RgbaImage, frame_size: u32, level: usize) -> RgbaImage {
        let shift = u32::try_from(level).unwrap_or(u32::MAX).min(31);
        let side = (frame_size >> shift).max(1);
        let mut frame = RgbaImage::new(side, side);
        image::imageops::replace(
            &mut frame,
            trimmed,
            i64::from(self.x >> shift),
            i64::from(self.y >> shift),
        );
        frame
    }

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

/// The trim granule of a margin exponent `margin_mip`: `4 · 2^margin_mip` texels, one BC7
/// block of level `margin_mip` (see the module docs).
#[must_use]
pub fn trim_granule(margin_mip: u32) -> u32 {
    MIN_LEVEL_SIDE.checked_shl(margin_mip).unwrap_or(u32::MAX)
}

/// The content rectangle of frames of `frame_size` pixels: the union of their alpha > 0
/// texels, grown by `2^margin_mip` texels on each side, rounded out to the trim granule
/// ([`trim_granule`]) and clamped to the frame. Frames with no visible texel give the whole
/// frame (nothing is trimmed rather than everything).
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
    let side = trim_granule(margin_mip);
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
        // Union 20..=41 x 30..=33; margin 8: 12..=49 x 22..=41; granule 32: 0..64 x 0..64.
        assert_eq!(
            content_rect([&first, &second], 64, 3),
            ContentRect::full(64)
        );
        // In a larger frame the granule is visible: 128 px, margin 8, granule 32.
        let mut wide = RgbaImage::new(128, 128);
        wide.put_pixel(60, 70, Rgba([1, 2, 3, 255]));
        wide.put_pixel(90, 75, Rgba([1, 2, 3, 255]));
        // 52..=98 x 62..=83 with the margin; rounded out: 32..128 x 32..96.
        let rect = content_rect([&wide], 128, 3);
        assert_eq!(
            rect,
            ContentRect {
                x: 32,
                y: 32,
                width: 96,
                height: 64
            }
        );
        assert_eq!(rect.to_string(), "32 32 96 64");
        assert_eq!(ContentRect::parse("32 32 96 64"), Some(rect));
        // Margin exponent 0: a 1-texel margin (19..=42 x 29..=34) and 4-texel blocks.
        assert_eq!(
            content_rect([&first, &second], 64, 0),
            ContentRect {
                x: 16,
                y: 28,
                width: 28,
                height: 8
            }
        );
        assert_eq!(trim_granule(3), 32);
    }

    #[test]
    fn content_rect_clamps_to_the_frame_and_keeps_empty_atlases_whole() {
        let mut corner = RgbaImage::new(64, 64);
        corner.put_pixel(1, 62, Rgba([0, 0, 0, 9]));
        assert_eq!(
            content_rect([&corner], 64, 1),
            ContentRect {
                x: 0,
                y: 56,
                width: 8,
                height: 8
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

    #[test]
    fn a_rect_parses_fits_crops_and_untrims() {
        assert_eq!(ContentRect::parse("1 2 3"), None);
        assert_eq!(ContentRect::parse("1 2 3 4 5"), None);
        assert_eq!(ContentRect::parse("1  2 3 4"), None);
        assert_eq!(ContentRect::parse("-1 2 3 4"), None);
        let rect = ContentRect {
            x: 8,
            y: 4,
            width: 8,
            height: 4,
        };
        assert!(rect.fits(16, 8));
        assert!(!rect.fits(15, 8));
        assert!(!ContentRect { width: 0, ..rect }.fits(16, 8));
        assert!(!ContentRect {
            x: u32::MAX,
            ..rect
        }
        .fits(16, 8));
        let frame = RgbaImage::from_fn(16, 16, |x, y| {
            if (8..16).contains(&x) && (4..8).contains(&y) {
                Rgba([
                    u8::try_from(x).unwrap_or(0),
                    u8::try_from(y).unwrap_or(0),
                    0,
                    255,
                ])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let cropped = rect.crop(&frame);
        assert_eq!(cropped.dimensions(), (8, 4));
        assert_eq!(cropped.get_pixel(0, 0).0, [8, 4, 0, 255]);
        assert_eq!(rect.visible_outside(&frame), None);
        let mut stray = frame.clone();
        stray.put_pixel(3, 5, Rgba([0, 0, 0, 1]));
        assert_eq!(rect.visible_outside(&stray), Some((3, 5)));
        stray.put_pixel(3, 5, Rgba([0, 0, 0, 0]));
        stray.put_pixel(9, 12, Rgba([0, 0, 0, 1]));
        assert_eq!(rect.visible_outside(&stray), Some((9, 12)));
        // Level 0 back in place, every texel; level 1 at half the position.
        assert_eq!(rect.untrim(&cropped, 16, 0), frame);
        let level1 = rect.untrim(&RgbaImage::from_pixel(4, 2, Rgba([9, 9, 9, 9])), 16, 1);
        assert_eq!(level1.dimensions(), (8, 8));
        assert_eq!(level1.get_pixel(4, 2).0, [9, 9, 9, 9]);
        assert_eq!(level1.get_pixel(3, 2).0, [0, 0, 0, 0]);
    }

    #[test]
    fn a_trimmed_chain_is_the_untrimmed_chain_cropped_down_to_the_margin_level() {
        // A blob in a 128 px frame; margin 2 (granule 16): every level down to 2 is exact.
        let frame = RgbaImage::from_fn(128, 128, |x, y| {
            let dx = f64::from(x) - 70.0;
            let dy = f64::from(y) - 50.0;
            if dx * dx + dy * dy < 300.0 {
                Rgba([
                    u8::try_from(x * 2).unwrap_or(0),
                    u8::try_from(y * 2).unwrap_or(0),
                    77,
                    200,
                ])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let rect = content_rect([&frame], 128, 2);
        assert_ne!(rect, ContentRect::full(128));
        let full = mip_chain(&frame);
        let trimmed = mip_chain(&rect.crop(&frame));
        for level in 0..=2 {
            assert_eq!(
                rect.untrim(&trimmed[level], 128, level),
                full[level],
                "level {level}"
            );
        }
    }
}
