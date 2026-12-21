//! Shipped atlases as the client admits them, for tests that compare what the client uploaded
//! with the files on disk (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, WP-M2).
//!
//! # Responsibility
//! An atlas that ships `<name>.ktx2` is admitted from that GPU file alone and its PNG master is
//! never read; an atlas without one is still decoded from its PNG master until the converted set
//! is committed (work package 1b), and after work package M3 the masters are not in this
//! repository at all. Tests therefore never open `<name>.png` directly. They read an atlas
//! through this module, which takes admission's path:
//! - [`origin`]: the [`client::AtlasOrigin`] the client must record, from the GPU file's header
//!   and provenance (`ss.source_png_sha256`) or the PNG's BLAKE3 digest, without decoding;
//! - [`ShippedAtlas::load`]: the atlas with its texels, the GPU file's levels or the decoded
//!   PNG strip; [`ShippedAtlas::frame`] is one frame at full size as straight sRGB RGBA8 (BC7
//!   decoded on the CPU by the baker's decoder, `bcdec_rs`), [`ShippedAtlas::image`] the texture
//!   array the production uploader makes from it;
//! - [`files`]: the file names admission reads, for tests that copy or link an atlas.
//!
//! # Invariants
//! - The production readers are used (`asset_baker::gpu_media`, `asset_baker::media`,
//!   `client::media`); nothing here re-implements a format.
//! - A GPU file present always wins, as at admission: its PNG master is never read.

use asset_baker::{
    gpu_media::{has_gpu_media, read_unit_gpu_media},
    gpu_texture::{decode_layer, ktx2_file::TextureArray, mips::ContentRect},
    media::{load_unit_media, read_unit_media, LoadedUnitMedia},
    FlipbookAtlasMeta,
};
use bevy::image::Image;
use image::RgbaImage;
use std::path::Path;

/// Result of the helpers.
pub type AtlasResult<T> = Result<T, Box<dyn std::error::Error>>;

/// The origin the client records for atlas `name` of `textures`: the master SHA-256 its GPU
/// file names when one ships, else its PNG's BLAKE3 digest.
///
/// # Errors
/// The production reader's refusal of the files.
pub fn origin(textures: &Path, name: &str) -> AtlasResult<client::AtlasOrigin> {
    Ok(if has_gpu_media(textures, name)? {
        client::AtlasOrigin::Ktx2 {
            master_sha256: read_unit_gpu_media(textures, name, None)?.master_sha256,
        }
    } else {
        client::AtlasOrigin::Png {
            blake3: read_unit_media(textures, name, None)?.png_digest,
        }
    })
}

/// The file names admission reads for atlas `name` of `textures`: its manifest and either its
/// GPU file with its provenance record (which names the master) or its PNG master.
///
/// # Errors
/// An atlas name that cannot name a portable file.
pub fn files(textures: &Path, name: &str) -> AtlasResult<Vec<String>> {
    Ok(if has_gpu_media(textures, name)? {
        vec![
            format!("{name}.flipbook.ron"),
            format!("{name}.ktx2"),
            format!("{name}.provenance.ron"),
        ]
    } else {
        vec![format!("{name}.flipbook.ron"), format!("{name}.png")]
    })
}

/// One shipped atlas read on admission's path, with its texels.
pub enum ShippedAtlas {
    /// From its GPU file: the checked manifest, the master it names and every level.
    Gpu {
        /// The checked manifest.
        metadata: FlipbookAtlasMeta,
        /// SHA-256 of the PNG master the file was encoded from.
        master_sha256: String,
        /// The part of each frame the file holds (`ss.content_rect`); level 0 is its size.
        content_rect: ContentRect,
        /// Every level of the file.
        texture: TextureArray,
    },
    /// From its PNG master, decoded (until work package 1b).
    Png(LoadedUnitMedia),
}

impl ShippedAtlas {
    /// Reads atlas `name` of `textures` as admission does.
    ///
    /// # Errors
    /// The production reader's refusal of the files.
    pub fn load(textures: &Path, name: &str) -> AtlasResult<Self> {
        Ok(if has_gpu_media(textures, name)? {
            let files = read_unit_gpu_media(textures, name, None)?;
            let (metadata, master_sha256) =
                (files.manifest.metadata.clone(), files.master_sha256.clone());
            Self::Gpu {
                metadata,
                master_sha256,
                content_rect: files.content_rect,
                texture: files.read_levels()?,
            }
        } else {
            Self::Png(load_unit_media(textures, name, None)?)
        })
    }

    /// The atlas's checked manifest.
    #[must_use]
    pub fn metadata(&self) -> &FlipbookAtlasMeta {
        match self {
            Self::Gpu { metadata, .. } => metadata,
            Self::Png(media) => &media.metadata,
        }
    }

    /// The origin the client records for the atlas.
    #[must_use]
    pub fn origin(&self) -> client::AtlasOrigin {
        match self {
            Self::Gpu { master_sha256, .. } => client::AtlasOrigin::Ktx2 {
                master_sha256: master_sha256.clone(),
            },
            Self::Png(media) => client::AtlasOrigin::Png {
                blake3: media.png_digest.clone(),
            },
        }
    }

    /// Frame `layer` at full size (mip 0) as straight sRGB RGBA8: the GPU file's level decoded
    /// on the CPU (BC7 by the baker's `bcdec_rs` decoder), or the PNG strip's rows.
    ///
    /// # Errors
    /// A layer beyond the atlas, or level data that does not fit its size.
    pub fn frame(&self, layer: u32) -> AtlasResult<RgbaImage> {
        let meta = self.metadata();
        if layer >= meta.total_frames {
            return Err(format!("{}: no frame {layer}", meta.name).into());
        }
        match self {
            Self::Gpu { texture, .. } => Ok(decode_layer(texture, 0, layer as usize)?),
            Self::Png(media) => {
                let bytes = (meta.frame_width * meta.frame_height * 4) as usize;
                RgbaImage::from_raw(
                    meta.frame_width,
                    meta.frame_height,
                    media.rgba[layer as usize * bytes..][..bytes].to_vec(),
                )
                .ok_or_else(|| format!("{}: frame {layer} outside the strip", meta.name).into())
            }
        }
    }

    /// Frame `layer` as [`Self::frame`], placed in the whole `frame_width` by `frame_height`
    /// frame the manifest names (transparent where a trimmed GPU file holds nothing), so frames
    /// of one atlas, and of two atlases of one frame size, line up pixel for pixel.
    ///
    /// # Errors
    /// As [`Self::frame`], or a content rectangle outside the frame.
    pub fn full_frame(&self, layer: u32) -> AtlasResult<RgbaImage> {
        let content = self.frame(layer)?;
        let meta = self.metadata();
        let (x, y) = match self {
            Self::Gpu { content_rect, .. } => (content_rect.x, content_rect.y),
            Self::Png(_) => (0, 0),
        };
        if x + content.width() > meta.frame_width || y + content.height() > meta.frame_height {
            return Err(format!("{}: frame {layer} does not fit its frame", meta.name).into());
        }
        let mut whole = RgbaImage::new(meta.frame_width, meta.frame_height);
        image::imageops::replace(&mut whole, &content, i64::from(x), i64::from(y));
        Ok(whole)
    }

    /// The texture array the production uploader makes from the atlas
    /// (`client::media::gpu_texture_array` or `client::media::texture_array`).
    #[must_use]
    pub fn image(&self) -> Image {
        match self {
            Self::Gpu { texture, .. } => client::media::gpu_texture_array(texture),
            Self::Png(media) => client::media::texture_array(&media.metadata, media.rgba.clone()),
        }
    }
}
