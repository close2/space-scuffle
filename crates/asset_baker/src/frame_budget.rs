//! The frame budget of a flipbook atlas: how many frames a bake keeps per slice (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-1 and D-6, as amended by Amendment 2
//! §A2.1: 48 frames per slice, and a layer cap that counts the damaged companion).
//!
//! # Responsibility
//! Owns [`AtlasFrameBudget`], the `frame_budget` section of `assets/catalog/media_style.ron`,
//! and [`MAX_ATLAS_FRAMES`], the most frames (texture-array layers) one atlas may hold. The
//! per-slice frame count of a bake is `min(per_slice, max_per_atlas / (slices + companion
//! slices))`, at least 1; a clip with fewer source frames keeps all of them (the bake samples at
//! most the budget). The client composes an identity's atlas and its companions into one array
//! (D-4), so [`AtlasFrameBudget::composed_layers`] refuses an identity whose files together hold
//! more than `max_per_atlas` layers.
//!
//! # How it fits
//! `ffmpeg_importer` bakes with the budget of its [`crate::ffmpeg_importer::FrameSpec`],
//! `bake-unit-videos` and the mode bakes take it from `media_style.ron`, and `rebake` takes the
//! budget its provenance record names (or the `--frames` override), so an approved atlas is
//! reproduced with its own frame count. `gpu_texture` reads `trim_margin_mip` for the content
//! rectangle (D-3).
//!
//! # Invariants
//! - An identity the GPU encode accepts holds at most `max_per_atlas` layers over all of its
//!   atlases (`gpu_texture::encode_identity`).
//! - A valid budget has `per_slice >= 1`, `1 <= max_per_atlas <= MAX_ATLAS_FRAMES` and
//!   `trim_margin_mip <= MAX_TRIM_MARGIN_MIP`.
//! - The budget never depends on the frame size: since B-388 no strip is uploaded as one 2D
//!   texture, so the array-layer limit, not the strip height, bounds an atlas (D-1).

use serde::Deserialize;

/// Most frames one flipbook atlas may hold: wgpu's default `max_texture_array_layers`, which
/// WebGPU also guarantees (plan D-1). The client still checks the device's own limit.
pub const MAX_ATLAS_FRAMES: u32 = 256;

/// Largest accepted trim margin exponent: a margin of `2^9 = 512` texels already covers a whole
/// 512-px frame, so a larger exponent can only be a mistake.
pub const MAX_TRIM_MARGIN_MIP: u32 = 9;

/// A `frame_budget` section out of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameBudgetError {
    /// `per_slice` is 0.
    #[error("frame_budget.per_slice must be at least 1")]
    NoFramesPerSlice,
    /// `max_per_atlas` is 0 or above [`MAX_ATLAS_FRAMES`].
    #[error("frame_budget.max_per_atlas {0} is outside 1..={MAX_ATLAS_FRAMES}")]
    AtlasFrames(u32),
    /// `trim_margin_mip` is above [`MAX_TRIM_MARGIN_MIP`].
    #[error("frame_budget.trim_margin_mip {0} is above {MAX_TRIM_MARGIN_MIP}")]
    TrimMargin(u32),
    /// An identity's atlas and its companions together hold more layers than one composed
    /// texture array may (Amendment 2 §A2.1).
    #[error("the identity's atlases hold {layers} layers together, more than max_per_atlas {max}")]
    ComposedLayers {
        /// Layers of every atlas of the identity together.
        layers: u32,
        /// The budget's `max_per_atlas`.
        max: u32,
    },
}

/// The `frame_budget` section of `media_style.ron`: frames per slice, frames per atlas and the
/// trim margin's mip level (D-3, D-6). Read only by `asset_baker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtlasFrameBudget {
    /// Most frames a slice (a state, morph or damaged clip) keeps, sampled evenly from its clip.
    pub per_slice: u32,
    /// Most frames (array layers) one atlas holds; at most [`MAX_ATLAS_FRAMES`].
    pub max_per_atlas: u32,
    /// The trim rectangle's margin is `2^trim_margin_mip` texels on each side: the coarsest mip
    /// level a bubble is expected to sample at, so filtered levels see transparent edges (D-3).
    pub trim_margin_mip: u32,
}

impl AtlasFrameBudget {
    /// A budget bounded only by the layer limit: every slice may keep up to
    /// [`MAX_ATLAS_FRAMES`] frames, shared by the atlas's slices; no trim margin. For decodes
    /// that choose their own frame count (effect elements, the framed review sheet) and for
    /// bakes outside the identity pipeline, which have no `media_style.ron`.
    pub const LAYER_LIMIT_ONLY: Self = Self {
        per_slice: MAX_ATLAS_FRAMES,
        max_per_atlas: MAX_ATLAS_FRAMES,
        trim_margin_mip: 0,
    };

    /// Checks the budget's ranges (see the module invariants).
    ///
    /// # Errors
    /// The first [`FrameBudgetError`] the budget breaks.
    pub fn validate(&self) -> Result<(), FrameBudgetError> {
        if self.per_slice == 0 {
            return Err(FrameBudgetError::NoFramesPerSlice);
        }
        if self.max_per_atlas == 0 || self.max_per_atlas > MAX_ATLAS_FRAMES {
            return Err(FrameBudgetError::AtlasFrames(self.max_per_atlas));
        }
        if self.trim_margin_mip > MAX_TRIM_MARGIN_MIP {
            return Err(FrameBudgetError::TrimMargin(self.trim_margin_mip));
        }
        Ok(())
    }

