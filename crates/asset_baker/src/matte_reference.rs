//! The independent reference matte (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`,
//! D-11): a witness the matte v2 tests and the contact sheet compare the production matte with.
//!
//! # Responsibility
//! A **colour-difference** matte in the style of Vlahos's blue- and green-screen keys, written
//! without any part of `crate::matte`:
//! - The declared key's channels are split into **dominant** channels (those above the midpoint
//!   of the key's largest and smallest channel) and the others. For a red-blue key such as
//!   `#FF00AA` that is `{R, B}` against `{G}`; for a primary such as green it is `{G}` against
//!   `{R, B}`. [`ReferenceKey::score`] is the smallest dominant channel minus the largest other
//!   channel, in linear light: `s(p) = min(R, B) − G` for `#FF00AA`, D-11's formula, and
//!   `G − max(R, B)` for green, the classic one.
//! - `s_K` is the median score of the border band of every frame of the clip
//!   ([`ReferenceKey::measure`]), and `α_cd = clamp(1 − s(p) / s_K, 0, 1)`.
//! - A colour-difference key cannot see hue within the key's channel family (violet on a
//!   rose-magenta key scores like a key mix). So, as Amendment 3 (A3.6b) adds,
//!   `α_ref = max(α_cd, α_g)`, where `α_g = max_c (C_c − K_c) / (B_c − K_c)` in this module's
//!   linear light, `K` the border's per-channel median and `B_c` 1 where `C_c > K_c`, 0 where
//!   `C_c < K_c`: the least fraction at which `C` can be a mix of an in-gamut colour over `K`.
//!   For any true mix `α_g ≤ α`, so the term never claims more than the truth.
//! - [`ReferenceFrame::of`] binarises `α_ref` at one half, floods the frame's **outside** from
//!   its border through 4-connected pixels below one half, calls every other pixel below one
//!   half a **hole** (enclosed and key-coloured by this rule) and every pixel at or above one
//!   half **inside**, and erodes the inside by two pixels for the **interior**.
//!
//! # How it fits
//! `matte_check` measures the production matte of a keyed state against a [`ReferenceFrame`] of
//! each kept frame (tests T-2 to T-6 of the plan's §6), and `matte_sheet` draws the difference.
//! The bake never calls this module.
//!
//! # Invariants
//! - **Independent of the production matte.** No OKLab, no noise floor, no ramp, no
//!   8-connected background and no hole size: a different formula on the clip's own pixels,
//!   with no hand-painted region and no per-unit parameter. The border colour it measures for
//!   `α_g` is its own median in its own linear light; sharing the compositing model's gamut law
//!   shares no code. This module
//!   imports nothing from `crate::matte` or `crate::canonical_decode` (its sRGB decode is its
//!   own), and a unit test reads this source to pin that.
//! - Exact for a neutral foreground: a straight mix `α·F + (1 − α)·K` of a grey `F` over the key
//!   scores `(1 − α)·s_K`, so `α_ref = α`.

use crate::framing::BAND_DIVISOR;
use image::RgbaImage;
use std::collections::VecDeque;

/// Where `α_ref` is binarised into inside and key-coloured (D-11).
pub const MASK_THRESHOLD: f32 = 0.5;

/// How far the inside is eroded for the interior, in pixels (Chebyshev distance; D-11).
pub const INTERIOR_EROSION_PX: u32 = 2;

/// A distance that no pixel reached (no source pixel exists in the frame).
pub const UNREACHED: u32 = u32::MAX;

