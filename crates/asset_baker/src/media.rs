//! Exact CPU-side admission of one authored flipbook pair.
//!
//! A slug selects only its own PNG and RON. Metadata, decoded dimensions and action
//! ranges are validated together; no missing identity or action receives substitute
//! pixels. Digests describe the same immutable read buffers that were parsed/decoded,
//! and are content evidence rather than a claim of artistic approval.

use crate::{BakerError, FlipbookAtlasMeta, FlipbookLayout, Morph, SliceKey};
use sim_types::AnimState;
use std::{
    io::Cursor,
    path::{Path, PathBuf},
};

/// Optional limits from the actual rendering device, measured in pixels/layers.
#[derive(Debug, Clone, Copy)]
pub struct TextureLimits {
    /// Maximum width or height of a 2D image (also applies to the portrait strip).
    pub max_dimension_2d: u32,
    /// Maximum number of layers in the sampled texture array.
    pub max_array_layers: u32,
}

/// A precise failure to admit an explicitly named media pair.
#[derive(Debug, thiserror::Error)]
pub enum MediaLoadError {
    /// A slug cannot name a portable file within the selected texture directory.
    #[error("invalid media filename identity {slug:?}")]
    InvalidSlug {
        /// Rejected authored identity.
        slug: String,
    },
    /// A required file could not be read.
    #[error("cannot read media {path}: {source}")]
    Io {
        /// Exact selected path.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// Metadata could not be parsed or validated.
    #[error("invalid media metadata {path}: {source}")]
    Metadata {
        /// Exact selected metadata path.
        path: PathBuf,
        /// Parser/validation cause.
        #[source]
        source: BakerError,
    },
    /// The PNG decoder rejected the real selected bytes.
    #[error("invalid media image {path}: {source}")]
    Image {
        /// Exact selected image path.
        path: PathBuf,
        /// Decoder cause.
        #[source]
        source: image::ImageError,
    },
    /// The pair cannot represent the requested identity or supported texture format.
    #[error("invalid media representation at {path}: {reason}")]
    Representation {
        /// Exact offending metadata/image path.
        path: PathBuf,
        /// Violated representation invariant.
        reason: String,
    },
    /// A requested action was not authored; another action is never substituted.
    #[error("media {path} has no authored {action:?} action")]
    MissingAction {
        /// Exact metadata path.
        path: PathBuf,
        /// Requested gameplay animation.
        action: AnimState,
    },
    /// A mode atlas lacks one of its morphs; the default atlas is never substituted.
    #[error("mode media {path} has no authored {morph:?} morph")]
    MissingMorph {
        /// Exact metadata path.
        path: PathBuf,
        /// The missing morph.
        morph: Morph,
    },
    /// The identity's KTX2 GPU file (`<slug>.ktx2`) cannot be admitted (plan
    /// `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2 and Amendment 2 §A2.4); the PNG
    /// master is never read instead.
    #[error("cannot admit GPU media {path}: {cause}")]
    GpuTexture {
        /// Exact KTX2 (or provenance) path.
        path: PathBuf,
        /// What differs (boxed: the cause is large and rare, and every media result carries
        /// this error type).
        #[source]
        cause: Box<crate::gpu_media::GpuMediaError>,
    },
    /// An atlas lacks a damaged slice it is required to hold (plan
    /// `2026-12-16-damaged-media-state.md`, D-1).
    #[error("media {path} has no authored damaged {state:?} slice")]
    MissingDamaged {
        /// Exact metadata path.
        path: PathBuf,
        /// The base state of the missing damaged slice.
        state: AnimState,
    },
}

/// Structurally admitted own-file media, before any GPU allocation.
#[derive(Debug)]
pub struct LoadedUnitMedia {
    /// Validated identity, dimensions and authored action ranges.
    pub metadata: FlipbookAtlasMeta,
    /// Decoded RGBA8 pixels in vertical-strip/layer order.
    pub rgba: Vec<u8>,
    /// Full strip height in pixels, checked against multiplication overflow.
    pub strip_height: u32,
    /// Lowercase BLAKE3 digest of the PNG bytes that were actually decoded.
    pub png_digest: String,
    /// Lowercase BLAKE3 digest of the RON bytes that were actually parsed.
    pub metadata_digest: String,
    /// Minimum/maximum observed alpha, without inventing transparency.
    pub alpha_range: [u8; 2],
}

/// [`media_paths`] of an atlas name: an identity's slug, or the name of its damaged companion
/// `<slug>.damaged` ([`crate::manifest::damaged_companion_name`]; plan
/// `2026-12-16-damaged-media-state.md`, Amendment 1), whose slug part follows the same rules.
/// The bake, its provenance record and the placeholder installer write companions through it;
/// a catalog identity's media is still resolved by [`media_paths`], which a dot never passes.
///
/// # Errors
/// [`MediaLoadError::InvalidSlug`] for a name whose slug part [`media_paths`] refuses.
pub fn atlas_paths(directory: &Path, atlas: &str) -> Result<(PathBuf, PathBuf), MediaLoadError> {
    let slug = atlas
        .strip_suffix(crate::manifest::DAMAGED_COMPANION_SUFFIX)
        .unwrap_or(atlas);
    media_paths(directory, slug).map_err(|_| MediaLoadError::InvalidSlug {
        slug: atlas.to_owned(),
    })?;
    Ok((
        directory.join(format!("{atlas}.png")),
        directory.join(format!("{atlas}.flipbook.ron")),
    ))
}

/// Resolves one portable own-file identity without interpreting it as a path.
/// Accepts ASCII letters, digits, underscores and hyphens, excluding Windows
/// device basenames. This deliberately narrower policy is identical on all hosts.
///
/// # Errors
/// Returns [`MediaLoadError::InvalidSlug`] for traversal, separators or blank names.
pub fn media_paths(directory: &Path, slug: &str) -> Result<(PathBuf, PathBuf), MediaLoadError> {
    // Windows rejects reserved basenames even with extensions; enforce the same
    // identity contract on every host so a published bundle remains portable.
    let basename = slug.to_ascii_uppercase();
    let reserved = matches!(basename.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            basename.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
        });
    if slug.is_empty()
        || reserved
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(MediaLoadError::InvalidSlug {
            slug: slug.to_owned(),
        });
    }
    Ok((
        directory.join(format!("{slug}.png")),
        directory.join(format!("{slug}.flipbook.ron")),
    ))
}

