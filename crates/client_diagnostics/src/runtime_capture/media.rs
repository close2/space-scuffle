//! Exact on-disk unit media and material-binding evidence for fixed-bundle captures.
//!
//! Capture independently validates the selected slug's real media files against the registered
//! atlas texture, detecting post-admission registry/material mutation. Atlas textures live only
//! in the render world (B-388), so the texture's pixels are identified by their recorded origin
//! ([`client::AtlasSource`]), and the files are checked on the path admission took (plan
//! `2026-12-16-flipbook-media-memory.md`, WP2 and WP-M2):
//! - **from a GPU file** (`AtlasOrigin::Ktx2`): `<slug>.ktx2` with its manifest and provenance
//!   record must pass admission's header checks (`asset_baker::gpu_media::read_unit_gpu_media`),
//!   name the recorded master SHA-256, and match the texture's format, layer count and size,
//!   which is one level of the file's chain (a budget tier from mip 1 uploads the second level,
//!   WP3). The PNG master is never read: after work package M3 it is not in this repository;
//! - **from a PNG master** (`AtlasOrigin::Png`, the path work package 1b removes): no GPU file
//!   may ship (a GPU file always wins at admission), and the PNG's BLAKE3 digest, its decoded
//!   strip size and the texture's RGBA8 format and frame size must match.
//!
//! Successful immutable asset/metadata pairs are cached only for this capture run;
//! live content authoring during a run is outside the fixed-bundle contract.