/// Why a reference matte cannot be computed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ReferenceError {
    /// The clip has no frames.
    #[error("reference matte: the clip has no frames")]
    NoFrames,
    /// The clip's frames differ in size.
    #[error("reference matte: frame {frame} is {width}x{height}, frame 0 is {first_width}x{first_height}")]
    FrameSizeMismatch {
        /// The first frame of another size.
        frame: usize,
        /// Its width in pixels.
        width: u32,
        /// Its height in pixels.
        height: u32,
        /// Frame 0's width in pixels.
        first_width: u32,
        /// Frame 0's height in pixels.
        first_height: u32,
    },
    /// The key's three channels are equal, so no channel dominates and no score exists.
    #[error("reference matte: the key #{:02x}{:02x}{:02x} is grey; a colour-difference key needs dominant channels", key[0], key[1], key[2])]
    GreyKey {
        /// The declared key, sRGB bytes.
        key: [u8; 3],
    },
    /// The border's median score is not positive: the border is not of the key's kind.
    #[error("reference matte: the border's median score {score} for the key #{:02x}{:02x}{:02x} is not positive", key[0], key[1], key[2])]
    BorderNotKeyed {
        /// The declared key, sRGB bytes.
        key: [u8; 3],
        /// The median score of the border band, in linear light (0 to 1).
        score: f64,
    },
}

/// The reference's view of a clip's key: its dominant channels and the backdrop's score.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceKey {
    /// The declared key, sRGB bytes.
    pub key_srgb: [u8; 3],
    /// Which channels (R, G, B) dominate the key.
    pub dominant: [bool; 3],
    /// `s_K`: the median score of the border band over every frame, in linear light.
    pub backdrop_score: f64,
    /// The border band's per-channel median over every frame, in linear light (A3.6b).
    pub backdrop_linear: [f64; 3],
    /// sRGB byte to linear light, the IEC 61966-2-1 curve evaluated in `f64`.
    linear: [f64; 256],
}

/// sRGB byte to linear light by the IEC 61966-2-1 formula, in `f64`.
fn srgb_decode(byte: u8) -> f64 {
    /// Below this encoded value the curve is linear.
    const LINEAR_KNEE: f64 = 0.040_45;
    /// Slope of the linear segment.
    const LINEAR_SLOPE: f64 = 12.92;
    /// Offset of the power segment.
    const POWER_OFFSET: f64 = 0.055;
    /// Exponent of the power segment.
    const POWER_EXPONENT: f64 = 2.4;
    let encoded = f64::from(byte) / f64::from(u8::MAX);
    if encoded <= LINEAR_KNEE {
        encoded / LINEAR_SLOPE
    } else {
        ((encoded + POWER_OFFSET) / (1.0 + POWER_OFFSET)).powf(POWER_EXPONENT)
    }
}