/// Loads one exact PNG/RON pair from `directory` (the texture directory itself).
///
/// `limits` comes from the actual GPU when used for rendering; CPU audits pass
/// `None` and make no device-compatibility claim. Image decoding retains the image
/// crate's allocation limits. No source file is rewritten and no alias is tried.
/// Equivalent to [`read_unit_media`] followed by [`UnitMediaFiles::decode`].
///
/// # Errors
/// Returns an exact-path typed failure for I/O, metadata, decoding, dimensions,
/// arithmetic overflow or device limits. Missing actions are checked on request.
pub fn load_unit_media(
    directory: &Path,
    slug: &str,
    limits: Option<TextureLimits>,
) -> Result<LoadedUnitMedia, MediaLoadError> {
    read_unit_media(directory, slug, limits)?.decode()
}

/// One exact PNG/RON pair read and checked, before its pixels are decoded.
///
/// Everything [`load_unit_media`] checks except the decode itself has been checked: the
/// metadata, the identity, the layout, the action ranges, the device limits and the PNG
/// header's dimensions. The digests identify the bytes, so a caller holding many identities
/// can decode each distinct PNG once (the client does, for interim placeholders, which are
/// byte copies of their donors' PNGs).
#[derive(Debug)]
pub struct UnitMediaFiles {
    /// Validated identity, dimensions and authored action ranges.
    pub metadata: FlipbookAtlasMeta,
    /// Full strip height in pixels, checked against multiplication overflow.
    pub strip_height: u32,
    /// Lowercase BLAKE3 digest of the PNG bytes read.
    pub png_digest: String,
    /// Lowercase BLAKE3 digest of the RON bytes that were actually parsed.
    pub metadata_digest: String,
    /// Exact PNG path, for decode errors.
    png_path: PathBuf,
    /// The encoded PNG bytes the digest describes.
    png_bytes: Vec<u8>,
    /// Decoded RGBA8 byte count the metadata implies.
    expected_bytes: usize,
}

impl UnitMediaFiles {
    /// Decodes the PNG into RGBA8 strip pixels and measures their alpha range.
    ///
    /// # Errors
    /// [`MediaLoadError::Image`] when the PNG does not decode, and
    /// [`MediaLoadError::Representation`] when the decoded byte count differs from the
    /// authored dimensions.
    pub fn decode(self) -> Result<LoadedUnitMedia, MediaLoadError> {
        let rgba =
            image::ImageReader::with_format(Cursor::new(&self.png_bytes), image::ImageFormat::Png)
                .decode()
                .map_err(|source| MediaLoadError::Image {
                    path: self.png_path.clone(),
                    source,
                })?
                .into_rgba8()
                .into_raw();
        if rgba.len() != self.expected_bytes {
            return Err(MediaLoadError::Representation {
                path: self.png_path,
                reason: "decoded RGBA byte count differs from authored dimensions".into(),
            });
        }
        let alpha_range = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .fold([u8::MAX, 0], |[low, high], pixel| {
                [low.min(pixel[3]), high.max(pixel[3])]
            });
        Ok(LoadedUnitMedia {
            metadata: self.metadata,
            rgba,
            strip_height: self.strip_height,
            png_digest: self.png_digest,
            metadata_digest: self.metadata_digest,
            alpha_range,
        })
    }
}

