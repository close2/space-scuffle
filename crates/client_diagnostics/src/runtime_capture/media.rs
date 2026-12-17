//! Exact on-disk unit media and material-binding evidence for fixed-bundle captures.
//!
//! Capture independently validates the selected slug's real PNG/metadata against the
//! registered atlas texture, detecting post-admission registry/material mutation. Atlas
//! textures live only in the render world (B-388), so the texture's pixels are identified by
//! their recorded origin ([`client::AtlasSource`]): the BLAKE3 digest of the PNG they were
//! decoded from, or, for a texture uploaded from a KTX2 GPU file (plan
//! `2026-12-16-flipbook-media-memory.md` WP2), the SHA-256 of the PNG master the file was encoded
//! from. Either must equal the digest of the PNG on disk, and the shape the recorded size and
//! format (RGBA8 for a decoded PNG; BC7, or RGBA8 for an owner fallback, for a GPU file).
//! Successful immutable asset/metadata pairs are cached only for this capture run;
//! live content authoring during a run is outside the fixed-bundle contract.

use super::config::CaptureError;
use asset_baker::{FlipbookAtlasMeta, FlipbookLayout};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureDimension, TextureFormat};
use sim_types::UnitTypeId;
use std::{collections::BTreeMap, path::Path};

pub(super) struct MediaBinding<'a> {
    pub unit_type: UnitTypeId,
    pub slug: &'a str,
    pub registered_texture: &'a Handle<Image>,
    pub material_texture: &'a Handle<Image>,
    pub metadata: &'a FlipbookAtlasMeta,
    pub source: &'a client::AtlasSource,
}

#[derive(Default)]
pub(super) struct ValidatedMedia {
    verified: BTreeMap<UnitTypeId, (AssetId<Image>, FlipbookAtlasMeta)>,
}

impl ValidatedMedia {
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Bevy passes system parameters by value"
    )]
    pub(super) fn validate(
        &mut self,
        root: &Path,
        binding: MediaBinding<'_>,
    ) -> Result<(), CaptureError> {
        let image_path = root.join("textures").join(format!("{}.png", binding.slug));
        if binding.registered_texture != binding.material_texture {
            return Err(CaptureError::MediaMismatch {
                path: image_path,
                reason: "visible material does not bind the validated archetype image",
            });
        }
        if self
            .verified
            .get(&binding.unit_type)
            .is_some_and(|(id, metadata)| {
                *id == binding.registered_texture.id() && metadata == binding.metadata
            })
        {
            return Ok(());
        }
        validate_source(root, binding.slug, binding.metadata, binding.source)?;
        self.verified.insert(
            binding.unit_type,
            (binding.registered_texture.id(), binding.metadata.clone()),
        );
        Ok(())
    }
}