impl ReferenceKey {
    /// Measures `s_K` on the border band (`max(1, short_side / BAND_DIVISOR)` pixels on every
    /// side) of every frame of a clip shot on `key_srgb`.
    ///
    /// # Errors
    /// [`ReferenceError::NoFrames`], [`ReferenceError::FrameSizeMismatch`],
    /// [`ReferenceError::GreyKey`] and [`ReferenceError::BorderNotKeyed`].
    pub fn measure(frames: &[RgbaImage], key_srgb: [u8; 3]) -> Result<Self, ReferenceError> {
        let (width, height) = uniform_size(frames)?;
        let high = key_srgb.iter().copied().max().unwrap_or_default();
        let low = key_srgb.iter().copied().min().unwrap_or_default();
        if high == low {
            return Err(ReferenceError::GreyKey { key: key_srgb });
        }
        let midpoint = u16::from(high) + u16::from(low);
        // PERFORMANCE RATIONALE:
        // Why: the reference scores every pixel of every kept frame of every keyed state.
        // What: the 256 sRGB-to-linear values are computed once per key, not per pixel.
        // Trade-off: 2 KiB per key; the values are the formula's, bit for bit.
        let mut linear = [0.0_f64; 256];
        for (byte, value) in (0..=u8::MAX).zip(linear.iter_mut()) {
            *value = srgb_decode(byte);
        }
        let mut key = Self {
            key_srgb,
            dominant: key_srgb.map(|channel| 2 * u16::from(channel) > midpoint),
            backdrop_score: 0.0,
            backdrop_linear: [0.0; 3],
            linear,
        };
        let band = (width.min(height) / BAND_DIVISOR).max(1);
        let mut scores = Vec::new();
        let mut channels: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for frame in frames {
            for (x, y, pixel) in frame.enumerate_pixels() {
                let in_band = x < band || y < band || x >= width - band || y >= height - band;
                if in_band {
                    scores.push(key.score([pixel[0], pixel[1], pixel[2]]));
                    for (c, values) in channels.iter_mut().enumerate() {
                        values.push(key.linear[usize::from(pixel[c])]);
                    }
                }
            }
        }
        let middle = scores.len() / 2;
        for (c, values) in channels.iter_mut().enumerate() {
            let (_, median, _) = values.select_nth_unstable_by(middle, f64::total_cmp);
            key.backdrop_linear[c] = *median;
        }
        let (_, median, _) = scores.select_nth_unstable_by(middle, f64::total_cmp);
        key.backdrop_score = *median;
        if key.backdrop_score.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return Err(ReferenceError::BorderNotKeyed {
                key: key_srgb,
                score: key.backdrop_score,
            });
        }
        Ok(key)
    }

    /// The colour-difference score of a pixel: the smallest dominant channel minus the largest
    /// other channel, in linear light (−1 to 1).
    #[must_use]
    pub fn score(&self, rgb: [u8; 3]) -> f64 {
        let mut dominant_min = f64::INFINITY;
        let mut other_max = f64::NEG_INFINITY;
        for (channel, byte) in rgb.iter().enumerate() {
            let value = self.linear[usize::from(*byte)];
            if self.dominant[channel] {
                dominant_min = dominant_min.min(value);
            } else {
                other_max = other_max.max(value);
            }
        }
        dominant_min - other_max
    }

    /// The gamut term `α_g` of a pixel (A3.6b): the least fraction at which it can be a mix of
    /// an in-gamut colour over the border's median, in linear light (0 to 1).
    #[must_use]
    pub fn gamut_alpha(&self, rgb: [u8; 3]) -> f64 {
        (0..3)
            .map(|c| {
                let seen = self.linear[usize::from(rgb[c])];
                let back = self.backdrop_linear[c];
                let (rise, room) = if seen > back {
                    (seen - back, 1.0 - back)
                } else {
                    (back - seen, back)
                };
                if rise > 0.0 && room > 0.0 {
                    rise / room
                } else {
                    0.0
                }
            })
            .fold(0.0, f64::max)
    }

    /// `α_ref = max(clamp(1 − s(p) / s_K, 0, 1), α_g)` of a pixel (D-11, A3.6b).
    #[must_use]
    pub fn alpha(&self, rgb: [u8; 3]) -> f32 {
        let colour_difference = (1.0 - self.score(rgb) / self.backdrop_score).clamp(0.0, 1.0);
        let alpha = colour_difference.max(self.gamut_alpha(rgb)).clamp(0.0, 1.0);
        // Narrowing a value in 0..=1 to `f32` loses only precision far below a byte step.
        #[allow(clippy::cast_possible_truncation)]
        let alpha = alpha as f32;
        alpha
    }
}

/// The common size of `frames`.
fn uniform_size(frames: &[RgbaImage]) -> Result<(u32, u32), ReferenceError> {
    let first = frames.first().ok_or(ReferenceError::NoFrames)?;
    let (first_width, first_height) = first.dimensions();
    for (frame, image) in frames.iter().enumerate() {
        let (width, height) = image.dimensions();
        if (width, height) != (first_width, first_height) {
            return Err(ReferenceError::FrameSizeMismatch {
                frame,
                width,
                height,
                first_width,
                first_height,
            });
        }
    }
    Ok((first_width, first_height))
}

/// The reference's class of a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceRegion {
    /// Key-coloured (`α_ref` below one half) and 4-connected to the frame border through such
    /// pixels: the backdrop around the unit.
    Outside,
    /// Key-coloured but enclosed by the unit: backdrop seen through it (between legs, say).
    Hole,
    /// `α_ref` at least one half: the unit.
    Inside,
}

