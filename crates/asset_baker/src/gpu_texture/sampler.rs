//! A CPU model of the GPU's trilinear sampling of an sRGB mip chain (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, Amendment 1 §A1.2, bar P3, and the
//! play-scale sheet of §A1.5).
//!
//! # Responsibility
//! - [`LinearChain::from_srgb`] decodes a chain of straight-alpha sRGB levels into linear light,
//!   as an sRGB texture fetch does (colour decoded, alpha linear).
//! - [`LinearChain::trilinear`] samples it at a level-0 texel position and a level of detail:
//!   bilinear in the two nearest levels (texel-centre convention, clamp to edge), blended by the
//!   fraction of the level of detail. This is what a `Texture2DArray` with a linear mip filter
//!   returns for one layer.
//! - [`over`] composites a sample over an opaque backdrop in linear light.
//!
//! # How it fits
//! `perceptual` measures sub-pixel shimmer (P3) with it; `encode-gpu --play-sheet` draws the
//! owner's play-scale sheet and animations with it.
//!
//! # Invariants
//! - Positions are in level-0 texels: `(0, 0)` is the top left corner of the image and texel
//!   `(i, j)` covers `[i, i + 1) × [j, j + 1)`; a level `l` position is the level-0 position
//!   divided by the level's scale.
//! - Filtering is on straight linear colour and alpha, as the hardware filters an sRGB texture
//!   of straight alpha.

use image::RgbaImage;

/// One level of a [`LinearChain`]: straight linear RGBA texels, row-major.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearLevel {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Straight linear-light colour and linear alpha, each in `[0, 1]`.
    pub texels: Vec<[f32; 4]>,
}

/// A mip chain in linear light, level 0 first.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearChain {
    /// The levels, each half the size of the previous.
    pub levels: Vec<LinearLevel>,
}

/// 8-bit sRGB to linear light, by the sRGB transfer function.
#[must_use]
pub fn srgb_to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light in `[0, 1]` to sRGB on a 0–255 scale, unrounded (out-of-range input clamps).
#[must_use]
pub fn linear_to_srgb_unit(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    let encoded = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    encoded * 255.0
}

/// `sample` (straight linear RGBA) over an opaque backdrop of linear grey `backdrop`, in linear
/// light: `C·α + (1 − α)·B`.
#[must_use]
pub fn over(sample: [f32; 4], backdrop: f32) -> [f32; 3] {
    let [r, g, b, a] = sample;
    [r, g, b].map(|c| c * a + (1.0 - a) * backdrop)
}

impl LinearChain {
    /// Decodes `levels` (straight-alpha sRGB, level 0 first) into linear light.
    #[must_use]
    pub fn from_srgb(levels: &[RgbaImage]) -> Self {
        let table: [f32; 256] =
            std::array::from_fn(|i| srgb_to_linear(u8::try_from(i).unwrap_or(u8::MAX)));
        let levels = levels
            .iter()
            .map(|level| LinearLevel {
                width: level.width(),
                height: level.height(),
                texels: level
                    .pixels()
                    .map(|p| {
                        [
                            table[usize::from(p[0])],
                            table[usize::from(p[1])],
                            table[usize::from(p[2])],
                            f32::from(p[3]) / 255.0,
                        ]
                    })
                    .collect(),
            })
            .collect();
        Self { levels }
    }