fn validate_source(
    root: &Path,
    slug: &str,
    registered_meta: &FlipbookAtlasMeta,
    source: &client::AtlasSource,
) -> Result<(), CaptureError> {
    let meta_path = root.join("textures").join(format!("{slug}.flipbook.ron"));
    let image_path = root.join("textures").join(format!("{slug}.png"));
    let meta = FlipbookAtlasMeta::load_from_ron(&meta_path).map_err(|source| {
        CaptureError::MediaMetadata {
            path: meta_path.clone(),
            source,
        }
    })?;
    let mismatch = |reason| CaptureError::MediaMismatch {
        path: image_path.clone(),
        reason,
    };
    if meta.name != slug || meta.layout != FlipbookLayout::VerticalStrip || &meta != registered_meta
    {
        return Err(CaptureError::MediaMismatch {
            path: meta_path,
            reason: "authored identity/layout/metadata differs from the registered archetype",
        });
    }
    let height = meta
        .frame_height
        .checked_mul(meta.total_frames)
        .ok_or_else(|| mismatch("authored strip height overflows"))?;
    let image_error = |source| CaptureError::MediaImage {
        path: image_path.clone(),
        source,
    };
    let png = std::fs::read(&image_path)
        .map_err(|error| image_error(image::ImageError::IoError(error)))?;
    let decoded = image::load_from_memory(&png).map_err(image_error)?;
    if (decoded.width(), decoded.height()) != (meta.frame_width, height) {
        return Err(mismatch(
            "PNG dimensions differ from the authored vertical strip",
        ));
    }
    let origin_matches = match &source.origin {
        client::AtlasOrigin::Png { blake3: digest } => {
            source.format == TextureFormat::Rgba8UnormSrgb
                && *digest == blake3::hash(&png).to_hex().as_str()
        }
        client::AtlasOrigin::Ktx2 { master_sha256 } => {
            use sha2::Digest as _;
            matches!(
                source.format,
                TextureFormat::Bc7RgbaUnormSrgb | TextureFormat::Rgba8UnormSrgb
            ) && *master_sha256 == format!("{:x}", sha2::Sha256::digest(&png))
        }
    };
    if source.size.width != meta.frame_width
        || source.size.height != meta.frame_height
        || source.size.depth_or_array_layers != meta.total_frames
        || source.dimension != TextureDimension::D2
        || !origin_matches
    {
        return Err(mismatch(
            "registered GPU array dimensions/format/source PNG differ from the actual PNG",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::render_resource::Extent3d;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped showcase hero's root, metadata, and the atlas source the client records for
    /// it.
    fn real_asset() -> Result<
        (std::path::PathBuf, FlipbookAtlasMeta, client::AtlasSource),
        Box<dyn std::error::Error>,
    > {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let catalog =
            sim_core::catalog::RuntimeCatalogs::load_from_directory(root.join("catalog"))?;
        let archetype = catalog
            .units
            .archetypes()
            .find(|a| a.showcase_hero)
            .ok_or("real showcase media required")?;
        let meta = FlipbookAtlasMeta::load_from_ron(
            &root
                .join("textures")
                .join(format!("{}.flipbook.ron", archetype.slug)),
        )?;
        let png = std::fs::read(
            root.join("textures")
                .join(format!("{}.png", archetype.slug)),
        )?;
        let source = client::AtlasSource {
            origin: client::AtlasOrigin::Png {
                blake3: blake3::hash(&png).to_hex().to_string(),
            },
            size: Extent3d {
                width: meta.frame_width,
                height: meta.frame_height,
                depth_or_array_layers: meta.total_frames,
            },
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
        };
        Ok((root, meta, source))
    }

    #[test]
    fn real_pair_matches_actual_array_and_changed_bytes_or_dimensions_fail() -> TestResult {
        let (root, meta, mut image) = real_asset()?;
        validate_source(&root, &meta.name, &meta, &image)?;
        let origin = image.origin.clone();
        // A texture decoded from other bytes has another digest.
        image.origin = client::AtlasOrigin::Png {
            blake3: blake3::hash(b"other bytes").to_hex().to_string(),
        };
        assert!(matches!(
            validate_source(&root, &meta.name, &meta, &image),
            Err(CaptureError::MediaMismatch { .. })
        ));
        // A texture uploaded from a GPU file names the master's SHA-256, in BC7.
        let png = std::fs::read(root.join("textures").join(format!("{}.png", meta.name)))?;
        image.origin = client::AtlasOrigin::Ktx2 {
            master_sha256: {
                use sha2::Digest as _;
                format!("{:x}", sha2::Sha256::digest(&png))
            },
        };
        image.format = TextureFormat::Bc7RgbaUnormSrgb;
        validate_source(&root, &meta.name, &meta, &image)?;
        image.origin = client::AtlasOrigin::Ktx2 {
            master_sha256: "0".repeat(64),
        };
        assert!(matches!(
            validate_source(&root, &meta.name, &meta, &image),
            Err(CaptureError::MediaMismatch { .. })
        ));
        image.format = TextureFormat::Rgba8UnormSrgb;
        image.origin = origin;
        image.size.height += 1;
        assert!(matches!(
            validate_source(&root, &meta.name, &meta, &image),
            Err(CaptureError::MediaMismatch { .. })
        ));
        Ok(())
    }

    #[test]
    fn exact_paths_reject_missing_image_malformed_metadata_and_false_identity() -> TestResult {
        let (_, meta, image) = real_asset()?;
        let temp = tempfile::tempdir()?;
        std::fs::create_dir(temp.path().join("textures"))?;
        let path = temp
            .path()
            .join("textures")
            .join(format!("{}.flipbook.ron", meta.name));
        meta.save_to_ron(&path)?;
        assert!(matches!(
            validate_source(temp.path(), &meta.name, &meta, &image),
            Err(CaptureError::MediaImage { .. })
        ));
        std::fs::write(&path, "malformed metadata")?;
        assert!(matches!(
            validate_source(temp.path(), &meta.name, &meta, &image),
            Err(CaptureError::MediaMetadata { .. })
        ));
        let mut wrong = meta.clone();
        wrong.name.push_str("-wrong");
        wrong.save_to_ron(&path)?;
        assert!(matches!(
            validate_source(temp.path(), &meta.name, &meta, &image),
            Err(CaptureError::MediaMismatch { .. })
        ));
        Ok(())
    }

    #[test]
    fn actual_material_handle_is_checked_even_after_successful_cache_entry() -> TestResult {
        let (root, meta, image) = real_asset()?;
        let mut images = Assets::<Image>::default();
        let expected = images.add(Image::default());
        let wrong = images.add(Image::default());
        let mut cache = ValidatedMedia::default();
        for material in [&expected, &wrong] {
            let result = cache.validate(
                &root,
                MediaBinding {
                    unit_type: UnitTypeId(7),
                    slug: &meta.name,
                    registered_texture: &expected,
                    material_texture: material,
                    metadata: &meta,
                    source: &image,
                },
            );
            if material == &expected {
                result?;
            } else {
                assert!(matches!(result, Err(CaptureError::MediaMismatch { .. })));
            }
        }
        Ok(())
    }
}