/// One identity's manifest read and checked, before any pixel file is opened: what
/// [`read_unit_media`] (the PNG master) and [`crate::gpu_media::read_unit_gpu_media`] (the KTX2
/// GPU file) both check first.
#[derive(Debug)]
pub struct UnitManifest {
    /// Validated identity, dimensions and authored action ranges.
    pub metadata: FlipbookAtlasMeta,
    /// Exact metadata path.
    pub metadata_path: PathBuf,
    /// Lowercase BLAKE3 digest of the RON bytes that were actually parsed.
    pub metadata_digest: String,
    /// Full strip height in pixels (`frame_height × total_frames`), checked against overflow.
    pub strip_height: u32,
    /// RGBA8 byte count of the whole strip, checked against addressable memory.
    pub expected_bytes: usize,
}

/// Reads and checks `slug`'s `.flipbook.ron` in `directory`: it parses and validates, names
/// `slug`, is a vertical strip with at least one action, and its ranges and strip size do not
/// overflow. No pixel file is read and no device limit is checked.
///
/// # Errors
/// [`MediaLoadError::InvalidSlug`], [`MediaLoadError::Io`], [`MediaLoadError::Metadata`] or
/// [`MediaLoadError::Representation`] naming the metadata path.
pub fn read_unit_manifest(directory: &Path, slug: &str) -> Result<UnitManifest, MediaLoadError> {
    let (_, metadata_path) = media_paths(directory, slug)?;
    read_manifest(metadata_path, slug, ManifestRole::Identity)
}

/// Reads and checks the manifest of `slug`'s damaged companion `<slug>.damaged` in `directory`
/// (plan `2026-12-16-damaged-media-state.md`, Amendment 1 A1.2): as [`read_unit_manifest`], but
/// it names the companion and holds damaged slices only (no action, no morph, at least one
/// damaged slice). Whether it fits its identity is [`FlipbookAtlasMeta::validate_companion`]'s
/// check, which needs the identity's manifest.
///
/// # Errors
/// As [`read_unit_manifest`].
pub fn read_companion_manifest(
    directory: &Path,
    slug: &str,
) -> Result<UnitManifest, MediaLoadError> {
    let atlas = crate::manifest::damaged_companion_name(slug);
    let (_, metadata_path) = atlas_paths(directory, &atlas)?;
    read_manifest(metadata_path, &atlas, ManifestRole::DamagedCompanion)
}

/// Whether `slug` ships a damaged companion in `directory`: any of `<slug>.damaged`'s PNG,
/// manifest, provenance record or GPU file exists. A companion that exists in part is still
/// one, so that its readers report the missing file rather than skip it.
///
/// # Errors
/// [`MediaLoadError::InvalidSlug`] for a slug that cannot name a portable file.
pub fn has_companion(directory: &Path, slug: &str) -> Result<bool, MediaLoadError> {
    let atlas = crate::manifest::damaged_companion_name(slug);
    let (png, manifest) = atlas_paths(directory, &atlas)?;
    Ok(png.exists()
        || manifest.exists()
        || directory.join(format!("{atlas}.provenance.ron")).exists()
        || crate::gpu_texture::gpu_texture_path(directory, &atlas).exists())
}

/// Which atlas of an identity a manifest is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManifestRole {
    /// The identity's own atlas (or a mode atlas): at least one action.
    Identity,
    /// Its damaged companion: damaged slices only.
    DamagedCompanion,
}

