//! Exact CPU-side admission of one identity's GPU file: the KTX2 texture array the client
//! uploads instead of decoding the PNG master (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2, WP2 and Amendment 2 §A2.4).
//!
//! # Responsibility
//! [`read_unit_gpu_media`] reads an identity's manifest (the checks of
//! [`crate::media::read_unit_manifest`]), its provenance record and its `<slug>.ktx2` header and
//! key/value data, and admits the file only if it is exactly what the manifest and the record
//! describe ([`check_header`]):
//! - `ss.format` is [`GPU_FORMAT_VERSION`];
//! - `ss.source_png_sha256` (the key [`KEY_SOURCE_PNG`]) equals the record's `atlas_sha256`,
//!   compared as strings: the PNG master is neither read nor hashed;
//! - one array layer per manifest frame, and a full mip chain ([`mips::chain_length`]);
//! - BC7 sRGB, or RGBA8 sRGB only with `ss.fallback` (the owner's per-identity fallback,
//!   Amendment 2 §A2.3), never the other combinations;
//! - the content rectangle (`ss.content_rect`, D-3) is whole 4-texel blocks inside the frame
//!   and level 0 is its size; the client's bubble shader maps the frame's UV into it (WP5), and
//!   packs frame pixels in 16-bit lanes, so a frame side is at most 65,535 pixels;
//! - the frame and layer count fit the device's limits, when the caller has a device.
//!
//! The level data is read only when the caller asks for it ([`UnitGpuMediaFiles::read_levels`]),
//! so a caller that shares one upload between identities with the same master reads each
//! distinct file's levels once.
//!
//! # How it fits
//! The client's media loader (`client::media`) calls [`has_gpu_media`] for each identity: an
//! identity with a GPU file is admitted from it alone, and any failure here is the identity's
//! typed [`MediaLoadError::GpuTexture`]; the PNG master is never read as a fallback (charter
//! §1.2). An identity without a GPU file keeps the PNG path until the converted set is committed
//! (WP1b).
//!
//! # Invariants
//! - Nothing here writes a file or decodes a texel.
//! - Each refusal names the first field that differs, in the order of the list above.

