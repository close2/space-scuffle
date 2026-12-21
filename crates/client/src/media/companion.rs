//! Damaged companion atlases composed into their identity's texture array (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md` D-4; damaged-media plan
//! `docs/plans/2026-12-16-damaged-media-state.md` Amendment 1).
//!
//! # Responsibility
//! An identity's damaged clip ships as a separate atlas `<slug>.damaged` (its manifest,
//! provenance record and KTX2 file). This module admits it beside its identity, CPU-only like
//! every GPU file ([`admit_companion`]): the companion's manifest, record digest and header are
//! read and checked ([`read_companion_gpu_media`]), and it must compose with the identity
//! ([`check_companion`]: the manifests fit, the files share format, size, content rectangle and
//! level count, and the composed layers fit the array-layer cap). The composed manifest is the
//! identity's with the companion's slices shifted by the identity's frame count into `damaged`
//! ([`FlipbookAtlasMeta::composed_with_companion`]). At upload, [`read_composed`] reads both
//! files again and concatenates their levels ([`compose_companion`]): layers `0..N` are the
//! identity's, `N..N+M` the companion's.
//!
//! # How it fits
//! The composed array is its own upload with its own [`UploadKey`] (both masters and the
//! composed frame count), so residency ([`super::residency`]) holds either the identity's plain
//! array or the composed one: a budget tier with `damaged` asks for the composed key, any other
//! tier for the plain key, and the composed manifest is bound in the registry exactly while the
//! composed array is. Without a companion, or under a tier without damaged clips, the registry's
//! manifest has no `damaged` map and the damaged-media plan's D-3 fallback (show the undamaged
//! clip) applies.
//!
//! # Invariants
//! - A companion is composed only with a GPU file. An identity still decoded from its PNG
//!   master that ships a companion is refused at admission with a typed error, never shown
//!   without it silently (charter §1.2); no companion ships with a PNG-only identity.
//! - The composed layer count never exceeds `min(device limit, MAX_ATLAS_FRAMES)`.
//! - A companion that does not compose makes its identity unavailable with the reason.

use super::{AtlasKind, UploadKey};
use crate::media_budget::AtlasFootprint;
use asset_baker::frame_budget::MAX_ATLAS_FRAMES;
use asset_baker::gpu_media::{
    check_companion, compose_companion, read_companion_gpu_media, GpuMediaError, UnitGpuMediaFiles,
};
use asset_baker::gpu_texture::ktx2_file::TextureArray;
use asset_baker::manifest::damaged_companion_name;
use asset_baker::media::{has_companion, MediaLoadError, TextureLimits};
use asset_baker::FlipbookAtlasMeta;
use std::path::Path;

/// A damaged companion admitted beside its identity.
#[derive(Debug, Clone)]
pub(super) struct AdmittedCompanion {
    /// The upload of the identity's array composed with the companion.
    pub(super) key: UploadKey,
    /// What the companion adds to the GPU footprint, from its header.
    pub(super) footprint: AtlasFootprint,
    /// The identity's manifest with the companion's slices in `damaged`.
    pub(super) composed: FlipbookAtlasMeta,
}

/// The most layers a composed array may have on a device with `limits`: the device's
/// `max_texture_array_layers`, never above [`MAX_ATLAS_FRAMES`] (the bake's cap, Amendment 2
/// §A2.1); [`MAX_ATLAS_FRAMES`] without a device.
#[must_use]
pub(super) fn layer_cap(limits: Option<TextureLimits>) -> u32 {
    limits.map_or(MAX_ATLAS_FRAMES, |limits| {
        limits.max_array_layers.min(MAX_ATLAS_FRAMES)
    })
}

/// The upload key of `identity`'s array composed with `companion`: both masters (identity
/// first, joined by `+`), the frame height and the composed frame count.
fn composed_key(
    identity: &UnitGpuMediaFiles,
    companion: &UnitGpuMediaFiles,
    layers: u32,
) -> UploadKey {
    (
        AtlasKind::Ktx2,
        composed_master(&identity.master_sha256, &companion.master_sha256),
        identity.manifest.metadata.frame_height,
        layers,
    )
}

/// The master part of a composed upload key.
fn composed_master(identity: &str, companion: &str) -> String {
    format!("{identity}+{companion}")
}