use super::config::CaptureError;
use asset_baker::gpu_texture::ktx2_file::{level_size, TextureFormat as FileFormat};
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
        if binding.registered_texture != binding.material_texture {
            return Err(CaptureError::MediaMismatch {
                path: root
                    .join("textures")
                    .join(format!("{}.flipbook.ron", binding.slug)),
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
    if meta.name != slug || meta.layout != FlipbookLayout::VerticalStrip || &meta != registered_meta
    {
        return Err(CaptureError::MediaMismatch {
            path: meta_path,
            reason: "authored identity/layout/metadata differs from the registered archetype",
        });
    }
    let textures = root.join("textures");
    match &source.origin {
        client::AtlasOrigin::Png { blake3: digest } => {
            validate_png(&textures, &meta, source, digest, &image_path)
        }
        client::AtlasOrigin::Ktx2 { master_sha256 } => {
            validate_gpu_file(&textures, &meta, source, master_sha256)
        }
    }
}

/// The PNG-master path: no GPU file ships, the strip decodes to the manifest's size, and the
/// texture is the RGBA8 array of exactly these bytes.
fn validate_png(
    textures: &Path,
    meta: &FlipbookAtlasMeta,
    source: &client::AtlasSource,
    digest: &str,
    image_path: &Path,
) -> Result<(), CaptureError> {
    let mismatch = |reason| CaptureError::MediaMismatch {
        path: image_path.to_path_buf(),
        reason,
    };
    let gpu_file =
        asset_baker::gpu_media::has_gpu_media(textures, &meta.name).map_err(|source| {
            CaptureError::MediaGpuFile {
                slug: meta.name.clone(),
                source: Box::new(source),
            }
        })?;
    if gpu_file {
        return Err(mismatch(
            "the texture was decoded from the PNG master although a GPU file ships",
        ));
    }
    let height = meta
        .frame_height
        .checked_mul(meta.total_frames)
        .ok_or_else(|| mismatch("authored strip height overflows"))?;
    let image_error = |source| CaptureError::MediaImage {
        path: image_path.to_path_buf(),
        source,
    };
    let png = std::fs::read(image_path)
        .map_err(|error| image_error(image::ImageError::IoError(error)))?;
    let decoded = image::load_from_memory(&png).map_err(image_error)?;
    if (decoded.width(), decoded.height()) != (meta.frame_width, height) {
        return Err(mismatch(
            "PNG dimensions differ from the authored vertical strip",
        ));
    }
    if source.size.width != meta.frame_width
        || source.size.height != meta.frame_height
        || source.size.depth_or_array_layers != meta.total_frames
        || source.dimension != TextureDimension::D2
        || source.format != TextureFormat::Rgba8UnormSrgb
        || digest != blake3::hash(&png).to_hex().as_str()
    {
        return Err(mismatch(
            "registered GPU array dimensions/format/source PNG differ from the actual PNG",
        ));
    }
    Ok(())
}

/// The GPU-file path: the file passes admission's checks against its manifest and provenance,
/// names the recorded master, and the texture has its format, its layers and the size of one of
/// its levels. Nothing is decoded and the PNG master is not read.
fn validate_gpu_file(
    textures: &Path,
    meta: &FlipbookAtlasMeta,
    source: &client::AtlasSource,
    master_sha256: &str,
) -> Result<(), CaptureError> {
    let files = asset_baker::gpu_media::read_unit_gpu_media(textures, &meta.name, None).map_err(
        |source| CaptureError::MediaGpuFile {
            slug: meta.name.clone(),
            source: Box::new(source),
        },
    )?;
    let header = &files.header;
    let format = match header.format {
        FileFormat::Bc7Srgb => TextureFormat::Bc7RgbaUnormSrgb,
        FileFormat::Rgba8Srgb => TextureFormat::Rgba8UnormSrgb,
    };
    let uploaded_level = (0..header.level_count as usize).any(|level| {
        level_size(header.width, header.height, level) == (source.size.width, source.size.height)
    });
    if &files.manifest.metadata != meta
        || files.master_sha256 != master_sha256
        || source.format != format
        || source.dimension != TextureDimension::D2
        || source.size.depth_or_array_layers != header.layers
        || !uploaded_level
    {
        return Err(CaptureError::MediaMismatch {
            path: files.path,
            reason: "registered GPU array master/format/layers/size differ from the GPU file",
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_baker::gpu_texture::{
        ktx2_file::{self, Supercompression, TextureArray},
        mips, GPU_FORMAT_VERSION, KEY_CONTENT_RECT, KEY_FALLBACK, KEY_FORMAT, KEY_SOURCE_PNG,
    };
    use bevy::render::render_resource::Extent3d;
    use std::collections::BTreeMap;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped showcase hero's root, metadata, and the atlas source the client records for
    /// it on the path admission takes: its GPU file when one ships, else its PNG master.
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
        let textures = root.join("textures");
        let meta = FlipbookAtlasMeta::load_from_ron(
            &textures.join(format!("{}.flipbook.ron", archetype.slug)),
        )?;
        let size = Extent3d {
            width: meta.frame_width,
            height: meta.frame_height,
            depth_or_array_layers: meta.total_frames,
        };
        let source = if asset_baker::gpu_media::has_gpu_media(&textures, &archetype.slug)? {
            let files =
                asset_baker::gpu_media::read_unit_gpu_media(&textures, &archetype.slug, None)?;
            client::AtlasSource {
                format: match files.header.format {
                    FileFormat::Bc7Srgb => TextureFormat::Bc7RgbaUnormSrgb,
                    FileFormat::Rgba8Srgb => TextureFormat::Rgba8UnormSrgb,
                },
                origin: client::AtlasOrigin::Ktx2 {
                    master_sha256: files.master_sha256,
                },
                size,
                dimension: TextureDimension::D2,
            }
        } else {
            let png = std::fs::read(textures.join(format!("{}.png", archetype.slug)))?;
            client::AtlasSource {
                origin: client::AtlasOrigin::Png {
                    blake3: blake3::hash(&png).to_hex().to_string(),
                },
                size,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
            }
        };
        Ok((root, meta, source))
    }

    /// A temporary root in which the shipped hero ships only a GPU file: its manifest shrunk to
    /// 16-texel frames, its shipped provenance record, and an RGBA8 owner-fallback KTX2 (no BC7
    /// encode needed) of uniform frames naming that record's master. No PNG exists. Returns the
    /// root, the manifest and the texture the client would record at mip 0.
    fn gpu_file_root() -> Result<
        (tempfile::TempDir, FlipbookAtlasMeta, client::AtlasSource),
        Box<dyn std::error::Error>,
    > {
        let (shipped, mut meta, _) = real_asset()?;
        let temp = tempfile::tempdir()?;
        let textures = temp.path().join("textures");
        std::fs::create_dir(&textures)?;
        meta.frame_width = 16;
        meta.frame_height = 16;
        meta.save_to_ron(&textures.join(format!("{}.flipbook.ron", meta.name)))?;
        let record = format!("{}.provenance.ron", meta.name);
        std::fs::copy(
            shipped.join("textures").join(&record),
            textures.join(&record),
        )?;
        let master =
            asset_baker::provenance::MediaProvenance::load(&textures.join(&record))?.atlas_sha256;
        let frame = image::RgbaImage::from_pixel(16, 16, image::Rgba([90, 120, 150, 200]));
        let chain = mips::mip_chain(&frame);
        let texture = TextureArray {
            format: FileFormat::Rgba8Srgb,
            width: 16,
            height: 16,
            layers: meta.total_frames,
            levels: chain
                .iter()
                .map(|level| level.as_raw().repeat(meta.total_frames as usize))
                .collect(),
            key_values: BTreeMap::from([
                (KEY_FORMAT.to_string(), GPU_FORMAT_VERSION.to_string()),
                (KEY_SOURCE_PNG.to_string(), master.clone()),
                (KEY_CONTENT_RECT.to_string(), "0 0 16 16".to_string()),
                (KEY_FALLBACK.to_string(), "owner".to_string()),
            ]),
        };
        std::fs::write(
            textures.join(format!("{}.ktx2", meta.name)),
            ktx2_file::write(&texture, Supercompression::Zstandard)?,
        )?;
        let source = client::AtlasSource {
            origin: client::AtlasOrigin::Ktx2 {
                master_sha256: master,
            },
            size: Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: meta.total_frames,
            },
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
        };
        Ok((temp, meta, source))
    }

    #[test]
    fn real_pair_matches_actual_array_and_changed_bytes_or_dimensions_fail() -> TestResult {
        let (root, meta, mut image) = real_asset()?;
        validate_source(&root, &meta.name, &meta, &image)?;
        let origin = image.origin.clone();
        // A texture made from other bytes, or from another master, has another digest.
        image.origin = match &origin {
            client::AtlasOrigin::Png { .. } => client::AtlasOrigin::Png {
                blake3: blake3::hash(b"other bytes").to_hex().to_string(),
            },
            client::AtlasOrigin::Ktx2 { .. } => client::AtlasOrigin::Ktx2 {
                master_sha256: "0".repeat(64),
            },
        };
        assert!(matches!(
            validate_source(&root, &meta.name, &meta, &image),
            Err(CaptureError::MediaMismatch { .. })
        ));
        image.origin = origin;
        image.size.height += 1;
        assert!(matches!(
            validate_source(&root, &meta.name, &meta, &image),
            Err(CaptureError::MediaMismatch { .. })
        ));
        Ok(())
    }

    /// WP-M2: a texture uploaded from a GPU file is checked against the file alone (no PNG
    /// exists): its master, format, layers and a level's size; a PNG origin is refused while a
    /// GPU file ships, and a GPU origin without the file is the file's typed failure.
    #[test]
    fn a_gpu_file_texture_is_checked_against_the_file_without_a_png() -> TestResult {
        let (root, meta, mut image) = gpu_file_root()?;
        validate_source(root.path(), &meta.name, &meta, &image)?;
        // A budget tier from mip 1 uploads the 8-texel level.
        image.size.width = 8;
        image.size.height = 8;
        validate_source(root.path(), &meta.name, &meta, &image)?;
        let mismatch = |image: &client::AtlasSource| {
            matches!(
                validate_source(root.path(), &meta.name, &meta, image),
                Err(CaptureError::MediaMismatch { .. })
            )
        };
        let mut wrong = image.clone();
        wrong.size.width = 6;
        wrong.size.height = 6;
        assert!(mismatch(&wrong), "no level is 6 texels wide");
        let mut wrong = image.clone();
        wrong.format = TextureFormat::Bc7RgbaUnormSrgb;
        assert!(mismatch(&wrong), "the file is RGBA8");
        let mut wrong = image.clone();
        wrong.size.depth_or_array_layers += 1;
        assert!(mismatch(&wrong), "one layer per frame");
        let mut wrong = image.clone();
        wrong.origin = client::AtlasOrigin::Ktx2 {
            master_sha256: "0".repeat(64),
        };
        assert!(mismatch(&wrong), "another master");
        let mut wrong = image.clone();
        wrong.origin = client::AtlasOrigin::Png {
            blake3: "0".repeat(64),
        };
        assert!(mismatch(&wrong), "a GPU file always wins at admission");
        std::fs::remove_file(
            root.path()
                .join("textures")
                .join(format!("{}.ktx2", meta.name)),
        )?;
        assert!(matches!(
            validate_source(root.path(), &meta.name, &meta, &image),
            Err(CaptureError::MediaGpuFile { .. })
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
            Err(CaptureError::MediaImage { .. } | CaptureError::MediaGpuFile { .. })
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