use crate::gpu_texture::{
    gpu_texture_path,
    ktx2_file::{self, Ktx2Error, Ktx2Header, TextureArray, TextureFormat},
    mips::{self, ContentRect},
    GPU_FORMAT_VERSION, KEY_CONTENT_RECT, KEY_FALLBACK, KEY_FORMAT, KEY_SOURCE_PNG,
};
use crate::manifest::damaged_companion_name;
use crate::media::{
    media_paths, read_companion_manifest, read_unit_manifest, MediaLoadError, TextureLimits,
    UnitManifest,
};
use crate::provenance::{provenance_path, MediaProvenance, ProvenanceError};
use crate::FlipbookAtlasMeta;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Why an identity's GPU file is not admitted.
#[derive(Debug, thiserror::Error)]
pub enum GpuMediaError {
    /// The file is not a KTX2 texture array of a format this project writes.
    #[error(transparent)]
    Container(#[from] Ktx2Error),
    /// The identity's provenance record, which names its master, cannot be read.
    #[error("its provenance record cannot be read: {0}")]
    Provenance(#[source] ProvenanceError),
    /// A key/value entry the client relies on is absent.
    #[error("the key/value entry {key} is missing")]
    MissingKey {
        /// The missing key.
        key: &'static str,
    },
    /// The file declares another GPU file format version.
    #[error("ss.format is {found:?}, expected {expected}")]
    FormatVersion {
        /// The value found.
        found: String,
        /// [`GPU_FORMAT_VERSION`].
        expected: u32,
    },
    /// The file was encoded from another master than the one the provenance records (a PNG
    /// re-baked after encoding, or a file copied from another identity).
    #[error("ss.source_png_sha256 names master {file}, but the provenance records {record}")]
    StaleMaster {
        /// The SHA-256 the file names.
        file: String,
        /// The record's `atlas_sha256`.
        record: String,
    },
    /// The layer count differs from the manifest's frame count.
    #[error("{found} array layers, but the manifest has {expected} frames")]
    LayerCount {
        /// Layers in the file.
        found: u32,
        /// `total_frames` of the manifest.
        expected: u32,
    },
    /// The format and the fallback key disagree: an RGBA8 file without `ss.fallback`, or a BC7
    /// file with it.
    #[error("a {format} file {}", if *.fallback { "with ss.fallback" } else { "without ss.fallback" })]
    FallbackRule {
        /// The file's format.
        format: TextureFormat,
        /// Whether it carries `ss.fallback`.
        fallback: bool,
    },
    /// The content rectangle is not whole 4-texel blocks inside the frame, or level 0 is not
    /// its size.
    #[error(
        "content rectangle {rect:?} with a {size:?} level 0 is not whole blocks inside the \
         {frame:?} frame, of level 0's size"
    )]
    ContentRect {
        /// The `ss.content_rect` value.
        rect: String,
        /// Level-0 size of the file (width, height).
        size: [u32; 2],
        /// The manifest's frame size (width, height).
        frame: [u32; 2],
    },
    /// The mip chain is not the full chain down to 4 texels.
    #[error("{found} mip levels, expected the full chain of {expected}")]
    LevelCount {
        /// Levels in the file.
        found: u32,
        /// [`mips::chain_length`] of level 0.
        expected: usize,
    },
    /// The frame or the layer count exceeds the device's limits.
    #[error(
        "{frame:?} frames in {layers} layers exceed the device's {max_dimension_2d}-texel \
         dimension or {max_array_layers}-layer limit"
    )]
    DeviceLimits {
        /// Frame size (width, height).
        frame: [u32; 2],
        /// Layers.
        layers: u32,
        /// `max_texture_dimension_2d`.
        max_dimension_2d: u32,
        /// `max_texture_array_layers`.
        max_array_layers: u32,
    },
    /// A damaged companion does not fit its identity (plan
    /// `2026-12-16-flipbook-media-memory.md` D-4): its manifest fails
    /// [`FlipbookAtlasMeta::validate_companion`], or its GPU file differs from the identity's in
    /// format, level-0 size, content rectangle or level count, so the two cannot be one array.
    #[error("the damaged companion does not compose with its identity: {reason}")]
    Companion {
        /// The first difference found.
        reason: String,
    },
    /// The identity's layers and its companion's together exceed the array-layer limit.
    #[error("{layers} composed layers exceed the {max}-layer limit")]
    ComposedLayers {
        /// The identity's layers plus the companion's.
        layers: u32,
        /// The limit: the device's, else [`crate::frame_budget::MAX_ATLAS_FRAMES`].
        max: u32,
    },
    /// The file is BC7 and the adapter cannot sample BC formats; nothing is decoded to RGBA in
    /// its place (D-2, charter §1.2).
    #[error("the file is BC7 and the adapter has no BC texture compression")]
    NoBlockCompression,
}

/// One identity's GPU file read and checked, without its level data decompressed.
#[derive(Debug)]
pub struct UnitGpuMediaFiles {
    /// The identity's checked manifest.
    pub manifest: UnitManifest,
    /// SHA-256 (lowercase hex) of the PNG master the file was encoded from: its
    /// `ss.source_png_sha256`, equal to the provenance record's `atlas_sha256`.
    pub master_sha256: String,
    /// The file's header and key/value data.
    pub header: Ktx2Header,
    /// The part of each frame the file holds (`ss.content_rect`), in frame pixels; level 0 is
    /// its size.
    pub content_rect: ContentRect,
    /// Exact KTX2 path.
    pub path: PathBuf,
}

impl UnitGpuMediaFiles {
    /// Reads the file's levels and decompresses them.
    ///
    /// # Errors
    /// [`MediaLoadError::Io`] if the file can no longer be read;
    /// [`MediaLoadError::GpuTexture`] with [`GpuMediaError::Container`] for a level outside the
    /// file, of the wrong size, or that does not decompress.
    pub fn read_levels(self) -> Result<TextureArray, MediaLoadError> {
        let bytes = std::fs::read(&self.path).map_err(|source| MediaLoadError::Io {
            path: self.path.clone(),
            source,
        })?;
        ktx2_file::read(&bytes).map_err(|source| MediaLoadError::GpuTexture {
            path: self.path,
            cause: Box::new(source.into()),
        })
    }
}

/// Whether `slug` ships a GPU file in `directory` (`<slug>.ktx2` is a file).
///
/// # Errors
/// [`MediaLoadError::InvalidSlug`] for a slug that cannot name a portable file.
pub fn has_gpu_media(directory: &Path, slug: &str) -> Result<bool, MediaLoadError> {
    media_paths(directory, slug)?;
    Ok(gpu_texture_path(directory, slug).is_file())
}