    /// Frames each of `slices` slices keeps in an atlas without companions: `min(per_slice,
    /// max_per_atlas / slices)`, at least 1. A clip with fewer frames keeps all of its own.
    #[must_use]
    pub fn frames_per_state(&self, slices: usize) -> usize {
        self.composed_frames_per_state(slices, 0)
    }

    /// Frames each slice keeps when the atlas's `slices` are composed with `companion_slices`
    /// slices of its companions into one array (§A2.1): `min(per_slice, max_per_atlas /
    /// (slices + companion_slices))`, at least 1.
    #[must_use]
    pub fn composed_frames_per_state(&self, slices: usize, companion_slices: usize) -> usize {
        let per_atlas = self.max_per_atlas as usize / (slices + companion_slices).max(1);
        (self.per_slice as usize).min(per_atlas).max(1)
    }

    /// The layers of an identity's composed array: the sum of `member_layers` (the identity's
    /// own atlas and each companion).
    ///
    /// # Errors
    /// [`FrameBudgetError::ComposedLayers`] when the sum is above `max_per_atlas`.
    pub fn composed_layers(&self, member_layers: &[u32]) -> Result<u32, FrameBudgetError> {
        let layers = member_layers
            .iter()
            .fold(0_u32, |sum, layers| sum.saturating_add(*layers));
        if layers > self.max_per_atlas {
            return Err(FrameBudgetError::ComposedLayers {
                layers,
                max: self.max_per_atlas,
            });
        }
        Ok(layers)
    }

    /// This budget with `per_slice` frames per slice: what `rebake` uses to reproduce an
    /// atlas's recorded frame count, or to raise it (`rebake --frames`, plan §10).
    #[must_use]
    pub fn with_per_slice(self, per_slice: u32) -> Self {
        Self { per_slice, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn budget(per_slice: u32, max_per_atlas: u32) -> AtlasFrameBudget {
        AtlasFrameBudget {
            per_slice,
            max_per_atlas,
            trim_margin_mip: 3,
        }
    }

    #[test]
    fn frames_per_state_is_the_smaller_of_the_slice_and_atlas_shares() {
        let default = budget(24, MAX_ATLAS_FRAMES);
        assert_eq!(default.frames_per_state(1), 24);
        assert_eq!(default.frames_per_state(4), 24);
        // 256 / 12 = 21 < 24: the atlas share binds.
        assert_eq!(default.frames_per_state(12), 21);
        // More slices than layers still keeps one frame each.
        assert_eq!(budget(24, 4).frames_per_state(8), 1);
        // Zero slices is treated as one.
        assert_eq!(default.frames_per_state(0), 24);
    }

    #[test]
    fn a_96_frame_slice_fits_the_layer_limit() {
        assert_eq!(budget(96, MAX_ATLAS_FRAMES).frames_per_state(2), 96);
        assert_eq!(budget(96, MAX_ATLAS_FRAMES).frames_per_state(3), 85);
    }

    #[test]
    fn the_layer_cap_counts_the_companion() {
        let budget = budget(48, MAX_ATLAS_FRAMES);
        // 4 slices and a one-slice damaged companion: 5 × 48 = 240 layers, within 256.
        assert_eq!(budget.composed_frames_per_state(4, 1), 48);
        assert_eq!(budget.composed_layers(&[4 * 48, 48]), Ok(240));
        // `concept_video`: 6 slices, no companion, floor(256 / 6) = 42.
        assert_eq!(budget.frames_per_state(6), 42);
        // 6 slices and a 6-slice companion share the cap: floor(256 / 12) = 21.
        assert_eq!(budget.composed_frames_per_state(6, 6), 21);
        // A companion baked separately at 48 frames beside a full 6-slice atlas is refused.
        assert_eq!(
            budget.composed_layers(&[6 * 42, 48]),
            Err(FrameBudgetError::ComposedLayers {
                layers: 300,
                max: MAX_ATLAS_FRAMES
            })
        );
        assert_eq!(budget.composed_layers(&[256]), Ok(256));
        assert_eq!(budget.composed_layers(&[]), Ok(0));
    }

    #[test]
    fn with_per_slice_changes_only_the_slice_budget() {
        let raised = budget(10, 200).with_per_slice(24);
        assert_eq!(raised, budget(24, 200));
    }

    #[test]
    fn out_of_range_budgets_are_refused() {
        assert!(budget(24, MAX_ATLAS_FRAMES).validate().is_ok());
        assert_eq!(
            budget(0, MAX_ATLAS_FRAMES).validate(),
            Err(FrameBudgetError::NoFramesPerSlice)
        );
        assert_eq!(
            budget(24, 0).validate(),
            Err(FrameBudgetError::AtlasFrames(0))
        );
        assert_eq!(
            budget(24, MAX_ATLAS_FRAMES + 1).validate(),
            Err(FrameBudgetError::AtlasFrames(MAX_ATLAS_FRAMES + 1))
        );
        let wide = AtlasFrameBudget {
            trim_margin_mip: MAX_TRIM_MARGIN_MIP + 1,
            ..budget(24, 8)
        };
        assert_eq!(
            wide.validate(),
            Err(FrameBudgetError::TrimMargin(MAX_TRIM_MARGIN_MIP + 1))
        );
    }
}
