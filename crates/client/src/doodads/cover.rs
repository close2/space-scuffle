//! The structure cover of a map's doodads (plan `docs/plans/2026-12-16-map-look.md` D-10): one
//! `R8Uint` texel per map cell, non-zero where a standing structure's footprint covers the cell,
//! read by `doodad.wgsl`'s vertex shader to collapse a sprite anchored there.
//!
//! # Responsibility
//! [`create_cover_image`] allocates the map-sized texture once, every cell clear. Like the fog
//! field it is a render-world asset: Bevy moves it out of the main world when it uploads it, and
//! its texels are written in place there, only for the cells of a footprint that appeared or
//! vanished.
//!
//! # How it fits
//! [`super::spawn_doodads`] creates it with the doodad field and keeps its handle in
//! [`DoodadCover`].
//!
//! # Invariants
//! - The image is allocated once per map and never resized.

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// The cover texture of a [`super::DoodadField`].
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct DoodadCover(pub Handle<Image>);

/// The `width × height` cover image: `R8Uint`, every cell 0 (nothing covered).
#[must_use]
pub fn create_cover_image(width: u32, height: u32) -> Image {
    let mut image = Image::new_fill(
        Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0],
        TextureFormat::R8Uint,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = bevy::image::ImageSampler::nearest();
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cover_starts_clear_and_map_sized() {
        let image = create_cover_image(5, 3);
        assert_eq!(image.texture_descriptor.format, TextureFormat::R8Uint);
        assert_eq!(image.texture_descriptor.size.width, 5);
        assert_eq!(image.texture_descriptor.size.height, 3);
        assert_eq!(image.data.len(), 15);
        assert!(image.data.iter().all(|&b| b == 0));
    }
}