/// Reads and checks `slug`'s manifest, provenance record and GPU file in `directory` (see the
/// module docs); `limits` from the actual device, or `None` for a CPU-only caller.
///
/// # Errors
/// The manifest's errors as [`read_unit_manifest`]; [`MediaLoadError::Io`] for an unreadable
/// GPU file; [`MediaLoadError::GpuTexture`] naming the provenance path for an unreadable record,
/// or the GPU file's path with the first [`check_header`] or device-limit refusal.
pub fn read_unit_gpu_media(
    directory: &Path,
    slug: &str,
    limits: Option<TextureLimits>,
) -> Result<UnitGpuMediaFiles, MediaLoadError> {
    read_gpu_files(
        directory,
        slug,
        read_unit_manifest(directory, slug)?,
        limits,
    )
}

/// Reads and checks the damaged companion `<slug>.damaged` of `slug` in `directory` as
/// [`read_unit_gpu_media`] reads an identity: its manifest ([`read_companion_manifest`]), its
/// provenance record and `<slug>.damaged.ktx2`. Whether it composes with its identity is
/// [`check_companion`]'s check.
///
/// # Errors
/// As [`read_unit_gpu_media`].
pub fn read_companion_gpu_media(
    directory: &Path,
    slug: &str,
    limits: Option<TextureLimits>,
) -> Result<UnitGpuMediaFiles, MediaLoadError> {
    let atlas = damaged_companion_name(slug);
    read_gpu_files(
        directory,
        &atlas,
        read_companion_manifest(directory, slug)?,
        limits,
    )
}

/// The GPU file, record and header checks of [`read_unit_gpu_media`] for the atlas `atlas`
/// whose checked manifest is `manifest`.
fn read_gpu_files(
    directory: &Path,
    atlas: &str,
    manifest: UnitManifest,
    limits: Option<TextureLimits>,
) -> Result<UnitGpuMediaFiles, MediaLoadError> {
    let path = gpu_texture_path(directory, atlas);
    let refuse = |path: &Path, cause: GpuMediaError| MediaLoadError::GpuTexture {
        path: path.to_path_buf(),
        cause: Box::new(cause),
    };
    let header = read_file_header(&path)?;
    let record_path = provenance_path(directory, atlas)
        .map_err(|error| refuse(&path, GpuMediaError::Provenance(error)))?;
    let record = MediaProvenance::load(&record_path)
        .map_err(|error| refuse(&record_path, GpuMediaError::Provenance(error)))?;
    let content_rect = check_header(&header, &manifest.metadata, &record.atlas_sha256)
        .map_err(|cause| refuse(&path, cause))?;
    if let Some(limits) = limits {
        check_limits(&manifest.metadata, limits).map_err(|cause| refuse(&path, cause))?;
    }
    Ok(UnitGpuMediaFiles {
        manifest,
        master_sha256: record.atlas_sha256,
        header,
        content_rect,
        path,
    })
}

/// Bytes read of a GPU file for its header, level index and key/value data, which take a few
/// hundred.
const HEADER_READ_BYTES: u64 = 16 * 1024;

/// The header of the GPU file at `path`.
///
/// # Errors
/// [`MediaLoadError::Io`] for an unreadable file; [`MediaLoadError::GpuTexture`] with the refusal
/// of [`ktx2_file::read_header`].
// PERFORMANCE RATIONALE:
// Why: Admission reads the header of every shipped file, and reading the files whole took seconds
// of a cold client start for over a gigabyte that it dropped again.
// What: Only the start of the file is read; a header that does not read from it is judged by the
// whole file, so a file is refused for the same reason as before.
// Trade-off: A refused file is read twice, and `read_levels` opens the file again.
fn read_file_header(path: &Path) -> Result<Ktx2Header, MediaLoadError> {
    let io = |source| MediaLoadError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut start = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(HEADER_READ_BYTES).read_to_end(&mut start))
        .map_err(io)?;
    if let Ok(header) = ktx2_file::read_header(&start) {
        return Ok(header);
    }
    ktx2_file::read_header(&std::fs::read(path).map_err(io)?).map_err(|error| {
        MediaLoadError::GpuTexture {
            path: path.to_path_buf(),
            cause: Box::new(error.into()),
        }
    })
}