/// Refuses `slug`'s PNG-decoded atlas when it ships a damaged companion (see the module
/// invariants).
///
/// # Errors
/// [`MediaLoadError::GpuTexture`] with [`GpuMediaError::Companion`] naming the companion's
/// directory entry; [`MediaLoadError::InvalidSlug`] for a slug that names no file.
pub(super) fn refuse_png_companion(directory: &Path, slug: &str) -> Result<(), MediaLoadError> {
    if !has_companion(directory, slug)? {
        return Ok(());
    }
    Err(MediaLoadError::GpuTexture {
        path: directory.join(damaged_companion_name(slug)),
        cause: Box::new(GpuMediaError::Companion {
            reason: format!(
                "'{slug}' is decoded from its PNG master, and a damaged companion composes only \
                 with a GPU file; encode the identity with `encode-gpu`"
            ),
        }),
    })
}

/// Admits `slug`'s damaged companion beside its GPU file `identity` for a device with `limits`
/// (see the module docs); `None` when the identity ships none.
///
/// # Errors
/// The companion's read and check failures ([`read_companion_gpu_media`]);
/// [`MediaLoadError::GpuTexture`] with [`check_companion`]'s refusal; [`MediaLoadError::Metadata`]
/// when the composed manifest does not validate.
pub(super) fn admit_companion(
    directory: &Path,
    slug: &str,
    identity: &UnitGpuMediaFiles,
    limits: Option<TextureLimits>,
) -> Result<Option<AdmittedCompanion>, MediaLoadError> {
    if !has_companion(directory, slug)? {
        return Ok(None);
    }
    let companion = read_companion_gpu_media(directory, slug, limits)?;
    let layers = check_companion(identity, &companion, layer_cap(limits)).map_err(|cause| {
        MediaLoadError::GpuTexture {
            path: companion.path.clone(),
            cause: Box::new(cause),
        }
    })?;
    let composed = identity
        .manifest
        .metadata
        .composed_with_companion(&companion.manifest.metadata)
        .map_err(|source| MediaLoadError::Metadata {
            path: companion.manifest.metadata_path.clone(),
            source,
        })?;
    Ok(Some(AdmittedCompanion {
        key: composed_key(identity, &companion, layers),
        footprint: AtlasFootprint {
            atlas: damaged_companion_name(slug),
            format: companion.header.format,
            width: companion.header.width,
            height: companion.header.height,
            layers: companion.header.layers,
            levels: companion.header.level_count,
            has_chain: true,
        },
        composed,
    }))
}

/// Reads `slug`'s damaged companion again at upload, checks that it still composes with
/// `identity` (the identity's files, read again too) into the upload `key`, and returns the
/// composed texture array of both files' levels.
///
/// # Errors
/// The companion's read failures; [`MediaLoadError::GpuTexture`] with
/// [`GpuMediaError::Companion`] when it no longer composes, or with [`GpuMediaError::StaleMaster`]
/// when either master is no longer the one admitted under `key`.
pub(super) fn read_composed(
    directory: &Path,
    slug: &str,
    identity: UnitGpuMediaFiles,
    key: &UploadKey,
    limits: Option<TextureLimits>,
) -> Result<TextureArray, MediaLoadError> {
    let companion = read_companion_gpu_media(directory, slug, limits)?;
    let refuse = |path: &Path, cause: GpuMediaError| MediaLoadError::GpuTexture {
        path: path.to_path_buf(),
        cause: Box::new(cause),
    };
    let master = composed_master(&identity.master_sha256, &companion.master_sha256);
    if master != key.1 {
        return Err(refuse(
            &companion.path,
            GpuMediaError::StaleMaster {
                file: master,
                record: key.1.clone(),
            },
        ));
    }
    check_companion(&identity, &companion, layer_cap(limits))
        .map_err(|cause| refuse(&companion.path, cause))?;
    let path = companion.path.clone();
    let own = identity.read_levels()?;
    let other = companion.read_levels()?;
    compose_companion(own, other).map_err(|cause| refuse(&path, cause))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cap is the device's limit, never above the bake's 256 layers.
    #[test]
    fn the_layer_cap_is_the_device_limit_below_the_bake_cap() {
        let limits = |max_array_layers| {
            Some(TextureLimits {
                max_dimension_2d: 8192,
                max_array_layers,
            })
        };
        assert_eq!(layer_cap(None), MAX_ATLAS_FRAMES);
        assert_eq!(layer_cap(limits(2048)), MAX_ATLAS_FRAMES);
        assert_eq!(layer_cap(limits(128)), 128);
    }

    /// The composed key names both masters, identity first.
    #[test]
    fn the_composed_master_names_both_masters_in_order() {
        assert_eq!(composed_master("aa", "bb"), "aa+bb");
        assert_ne!(composed_master("aa", "bb"), composed_master("bb", "aa"));
    }
}
