//! How much more memory than its texels a texture array takes on this graphics card.
//!
//! # Responsibility
//! Some cards (AMD's before Vega, such as the RX 580) store a texture that has mip levels with its
//! width, its height and its layer count each rounded up to a power of two: an array of 144 frames
//! of 480 × 320 texels takes what 256 frames of 512 × 512 take, more than three times its texels.
//! The media budget ([`crate::media_budget`]) counts with that, or it would call a match small that
//! does not fit the card. [`TextureLayout::of`] finds out once, when the media is admitted.
//!
//! # How it works
//! No list of cards: it creates one small texture whose size shows the rounding, reads from the
//! renderer's own memory counter what the driver asked for it, and drops it. A backend that does not
//! count (Metal, a browser) reports nothing and is taken to store texels as they are.

use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
};
use bevy::render::renderer::RenderDevice;

/// How a card stores a texture array with mip levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureLayout {
    /// As its texels, but for small alignments.
    #[default]
    Exact,
    /// Width, height and layer count of the finest level rounded up to powers of two.
    PowersOfTwo,
}

/// The probe's side in texels and its layer count: rounding them up makes it 3.2 times as large,
/// while the 64 KiB blocks of other cards' layouts fit it well.
const PROBE_SIZE: Extent3d = Extent3d {
    width: 384,
    height: 384,
    depth_or_array_layers: 9,
};

/// The probe's mip levels: its whole chain.
const PROBE_LEVELS: u32 = 9;

impl TextureLayout {
    /// The layout `device` uses.
    ///
    /// Call it while nothing else creates or drops textures (at startup): it reads a count that all
    /// textures share.
    #[must_use]
    pub fn of(device: &RenderDevice) -> Self {
        let counted = || {
            let counters = device.wgpu_device().get_internal_counters();
            counters.hal.texture_memory.read()
        };
        let before = counted();
        let probe = device.create_texture(&TextureDescriptor {
            label: Some("texture_layout_probe"),
            size: PROBE_SIZE,
            mip_level_count: PROBE_LEVELS,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let taken = counted().saturating_sub(before);
        drop(probe);
        Self::from_probe(u64::try_from(taken).unwrap_or(0))
    }

    /// The layout of a card on which the probe takes `taken` bytes (0: not counted).
    fn from_probe(taken: u64) -> Self {
        let texels: u64 = (0..PROBE_LEVELS)
            .map(|level| {
                u64::from(PROBE_SIZE.width >> level) * u64::from(PROBE_SIZE.height >> level)
            })
            .sum();
        let exact = texels * u64::from(PROBE_SIZE.depth_or_array_layers) * 4;
        if taken > 2 * exact {
            Self::PowersOfTwo
        } else {
            Self::Exact
        }
    }

    /// The width, height (texels) and layer count this layout stores for a texture of `size` whose
    /// chain has `levels` levels.
    #[must_use]
    pub const fn stored(self, size: [u32; 3], levels: u32) -> [u32; 3] {
        match self {
            Self::PowersOfTwo if levels > 1 => [
                size[0].next_power_of_two(),
                size[1].next_power_of_two(),
                size[2].next_power_of_two(),
            ],
            _ => size,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TextureLayout::{self, Exact, PowersOfTwo};

    #[test]
    fn the_probe_tells_the_rounding_from_alignment_and_from_no_count() {
        // Exact texels, a card with 64 KiB blocks, and a backend that does not count.
        for taken in [7_077_852, 8_912_896, 0] {
            assert_eq!(TextureLayout::from_probe(taken), Exact, "{taken}");
        }
        // 512 x 512 x 16 with its chain.
        assert_eq!(TextureLayout::from_probe(22_369_536), PowersOfTwo);
    }

    #[test]
    fn only_a_chain_is_rounded() {
        assert_eq!(PowersOfTwo.stored([480, 320, 144], 8), [512, 512, 256]);
        assert_eq!(PowersOfTwo.stored([256, 512, 64], 8), [256, 512, 64]);
        assert_eq!(PowersOfTwo.stored([480, 320, 144], 1), [480, 320, 144]);
        assert_eq!(Exact.stored([480, 320, 144], 8), [480, 320, 144]);
    }
}