/// Checks a GPU file's header against its manifest and the master SHA-256 its provenance
/// records (see the module docs for the order), and returns its content rectangle.
///
/// # Errors
/// The first [`GpuMediaError`] that applies.
pub fn check_header(
    header: &Ktx2Header,
    metadata: &FlipbookAtlasMeta,
    master_sha256: &str,
) -> Result<ContentRect, GpuMediaError> {
    let key = |key: &'static str| {
        header
            .key_values
            .get(key)
            .ok_or(GpuMediaError::MissingKey { key })
    };
    let version = key(KEY_FORMAT)?;
    if version.parse::<u32>().ok() != Some(GPU_FORMAT_VERSION) {
        return Err(GpuMediaError::FormatVersion {
            found: version.clone(),
            expected: GPU_FORMAT_VERSION,
        });
    }
    let master = key(KEY_SOURCE_PNG)?;
    if master != master_sha256 {
        return Err(GpuMediaError::StaleMaster {
            file: master.clone(),
            record: master_sha256.to_string(),
        });
    }
    if header.layers != metadata.total_frames {
        return Err(GpuMediaError::LayerCount {
            found: header.layers,
            expected: metadata.total_frames,
        });
    }
    let fallback = header.key_values.contains_key(KEY_FALLBACK);
    if fallback != (header.format == TextureFormat::Rgba8Srgb) {
        return Err(GpuMediaError::FallbackRule {
            format: header.format,
            fallback,
        });
    }
    let value = key(KEY_CONTENT_RECT)?;
    let frame = [metadata.frame_width, metadata.frame_height];
    let size = [header.width, header.height];
    let block = ktx2_file::BC7_BLOCK_SIDE;
    let Some(rect) = ContentRect::parse(value).filter(|rect| {
        frame.iter().all(|side| u16::try_from(*side).is_ok())
            && rect.fits(frame[0], frame[1])
            && [rect.x, rect.y, rect.width, rect.height]
                .iter()
                .all(|v| v % block == 0)
            && [rect.width, rect.height] == size
    }) else {
        return Err(GpuMediaError::ContentRect {
            rect: value.clone(),
            size,
            frame,
        });
    };
    let expected = mips::chain_length(header.width, header.height);
    if header.level_count as usize != expected {
        return Err(GpuMediaError::LevelCount {
            found: header.level_count,
            expected,
        });
    }
    Ok(rect)
}

/// Checks that `companion` (read by [`read_companion_gpu_media`]) composes with its identity
/// `identity` (read by [`read_unit_gpu_media`]) into one texture array of at most `max_layers`
/// layers (plan `2026-12-16-flipbook-media-memory.md` D-4): the manifests pass
/// [`FlipbookAtlasMeta::validate_companion`], and the files share format, level-0 size, content
/// rectangle and level count. The encoder writes one content rectangle for an identity and its
/// companions, so a difference means the files were not encoded together. Returns the composed
/// layer count.
///
/// # Errors
/// [`GpuMediaError::Companion`] for the first difference; [`GpuMediaError::ComposedLayers`]
/// above `max_layers`.
pub fn check_companion(
    identity: &UnitGpuMediaFiles,
    companion: &UnitGpuMediaFiles,
    max_layers: u32,
) -> Result<u32, GpuMediaError> {
    let refuse = |reason: String| Err(GpuMediaError::Companion { reason });
    if let Err(error) = companion
        .manifest
        .metadata
        .validate_companion(&identity.manifest.metadata)
    {
        return refuse(error.to_string());
    }
    let (own, other) = (&identity.header, &companion.header);
    if own.format != other.format {
        return refuse(format!(
            "{} against the identity's {}",
            other.format, own.format
        ));
    }
    if (own.width, own.height) != (other.width, other.height) {
        return refuse(format!(
            "level 0 is {}x{}, the identity's {}x{}",
            other.width, other.height, own.width, own.height
        ));
    }
    if identity.content_rect != companion.content_rect {
        return refuse(format!(
            "content rectangle {} against the identity's {}",
            companion.content_rect, identity.content_rect
        ));
    }
    if own.level_count != other.level_count {
        return refuse(format!(
            "{} mip levels against the identity's {}",
            other.level_count, own.level_count
        ));
    }
    let layers = own.layers.saturating_add(other.layers);
    if layers > max_layers {
        return Err(GpuMediaError::ComposedLayers {
            layers,
            max: max_layers,
        });
    }
    Ok(layers)
}