/// The checks of [`read_unit_manifest`] and [`read_companion_manifest`] on the manifest at
/// `metadata_path`, which must name `name`.
fn read_manifest(
    metadata_path: PathBuf,
    name: &str,
    role: ManifestRole,
) -> Result<UnitManifest, MediaLoadError> {
    let metadata_bytes = read(&metadata_path)?;
    let metadata: FlipbookAtlasMeta =
        ron::de::from_bytes(&metadata_bytes).map_err(|source| MediaLoadError::Metadata {
            path: metadata_path.clone(),
            source: BakerError::RonDeError(source),
        })?;
    metadata
        .validate()
        .map_err(|source| MediaLoadError::Metadata {
            path: metadata_path.clone(),
            source,
        })?;
    let invalid_meta = |reason: &str| MediaLoadError::Representation {
        path: metadata_path.clone(),
        reason: reason.into(),
    };
    if metadata.name != name {
        return Err(invalid_meta(
            "metadata identity differs from requested slug",
        ));
    }
    if metadata.layout != FlipbookLayout::VerticalStrip {
        return Err(invalid_meta("runtime supports vertical strips only"));
    }
    match role {
        ManifestRole::Identity if metadata.actions.is_empty() => {
            return Err(invalid_meta("at least one explicit action is required"));
        }
        ManifestRole::DamagedCompanion
            if !metadata.actions.is_empty()
                || !metadata.morphs.is_empty()
                || metadata.damaged.is_empty() =>
        {
            return Err(invalid_meta(
                "a damaged companion holds damaged slices only, at least one",
            ));
        }
        _ => {}
    }
    for action in metadata.actions.values().chain(metadata.damaged.values()) {
        if action.start_frame.checked_add(action.frame_count).is_none() {
            return Err(invalid_meta("action frame range overflows u32"));
        }
    }
    let strip_height = metadata
        .frame_height
        .checked_mul(metadata.total_frames)
        .ok_or_else(|| invalid_meta("strip height overflows u32"))?;
    let expected_bytes = u64::from(metadata.frame_width)
        .checked_mul(u64::from(strip_height))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or_else(|| invalid_meta("decoded byte count exceeds addressable memory"))?;
    Ok(UnitManifest {
        metadata,
        metadata_digest: blake3::hash(&metadata_bytes).to_hex().to_string(),
        metadata_path,
        strip_height,
        expected_bytes,
    })
}

/// Reads and checks one exact PNG/RON pair from `directory` without decoding its pixels
/// (see [`UnitMediaFiles`]); `limits` as for [`load_unit_media`].
///
/// # Errors
/// As [`load_unit_media`], except decoding failures, which [`UnitMediaFiles::decode`]
/// reports.
pub fn read_unit_media(
    directory: &Path,
    slug: &str,
    limits: Option<TextureLimits>,
) -> Result<UnitMediaFiles, MediaLoadError> {
    let (png_path, _) = media_paths(directory, slug)?;
    read_media_files(png_path, read_unit_manifest(directory, slug)?, limits)
}

/// Reads and checks the PNG and manifest of `slug`'s damaged companion `<slug>.damaged` in
/// `directory` without decoding its pixels: [`read_companion_manifest`], then the checks of
/// [`read_unit_media`] on its PNG.
///
/// # Errors
/// As [`read_unit_media`].
pub fn read_companion_media(
    directory: &Path,
    slug: &str,
    limits: Option<TextureLimits>,
) -> Result<UnitMediaFiles, MediaLoadError> {
    let atlas = crate::manifest::damaged_companion_name(slug);
    let (png_path, _) = atlas_paths(directory, &atlas)?;
    read_media_files(png_path, read_companion_manifest(directory, slug)?, limits)
}

/// [`read_companion_media`] followed by [`UnitMediaFiles::decode`].
///
/// # Errors
/// As [`load_unit_media`].
pub fn load_companion_media(
    directory: &Path,
    slug: &str,
    limits: Option<TextureLimits>,
) -> Result<LoadedUnitMedia, MediaLoadError> {
    read_companion_media(directory, slug, limits)?.decode()
}

/// The checks of [`read_unit_media`] on the PNG at `png_path` against its checked `manifest`.
fn read_media_files(
    png_path: PathBuf,
    manifest: UnitManifest,
    limits: Option<TextureLimits>,
) -> Result<UnitMediaFiles, MediaLoadError> {
    let UnitManifest {
        metadata,
        metadata_path,
        metadata_digest,
        strip_height,
        expected_bytes,
    } = manifest;
    if let Some(limits) = limits {
        if metadata.frame_width > limits.max_dimension_2d
            || strip_height > limits.max_dimension_2d
            || metadata.total_frames > limits.max_array_layers
        {
            return Err(MediaLoadError::Representation {
                path: metadata_path,
                reason: "array or portrait dimensions exceed the actual device limits".into(),
            });
        }
    }
    let png_bytes = read(&png_path)?;
    let decode_error = |source| MediaLoadError::Image {
        path: png_path.clone(),
        source,
    };
    let dimensions =
        image::ImageReader::with_format(Cursor::new(&png_bytes), image::ImageFormat::Png)
            .into_dimensions()
            .map_err(decode_error)?;
    if dimensions != (metadata.frame_width, strip_height) {
        return Err(MediaLoadError::Representation {
            path: png_path,
            reason: format!(
                "PNG dimensions {dimensions:?} differ from authored {}x{strip_height}",
                metadata.frame_width
            ),
        });
    }
    Ok(UnitMediaFiles {
        metadata,
        strip_height,
        png_digest: blake3::hash(&png_bytes).to_hex().to_string(),
        metadata_digest,
        png_path,
        png_bytes,
        expected_bytes,
    })
}