impl ReferenceRegion {
    /// Whether the pixel is reference background: outside or a hole.
    #[must_use]
    pub fn is_background(self) -> bool {
        self != Self::Inside
    }
}

/// The reference matte of one frame, every vector in scan order.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `α_ref` of each pixel, 0 to 1.
    pub alpha: Vec<f32>,
    /// The class of each pixel.
    pub region: Vec<ReferenceRegion>,
    /// Whether each pixel is interior: inside, farther than [`INTERIOR_EROSION_PX`] from every
    /// background pixel and from the frame's edge.
    pub interior: Vec<bool>,
    /// Chebyshev distance of each pixel to the nearest reference background pixel, outside or
    /// hole (0 for a background pixel), in pixels; [`UNREACHED`] when the frame has none.
    pub to_background: Vec<u32>,
    /// Chebyshev distance of each pixel to the nearest outside pixel (0 for an outside pixel),
    /// in pixels; [`UNREACHED`] when the frame has none.
    pub to_outside: Vec<u32>,
    /// Chebyshev distance of each pixel to the nearest inside pixel (0 for an inside pixel), in
    /// pixels; [`UNREACHED`] when the frame has none.
    pub to_inside: Vec<u32>,
}

impl ReferenceFrame {
    /// The reference matte of `frame` under `key`.
    #[must_use]
    pub fn of(frame: &RgbaImage, key: &ReferenceKey) -> Self {
        let (width, height) = frame.dimensions();
        let alpha: Vec<f32> = frame
            .pixels()
            .map(|pixel| key.alpha([pixel[0], pixel[1], pixel[2]]))
            .collect();
        let size = (width as usize, height as usize);
        let keyed: Vec<bool> = alpha.iter().map(|a| *a < MASK_THRESHOLD).collect();
        let outside = flood_from_border(&keyed, size);
        let region: Vec<ReferenceRegion> = keyed
            .iter()
            .zip(&outside)
            .map(|(keyed, outside)| match (keyed, outside) {
                (_, true) => ReferenceRegion::Outside,
                (true, false) => ReferenceRegion::Hole,
                (false, false) => ReferenceRegion::Inside,
            })
            .collect();
        let to_background = chebyshev_distance(size, |index| region[index].is_background());
        let to_outside =
            chebyshev_distance(size, |index| region[index] == ReferenceRegion::Outside);
        let to_inside = chebyshev_distance(size, |index| region[index] == ReferenceRegion::Inside);
        let interior = (0..region.len())
            .map(|index| {
                let (x, y) = (index % size.0, index / size.0);
                let from_edge = x.min(y).min(size.0 - 1 - x).min(size.1 - 1 - y);
                region[index] == ReferenceRegion::Inside
                    && to_background[index] > INTERIOR_EROSION_PX
                    && from_edge >= INTERIOR_EROSION_PX as usize
            })
            .collect();
        Self {
            width,
            height,
            alpha,
            region,
            interior,
            to_background,
            to_outside,
            to_inside,
        }
    }

    /// Share of the frame's pixels that are inside: the reference mask's coverage (0 to 1).
    #[must_use]
    pub fn coverage(&self) -> f64 {
        let inside = self
            .region
            .iter()
            .filter(|region| **region == ReferenceRegion::Inside)
            .count();
        ratio(inside, self.region.len())
    }
}

/// `part / whole` as `f64`, 0 for an empty whole.
#[must_use]
pub fn ratio(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    // Pixel counts of one frame are far below 2^52, so the conversion is exact.
    #[allow(clippy::cast_precision_loss)]
    let share = part as f64 / whole as f64;
    share
}