/// The texture array of an identity composed with its damaged companion (plan
/// `2026-12-16-flipbook-media-memory.md` D-4): layers `0..N` are `identity`'s, `N..N+M` the
/// companion's, at every level. Both are stored level-major (each level holds its layers one
/// after another), so each composed level is the identity's level followed by the companion's.
///
/// # Errors
/// [`GpuMediaError::Companion`] when the two differ in format, size or level count (checked by
/// [`check_companion`] at admission; checked again here because the files are read again at
/// upload).
pub fn compose_companion(
    identity: TextureArray,
    companion: TextureArray,
) -> Result<TextureArray, GpuMediaError> {
    if identity.format != companion.format
        || (identity.width, identity.height) != (companion.width, companion.height)
        || identity.levels.len() != companion.levels.len()
    {
        return Err(GpuMediaError::Companion {
            reason: "the files read at upload differ in format, size or level count".into(),
        });
    }
    let layers = identity.layers.saturating_add(companion.layers);
    let levels = identity
        .levels
        .into_iter()
        .zip(companion.levels)
        .map(|(mut own, other)| {
            own.extend_from_slice(&other);
            own
        })
        .collect();
    Ok(TextureArray {
        layers,
        levels,
        ..identity
    })
}

/// Whether the frames and layers of `metadata` fit the device's `limits`.
fn check_limits(metadata: &FlipbookAtlasMeta, limits: TextureLimits) -> Result<(), GpuMediaError> {
    if metadata.frame_width > limits.max_dimension_2d
        || metadata.frame_height > limits.max_dimension_2d
        || metadata.total_frames > limits.max_array_layers
    {
        return Err(GpuMediaError::DeviceLimits {
            frame: [metadata.frame_width, metadata.frame_height],
            layers: metadata.total_frames,
            max_dimension_2d: limits.max_dimension_2d,
            max_array_layers: limits.max_array_layers,
        });
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::gpu_texture::ktx2_file::Supercompression;
    use crate::{manifest::AtlasAlpha, ActionSlice, FlipbookLayout};
    use sim_types::AnimState;
    use std::collections::BTreeMap;

    const MASTER: &str = "ab12";

    fn metadata() -> FlipbookAtlasMeta {
        FlipbookAtlasMeta {
            name: "unit".into(),
            frame_width: 16,
            frame_height: 16,
            fps: 12,
            total_frames: 3,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::from([(
                AnimState::Idle,
                ActionSlice {
                    start_frame: 0,
                    frame_count: 3,
                    looping: true,
                    hold_last_frame: false,
                    duration_ms: None,
                },
            )]),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            alpha: AtlasAlpha::Straight,
        }
    }

    /// The header WP1 writes for [`metadata`]: BC7, three layers, 16 → 8 → 4.
    fn header() -> Ktx2Header {
        Ktx2Header {
            format: TextureFormat::Bc7Srgb,
            width: 16,
            height: 16,
            layers: 3,
            level_count: 3,
            supercompression: Supercompression::Zstandard,
            key_values: BTreeMap::from([
                (KEY_FORMAT.to_string(), GPU_FORMAT_VERSION.to_string()),
                (KEY_SOURCE_PNG.to_string(), MASTER.to_string()),
                (KEY_CONTENT_RECT.to_string(), "0 0 16 16".to_string()),
            ]),
        }
    }

    fn check(header: &Ktx2Header) -> Result<ContentRect, GpuMediaError> {
        check_header(header, &metadata(), MASTER)
    }

    #[test]
    fn a_header_as_wp1_writes_it_is_admitted() {
        assert!(check(&header()).is_ok());
        let mut fallback = header();
        fallback.format = TextureFormat::Rgba8Srgb;
        fallback
            .key_values
            .insert(KEY_FALLBACK.into(), "owner".into());
        assert!(check(&fallback).is_ok(), "RGBA8 with ss.fallback");
    }

    #[test]
    fn each_field_that_differs_is_its_own_typed_refusal() {
        let mut stale = header();
        stale
            .key_values
            .insert(KEY_SOURCE_PNG.into(), "cd34".into());
        assert!(matches!(
            check(&stale),
            Err(GpuMediaError::StaleMaster { file, record }) if file == "cd34" && record == MASTER
        ));
        let mut missing = header();
        missing.key_values.remove(KEY_SOURCE_PNG);
        assert!(matches!(
            check(&missing),
            Err(GpuMediaError::MissingKey {
                key: KEY_SOURCE_PNG
            })
        ));
        let mut version = header();
        version.key_values.insert(KEY_FORMAT.into(), "2".into());
        assert!(matches!(
            check(&version),
            Err(GpuMediaError::FormatVersion { .. })
        ));
        let mut layers = header();
        layers.layers = 4;
        assert!(matches!(
            check(&layers),
            Err(GpuMediaError::LayerCount {
                found: 4,
                expected: 3
            })
        ));
        let mut rgba = header();
        rgba.format = TextureFormat::Rgba8Srgb;
        assert!(matches!(
            check(&rgba),
            Err(GpuMediaError::FallbackRule {
                format: TextureFormat::Rgba8Srgb,
                fallback: false
            })
        ));
        let mut flagged = header();
        flagged
            .key_values
            .insert(KEY_FALLBACK.into(), "owner".into());
        assert!(matches!(
            check(&flagged),
            Err(GpuMediaError::FallbackRule {
                format: TextureFormat::Bc7Srgb,
                fallback: true
            })
        ));
        let mut levels = header();
        levels.level_count = 1;
        assert!(matches!(
            check(&levels),
            Err(GpuMediaError::LevelCount {
                found: 1,
                expected: 3
            })
        ));
    }

    /// A trimmed file (WP5) is admitted with its rectangle; one whose rectangle is malformed,
    /// outside the frame, not whole blocks or not level 0's size is refused.
    #[test]
    fn a_trimmed_file_is_admitted_and_a_bad_rectangle_refused() {
        let mut trimmed = header();
        trimmed
            .key_values
            .insert(KEY_CONTENT_RECT.into(), "4 8 8 8".into());
        [trimmed.width, trimmed.height] = [8, 8];
        trimmed.level_count = 2;
        assert_eq!(
            check(&trimmed).ok(),
            Some(ContentRect {
                x: 4,
                y: 8,
                width: 8,
                height: 8
            })
        );
        assert_eq!(check(&header()).ok(), Some(ContentRect::full(16)));
        for (rect, size) in [
            ("4 4 8 8", [16, 16]),
            ("0 0 16 16", [8, 8]),
            ("12 0 8 8", [8, 8]),
            ("2 0 8 8", [8, 8]),
            ("0 0 6 8", [6, 8]),
            ("0 0 0 8", [0, 8]),
            ("0 0 16", [16, 16]),
            ("0 0 16 16 0", [16, 16]),
            ("0 0 sixteen 16", [16, 16]),
        ] {
            let mut trimmed = header();
            trimmed
                .key_values
                .insert(KEY_CONTENT_RECT.into(), rect.into());
            [trimmed.width, trimmed.height] = size;
            assert!(
                matches!(check(&trimmed), Err(GpuMediaError::ContentRect { .. })),
                "{rect} at {size:?}"
            );
        }
    }

    #[test]
    fn frames_or_layers_beyond_the_device_are_refused() {
        let limits = |max_dimension_2d, max_array_layers| TextureLimits {
            max_dimension_2d,
            max_array_layers,
        };
        assert!(check_limits(&metadata(), limits(16, 3)).is_ok());
        assert!(matches!(
            check_limits(&metadata(), limits(8, 3)),
            Err(GpuMediaError::DeviceLimits { .. })
        ));
        assert!(matches!(
            check_limits(&metadata(), limits(16, 2)),
            Err(GpuMediaError::DeviceLimits { .. })
        ));
    }
    /// A [`UnitGpuMediaFiles`] of `metadata` with `header`, for [`check_companion`].
    fn files(metadata: FlipbookAtlasMeta, header: Ktx2Header) -> UnitGpuMediaFiles {
        UnitGpuMediaFiles {
            manifest: UnitManifest {
                metadata,
                metadata_path: PathBuf::from("unit.flipbook.ron"),
                metadata_digest: String::new(),
                strip_height: 0,
                expected_bytes: 0,
            },
            master_sha256: MASTER.into(),
            content_rect: ContentRect::full(header.width),
            header,
            path: PathBuf::from("unit.ktx2"),
        }
    }

    /// The damaged companion of [`metadata`]: two frames of damaged Idle.
    fn companion_metadata() -> FlipbookAtlasMeta {
        let mut meta = metadata();
        meta.name = "unit.damaged".into();
        meta.total_frames = 2;
        let mut slice = meta.actions[&AnimState::Idle];
        slice.frame_count = 2;
        meta.actions.clear();
        meta.damaged.insert(AnimState::Idle, slice);
        meta
    }

    fn companion_header() -> Ktx2Header {
        Ktx2Header {
            layers: 2,
            ..header()
        }
    }

    /// A companion encoded with its identity composes (3 + 2 layers); a manifest that does not
    /// fit, a different format, size, rectangle or chain, and a cap below the sum are each
    /// refused.
    #[test]
    fn a_companion_composes_only_when_it_matches_its_identity() {
        let identity = files(metadata(), header());
        let companion = |meta, header| files(meta, header);
        assert_eq!(
            check_companion(
                &identity,
                &companion(companion_metadata(), companion_header()),
                256
            )
            .ok(),
            Some(5)
        );
        assert!(matches!(
            check_companion(
                &identity,
                &companion(companion_metadata(), companion_header()),
                4
            ),
            Err(GpuMediaError::ComposedLayers { layers: 5, max: 4 })
        ));
        let mut renamed = companion_metadata();
        renamed.name = "other.damaged".into();
        let mut rgba = companion_header();
        rgba.format = TextureFormat::Rgba8Srgb;
        let mut smaller = companion_header();
        [smaller.width, smaller.height] = [8, 8];
        let mut shorter = companion_header();
        shorter.level_count = 2;
        let mut trimmed = companion(companion_metadata(), companion_header());
        trimmed.content_rect = ContentRect {
            x: 0,
            y: 0,
            width: 8,
            height: 16,
        };
        for (what, refused) in [
            ("name", companion(renamed, companion_header())),
            ("format", companion(companion_metadata(), rgba)),
            ("size", companion(companion_metadata(), smaller)),
            ("chain", companion(companion_metadata(), shorter)),
            ("rectangle", trimmed),
        ] {
            assert!(
                matches!(
                    check_companion(&identity, &refused, 256),
                    Err(GpuMediaError::Companion { .. })
                ),
                "{what}"
            );
        }
    }

    /// Each composed level is the identity's layers then the companion's.
    #[test]
    fn composing_appends_the_companions_layers_at_every_level() {
        let array = |layers, fill: u8| TextureArray {
            format: TextureFormat::Rgba8Srgb,
            width: 2,
            height: 2,
            layers,
            levels: vec![
                vec![fill; 16 * layers as usize],
                vec![fill; 4 * layers as usize],
            ],
            key_values: BTreeMap::new(),
        };
        let composed = compose_companion(array(3, 1), array(2, 2)).expect("composes");
        assert_eq!(composed.layers, 5);
        assert_eq!(composed.levels[0].len(), 80);
        assert_eq!(&composed.levels[0][..48], &[1; 48][..]);
        assert_eq!(&composed.levels[0][48..], &[2; 32][..]);
        assert_eq!(&composed.levels[1][12..], &[2; 8][..]);
        let mut short = array(2, 2);
        short.levels.pop();
        assert!(matches!(
            compose_companion(array(3, 1), short),
            Err(GpuMediaError::Companion { .. })
        ));
    }

    /// The composed manifest shifts the companion's slices behind the identity's frames into
    /// `damaged` and refuses a companion that cannot share one array.
    #[test]
    fn the_composed_manifest_shifts_the_companion_into_damaged() {
        let composed = metadata()
            .composed_with_companion(&companion_metadata())
            .expect("composes");
        assert_eq!(composed.total_frames, 5);
        assert_eq!(composed.name, "unit");
        assert_eq!(composed.damaged[&AnimState::Idle].start_frame, 3);
        assert_eq!(composed.damaged[&AnimState::Idle].frame_count, 2);
        assert_eq!(composed.actions, metadata().actions);
        let mut opaque = companion_metadata();
        opaque.alpha = AtlasAlpha::Opaque;
        let mut faster = companion_metadata();
        faster.fps = 24;
        let mut walk = companion_metadata();
        let slice = walk.damaged.remove(&AnimState::Idle).expect("idle");
        walk.damaged.insert(AnimState::Walk, slice);
        for (what, companion) in [("alpha", opaque), ("fps", faster), ("base state", walk)] {
            assert!(
                metadata().composed_with_companion(&companion).is_err(),
                "{what}"
            );
        }
        assert!(
            composed
                .composed_with_companion(&companion_metadata())
                .is_err(),
            "an identity that already packs damaged slices"
        );
    }
}