/// Rejects a missing explicit action without falling back to another slice.
///
/// # Errors
/// Returns [`MediaLoadError::MissingAction`] naming the requested metadata/action.
pub fn require_action(
    metadata: &FlipbookAtlasMeta,
    path: &Path,
    action: AnimState,
) -> Result<(), MediaLoadError> {
    if metadata.actions.contains_key(&action) {
        Ok(())
    } else {
        Err(MediaLoadError::MissingAction {
            path: path.to_owned(),
            action,
        })
    }
}

/// Rejects a mode atlas that lacks any of the `required` slices (plan
/// `2026-11-09-effect-visualization.md` WP13; [`crate::mode_media::required_mode_slices`]),
/// naming the first missing one in [`SliceKey`] order.
///
/// # Errors
/// [`MediaLoadError::MissingAction`], [`MediaLoadError::MissingDamaged`] or
/// [`MediaLoadError::MissingMorph`] naming the metadata.
pub fn require_slices(
    metadata: &FlipbookAtlasMeta,
    path: &Path,
    required: &[SliceKey],
) -> Result<(), MediaLoadError> {
    required.iter().try_for_each(|slot| match slot {
        SliceKey::Action(action) => require_action(metadata, path, *action),
        SliceKey::Damaged(state) if metadata.damaged.contains_key(state) => Ok(()),
        SliceKey::Damaged(state) => Err(MediaLoadError::MissingDamaged {
            path: path.to_owned(),
            state: *state,
        }),
        SliceKey::Morph(morph) if metadata.morphs.contains_key(morph) => Ok(()),
        SliceKey::Morph(morph) => Err(MediaLoadError::MissingMorph {
            path: path.to_owned(),
            morph: *morph,
        }),
    })
}

fn read(path: &Path) -> Result<Vec<u8>, MediaLoadError> {
    std::fs::read(path).map_err(|source| MediaLoadError::Io {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{manifest::AtlasAlpha, ActionSlice};
    use std::collections::BTreeMap;

    fn companion(name: &str) -> FlipbookAtlasMeta {
        FlipbookAtlasMeta {
            name: name.into(),
            frame_width: 4,
            frame_height: 4,
            fps: 12,
            total_frames: 2,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::new(),
            damaged: BTreeMap::from([(
                AnimState::Idle,
                ActionSlice {
                    start_frame: 0,
                    frame_count: 2,
                    looping: true,
                    hold_last_frame: false,
                    duration_ms: None,
                },
            )]),
            morphs: BTreeMap::new(),
            alpha: AtlasAlpha::Opaque,
        }
    }

    /// A companion's manifest is read under its own name with damaged slices only; the
    /// identity reader refuses it (no action), and a companion manifest with an action or of
    /// another name is refused. `has_companion` sees any one of its files.
    #[test]
    fn a_companion_manifest_is_read_by_its_own_rules() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!has_companion(dir.path(), "unit").expect("slug"));
        let path = dir.path().join("unit.damaged.flipbook.ron");
        companion("unit.damaged").save_to_ron(&path).expect("save");
        assert!(has_companion(dir.path(), "unit").expect("slug"));
        let read = read_companion_manifest(dir.path(), "unit").expect("a companion");
        assert_eq!(read.strip_height, 8);
        assert_eq!(read.metadata.name, "unit.damaged");
        assert!(matches!(
            read_unit_manifest(dir.path(), "unit"),
            Err(MediaLoadError::Io { .. })
        ));
        let mut with_action = companion("unit.damaged");
        with_action.total_frames = 4;
        let base = ActionSlice {
            start_frame: 2,
            ..with_action.damaged[&AnimState::Idle]
        };
        with_action.actions.insert(AnimState::Idle, base);
        with_action.save_to_ron(&path).expect("save");
        assert!(matches!(
            read_companion_manifest(dir.path(), "unit"),
            Err(MediaLoadError::Representation { .. })
        ));
        companion("other.damaged").save_to_ron(&path).expect("save");
        assert!(matches!(
            read_companion_manifest(dir.path(), "unit"),
            Err(MediaLoadError::Representation { .. })
        ));
        assert!(matches!(
            read_companion_manifest(dir.path(), "../unit"),
            Err(MediaLoadError::InvalidSlug { .. })
        ));
    }
}