    /// The bilinear sample of `level` at the level-0 position `(u, v)` (clamp to edge).
    ///
    /// # Panics
    /// Never for a chain built by [`Self::from_srgb`] from non-empty levels; `level` is clamped
    /// to the chain.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "texel indices are floored and clamped to the level before the cast; level sides are far below 2^23"
    )]
    pub fn bilinear(&self, level: usize, u: f32, v: f32) -> [f32; 4] {
        let Some(base) = self.levels.first() else {
            return [0.0; 4];
        };
        let data = &self.levels[level.min(self.levels.len() - 1)];
        let scale_x = base.width as f32 / data.width as f32;
        let scale_y = base.height as f32 / data.height as f32;
        let (x, y) = (u / scale_x - 0.5, v / scale_y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let clamp_x = |i: f32| i.clamp(0.0, (data.width - 1) as f32) as usize;
        let clamp_y = |i: f32| i.clamp(0.0, (data.height - 1) as f32) as usize;
        let texel = |xi: f32, yi: f32| data.texels[clamp_y(yi) * data.width as usize + clamp_x(xi)];
        let corners = [
            (texel(x0, y0), (1.0 - fx) * (1.0 - fy)),
            (texel(x0 + 1.0, y0), fx * (1.0 - fy)),
            (texel(x0, y0 + 1.0), (1.0 - fx) * fy),
            (texel(x0 + 1.0, y0 + 1.0), fx * fy),
        ];
        let mut out = [0.0_f32; 4];
        for (value, weight) in corners {
            for (o, c) in out.iter_mut().zip(value) {
                *o += c * weight;
            }
        }
        out
    }

    /// The trilinear sample at the level-0 position `(u, v)` and level of detail `lod`
    /// (clamped to the chain): bilinear in levels `⌊lod⌋` and `⌊lod⌋ + 1`, blended by the
    /// fraction.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the level of detail is clamped to the chain (a few levels) before it is floored"
    )]
    pub fn trilinear(&self, u: f32, v: f32, lod: f32) -> [f32; 4] {
        let last = self.levels.len().saturating_sub(1);
        let lod = lod.clamp(0.0, last as f32);
        let lower = lod.floor() as usize;
        let fraction = lod - lower as f32;
        let finer = self.bilinear(lower, u, v);
        if fraction <= 0.0 || lower >= last {
            return finer;
        }
        let coarser = self.bilinear(lower + 1, u, v);
        std::array::from_fn(|i| finer[i] * (1.0 - fraction) + coarser[i] * fraction)
    }

    /// The level of detail at which a level-0 side of the chain is drawn `pixels` wide:
    /// `log2(side / pixels)`, at least 0.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "sides and pixel counts are far below 2^23"
    )]
    pub fn lod_for(&self, pixels: u32) -> f32 {
        let side = self.levels.first().map_or(1, |level| level.width);
        (side as f32 / pixels.max(1) as f32).log2().max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4×4 level 0 and a 2×2 level 1 with hand-chosen linear values (red channel only).
    fn hand_chain() -> LinearChain {
        let level = |width: u32, reds: &[f32]| LinearLevel {
            width,
            height: width,
            texels: reds.iter().map(|r| [*r, 0.0, 0.0, 1.0]).collect(),
        };
        LinearChain {
            levels: vec![
                level(
                    4,
                    &[
                        0.0, 0.1, 0.2, 0.3, //
                        0.4, 0.5, 0.6, 0.7, //
                        0.8, 0.9, 1.0, 0.0, //
                        0.2, 0.4, 0.6, 0.8,
                    ],
                ),
                level(2, &[0.25, 0.45, 0.55, 0.65]),
            ],
        }
    }

    #[test]
    fn trilinear_matches_a_hand_computed_four_by_four_case() {
        let chain = hand_chain();
        // A texel centre at level 0 returns the texel: (1.5, 0.5) is texel (1, 0).
        assert!((chain.trilinear(1.5, 0.5, 0.0)[0] - 0.1).abs() < 1e-6);
        // The corner (1, 1) between texels (0,0), (1,0), (0,1), (1,1): their mean.
        let corner = (0.0 + 0.1 + 0.4 + 0.5) / 4.0;
        assert!((chain.bilinear(0, 1.0, 1.0)[0] - corner).abs() < 1e-6);
        // Level 1 at (1, 1) is its texel (0, 0)'s centre: 0.25.
        assert!((chain.bilinear(1, 1.0, 1.0)[0] - 0.25).abs() < 1e-6);
        // LOD 0.25: 0.75 of level 0 and 0.25 of level 1.
        let blended = 0.75 * corner + 0.25 * 0.25;
        assert!((chain.trilinear(1.0, 1.0, 0.25)[0] - blended).abs() < 1e-6);
        // Level 1 at (2, 2), its centre between all four texels: their mean, 0.475.
        assert!((chain.trilinear(2.0, 2.0, 1.0)[0] - 0.475).abs() < 1e-6);
        // Clamp to edge: left of the image repeats column 0 (rows 0 and 1 at v = 1).
        assert!((chain.bilinear(0, -3.0, 1.0)[0] - 0.2).abs() < 1e-6);
        // A level of detail past the chain clamps to its last level.
        assert!((chain.trilinear(1.0, 1.0, 9.0)[0] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn decoding_and_compositing_follow_the_srgb_transfer() {
        assert!((srgb_to_linear(255) - 1.0).abs() < 1e-6);
        assert!((srgb_to_linear(128) - 0.215_861).abs() < 1e-5);
        assert!((linear_to_srgb_unit(srgb_to_linear(200)) - 200.0).abs() < 1e-3);
        let image = RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 51]));
        let chain = LinearChain::from_srgb(&[image]);
        let [r, g, _] = over(chain.trilinear(1.0, 1.0, 0.0), 0.5);
        assert!((r - (0.2 + 0.8 * 0.5)).abs() < 1e-6);
        assert!((g - 0.4).abs() < 1e-6);
        assert!((chain.lod_for(1) - 1.0).abs() < 1e-6);
        assert!(chain.lod_for(8).abs() < 1e-6);
    }
}