/// The pixels of `mask` 4-connected to the frame border through pixels of `mask`.
fn flood_from_border(mask: &[bool], (width, height): (usize, usize)) -> Vec<bool> {
    let mut reached = vec![false; mask.len()];
    let mut stack: Vec<usize> = (0..mask.len())
        .filter(|index| {
            let (x, y) = (index % width, index / width);
            mask[*index] && (x == 0 || y == 0 || x + 1 == width || y + 1 == height)
        })
        .collect();
    for index in &stack {
        reached[*index] = true;
    }
    while let Some(index) = stack.pop() {
        let (x, y) = (index % width, index / width);
        let neighbours = [
            (x > 0).then(|| index - 1),
            (x + 1 < width).then_some(index + 1),
            (y > 0).then(|| index - width),
            (y + 1 < height).then_some(index + width),
        ];
        for next in neighbours.into_iter().flatten() {
            if mask[next] && !reached[next] {
                reached[next] = true;
                stack.push(next);
            }
        }
    }
    reached
}

/// Chebyshev distance of every pixel to the nearest pixel where `is_source` holds, by a
/// breadth-first search over 8-neighbours (each step is one unit of Chebyshev distance);
/// [`UNREACHED`] everywhere when no pixel is a source.
pub fn chebyshev_distance(
    (width, height): (usize, usize),
    is_source: impl Fn(usize) -> bool,
) -> Vec<u32> {
    let mut distance = vec![UNREACHED; width * height];
    let mut queue = VecDeque::new();
    for (index, slot) in distance.iter_mut().enumerate() {
        if is_source(index) {
            *slot = 0;
            queue.push_back(index);
        }
    }
    while let Some(index) = queue.pop_front() {
        let (x, y) = (index % width, index / width);
        let next_distance = distance[index] + 1;
        for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                let next = ny * width + nx;
                if distance[next] == UNREACHED {
                    distance[next] = next_distance;
                    queue.push_back(next);
                }
            }
        }
    }
    distance
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;
    use image::Rgba;

    const KEY: [u8; 3] = [255, 0, 170];

    fn canvas(width: u32, height: u32, colour: [u8; 3]) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba([colour[0], colour[1], colour[2], 255]))
    }

    fn fill(frame: &mut RgbaImage, (x0, y0): (u32, u32), (w, h): (u32, u32), colour: [u8; 3]) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                frame.put_pixel(x, y, Rgba([colour[0], colour[1], colour[2], 255]));
            }
        }
    }

    /// Linear light to the nearest sRGB byte, by the inverse IEC 61966-2-1 formula.
    fn srgb_encode(linear: f64) -> u8 {
        let encoded = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round().clamp(0.0, 255.0) as u8
    }

    #[test]
    fn the_dominant_channels_follow_the_key() {
        let frame = canvas(16, 16, KEY);
        let key = ReferenceKey::measure(&[frame], KEY).expect("measures");
        assert_eq!(key.dominant, [true, false, true]);
        let green = ReferenceKey::measure(&[canvas(16, 16, [0, 255, 0])], [0, 255, 0])
            .expect("a primary key measures");
        assert_eq!(green.dominant, [false, true, false]);
        assert!((green.score([0, 255, 0]) - 1.0).abs() < 1e-12);
        assert_eq!(
            ReferenceKey::measure(&[canvas(4, 4, [9, 9, 9])], [9, 9, 9]),
            Err(ReferenceError::GreyKey { key: [9, 9, 9] })
        );
    }

    #[test]
    fn a_border_of_another_kind_is_refused() {
        let error = ReferenceKey::measure(&[canvas(16, 16, [40, 40, 60])], KEY)
            .expect_err("a dark border scores nothing on a red-blue key");
        assert!(
            matches!(error, ReferenceError::BorderNotKeyed { .. }),
            "{error}"
        );
        assert_eq!(
            ReferenceKey::measure(&[], KEY),
            Err(ReferenceError::NoFrames)
        );
    }

    /// D-11's claim: for a neutral foreground the colour difference is linear in the mix.
    #[test]
    fn a_straight_mix_of_grey_over_the_key_gives_back_its_fraction() {
        let key = ReferenceKey::measure(&[canvas(16, 16, KEY)], KEY).expect("measures");
        let key_linear = KEY.map(srgb_decode);
        for grey in [0_u8, 32, 128, 220] {
            for step in 0..=10 {
                let fraction = f64::from(step) / 10.0;
                let mixed = [0, 1, 2].map(|c| {
                    srgb_encode(fraction * srgb_decode(grey) + (1.0 - fraction) * key_linear[c])
                });
                let alpha = f64::from(key.alpha(mixed));
                // One sRGB step near black moves linear light by about 1/3300.
                assert!(
                    (alpha - fraction).abs() < 0.01,
                    "grey {grey} at {fraction}: {alpha}"
                );
            }
        }
    }

    /// A3.6b: violet `(143, 0, 255)` on the rose-magenta key scores as a key mix by colour
    /// difference, but its blue above the key's cannot come from any mix below fraction 1, so
    /// the reference calls it unit; the key itself stays backdrop.
    #[test]
    fn violet_is_inside_by_the_gamut_term() {
        let violet = [143, 0, 255];
        let mut frame = canvas(64, 48, KEY);
        fill(&mut frame, (20, 14), (24, 20), violet);
        let key = ReferenceKey::measure(std::slice::from_ref(&frame), KEY).expect("measures");
        let colour_difference = 1.0 - key.score(violet) / key.backdrop_score;
        assert!(colour_difference < 0.5, "{colour_difference}");
        assert!(
            (key.alpha(violet) - 1.0).abs() < 1e-6,
            "{}",
            key.alpha(violet)
        );
        assert!(key.alpha(KEY) < 1e-6);
        let reference = ReferenceFrame::of(&frame, &key);
        assert_eq!(reference.region[24 * 64 + 30], ReferenceRegion::Inside);
    }

    #[test]
    fn outside_holes_inside_and_interior() {
        let mut frame = canvas(64, 48, KEY);
        fill(&mut frame, (10, 10), (40, 28), [128, 128, 128]);
        fill(&mut frame, (20, 18), (8, 8), KEY); // an enclosed key-coloured hole
        fill(&mut frame, (40, 20), (6, 6), [20, 20, 20]); // dark armour is inside
        let key = ReferenceKey::measure(std::slice::from_ref(&frame), KEY).expect("measures");
        let reference = ReferenceFrame::of(&frame, &key);
        let at = |x: usize, y: usize| y * 64 + x;
        assert_eq!(reference.region[at(2, 2)], ReferenceRegion::Outside);
        assert_eq!(reference.region[at(23, 21)], ReferenceRegion::Hole);
        assert_eq!(reference.region[at(42, 22)], ReferenceRegion::Inside);
        assert!(reference.interior[at(42, 22)]);
        assert!(
            reference.interior[at(12, 12)],
            "three pixels in from the edge"
        );
        assert!(
            !reference.interior[at(11, 12)],
            "two pixels in from the edge"
        );
        assert!(!reference.interior[at(18, 21)], "two pixels from the hole");
        assert_eq!(reference.to_outside[at(10, 20)], 1);
        assert_eq!(reference.to_inside[at(2, 2)], 8);
        assert!((reference.coverage() - (40.0 * 28.0 - 64.0) / (64.0 * 48.0)).abs() < 1e-12);
    }

    /// D-11 requires a witness independent of the production matte: this module must not use
    /// the matte or its colour conversion.
    #[test]
    fn the_reference_uses_nothing_of_the_production_matte() {
        let source = include_str!("matte_reference.rs");
        let code = source
            .split("#[cfg(test)]")
            .next()
            .expect("invariant: split yields at least one piece");
        for forbidden in [
            "crate::matte::",
            "crate::matte;",
            "canonical_decode",
            "oklab",
        ] {
            assert!(
                !code
                    .lines()
                    .any(|line| line.starts_with("use ") && line.contains(forbidden)),
                "the reference imports {forbidden}"
            );
            assert!(
                !code
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("//"))
                    .any(|line| line.contains(forbidden)),
                "the reference names {forbidden}"
            );
        }
    }
}
