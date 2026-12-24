//! Temporary assets roots in which one unit's media is a test fixture.
//!
//! # Responsibility
//! Some client tests were written against the legacy slate atlases, which every unit once had:
//! opaque frames that filled the bubble, and a manifest whose Constructing slice aliased the
//! Idle frames. The grey matting hand-ins (plan `2026-12-09-grey-backdrop-ml-matting`, WP-H4a to
//! WP-H4d) replaced the last of them with see-through g3 atlases that publish only the states the
//! catalog publishes, so no shipped unit atlas is opaque and no unit sphere has Constructing
//! media. This module builds the root such a test boots from: the shipped root, linked entry by
//! entry, but for one unit's atlas or manifest, which is derived from its real one:
//! - [`root_with_opaque_atlas`]: the real frames flattened onto an opaque slate, for the GPU tests
//!   that measure the pixels a filled bubble changes (`stance_gpu_tests.rs`,
//!   `cliff_contact_gpu_tests.rs`);
//! - [`root_with_constructing_alias`]: the real manifest with a Constructing slice over the Idle
//!   frames, for `lab_scene_tests.rs`' construction slider on a sphere;
//! - [`root_with_damaged_idle`]: the real manifests of several units with a damaged Idle slice
//!   over the frames of another of their slices (plan `2026-12-16-damaged-media-state.md`, WP3),
//!   for the damaged-look switch of `battle_flipbook_tests.rs` and `lab_scene_tests.rs`; no
//!   shipped identity has a damaged clip yet.
//!
//! # Invariants
//! - A fixture is a temporary test fixture (charter §1.2): it lives only in the returned
//!   temporary directory, never under `assets/`, and is removed with it.
//! - Every other file is a symbolic link to the shipped one, so the client loads the shipped
//!   catalog, scenarios, shaders and media through the production runtime path.
//! - A fixture keeps the unit's real frames and frame size, read on admission's path
//!   (`shipped_atlas.rs`): the GPU file's level 0 decoded when one ships (plan
//!   `2026-12-16-flipbook-media-memory.md`, WP-M2), else the PNG master; the shipped PNG is never
//!   opened directly. An opaque fixture is written as a PNG strip with no GPU file and no
//!   provenance record, as the legacy slate atlases had none; the client presents media by its
//!   manifest.
//! - Unix only: the mirror is made of symbolic links.

#![allow(clippy::expect_used)]

use std::path::Path;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "shipped_atlas.rs"]
mod shipped_atlas;

use asset_baker::manifest::{AtlasAlpha, FlipbookAtlasMeta};
use asset_baker::prompts::MAX_ATLAS_STRIP_HEIGHT;
use sim_types::AnimState;

/// The slate an opaque fixture atlas is flattened onto, in sRGB: the dark studio backdrop of the
/// legacy Veo atlases these tests were written against (`brood_mite`'s measured letterbox bar,
/// main `1429c811`).
pub const SLATE_SRGB: [u8; 3] = [40, 42, 61];

/// The shipped root's files of `slug`: its PNG master, its manifest, its provenance record and
/// its GPU file.
fn media_files(slug: &str) -> [String; 4] {
    [
        format!("{slug}.png"),
        format!("{slug}.flipbook.ron"),
        format!("{slug}.provenance.ron"),
        format!("{slug}.ktx2"),
    ]
}

/// A temporary root linking every entry of `shipped` and every file of its `textures/` but the
/// media files of `slug` ([`media_files`]), which the caller writes.
#[cfg(unix)]
fn mirror_without(shipped: &Path, slug: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary root");
    for entry in std::fs::read_dir(shipped).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "textures" {
            std::os::unix::fs::symlink(entry.path(), directory.path().join(entry.file_name()))
                .expect("link to a shipped entry");
        }
    }
    let textures = directory.path().join("textures");
    std::fs::create_dir(&textures).expect("temporary textures directory");
    let skipped = media_files(slug);
    for entry in std::fs::read_dir(shipped.join("textures")).expect("shipped textures") {
        let entry = entry.expect("shipped texture");
        let name = entry.file_name();
        if !skipped.iter().any(|file| name == file.as_str()) {
            std::os::unix::fs::symlink(entry.path(), textures.join(&name))
                .expect("link to a shipped texture");
        }
    }
    directory
}

/// The shipped manifest of `slug`.
fn shipped_manifest(shipped: &Path, slug: &str) -> FlipbookAtlasMeta {
    ron::from_str(
        &std::fs::read_to_string(shipped.join("textures").join(&media_files(slug)[1]))
            .expect("the unit's shipped manifest"),
    )
    .expect("the unit's manifest parses")
}

/// Writes `meta` as `slug`'s manifest under `root`.
fn write_manifest(root: &Path, slug: &str, meta: &FlipbookAtlasMeta) {
    std::fs::write(
        root.join("textures").join(&media_files(slug)[1]),
        ron::ser::to_string_pretty(meta, ron::ser::PrettyConfig::default())
            .expect("the fixture manifest serializes"),
    )
    .expect("the fixture manifest is written");
}

/// Links `slug`'s shipped atlas into `root`: its GPU file and provenance record when one ships,
/// else its PNG master (the files admission reads, but the manifest).
#[cfg(unix)]
fn link_atlas(shipped: &Path, root: &Path, slug: &str) {
    let textures = shipped.join("textures");
    let manifest = &media_files(slug)[1];
    for file in shipped_atlas::files(&textures, slug).expect("the unit's atlas files") {
        if &file != manifest {
            std::os::unix::fs::symlink(textures.join(&file), root.join("textures").join(&file))
                .expect("link to the unit's shipped atlas");
        }
    }
}

/// `meta` with at most as many frames per action as let the whole atlas be one PNG strip a
/// device accepts ([`MAX_ATLAS_STRIP_HEIGHT`]; a GPU file has no such limit), and the atlas
/// frames kept, in strip order. Play times stay, so the actions last as long as shipped.
///
/// # Panics
/// If `meta` has slices other than actions, which no shipped default atlas has.
fn thinned_to_a_strip(meta: &FlipbookAtlasMeta) -> (FlipbookAtlasMeta, Vec<u32>) {
    assert!(meta.damaged.is_empty() && meta.morphs.is_empty());
    let actions = u32::try_from(meta.actions.len()).expect("a few actions");
    let budget = MAX_ATLAS_STRIP_HEIGHT / meta.frame_height / actions;
    let mut thinned = meta.clone();
    let mut kept = Vec::new();
    for slice in thinned.actions.values_mut() {
        let (first, count) = (slice.start_frame, slice.frame_count);
        slice.start_frame = u32::try_from(kept.len()).expect("a strip's frame count");
        slice.frame_count = count.min(budget);
        let frames = slice.frame_count;
        kept.extend((0..frames).map(|frame| first + frame * count / frames));
    }
    thinned.total_frames = u32::try_from(kept.len()).expect("a strip's frame count");
    (thinned, kept)
}

/// A temporary assets root mirroring `shipped`, in which the atlas of unit `slug` is opaque: its
/// real frames composited (straight alpha, in sRGB) over [`SLATE_SRGB`], with its manifest
/// declaring opaque alpha and no provenance record. An atlas whose frames do not fit one PNG
/// strip keeps evenly spaced ones of each action ([`thinned_to_a_strip`]). The directory must outlive every process
/// booted from it.
///
/// # Panics
/// If the shipped root or the unit's atlas cannot be read, or the temporary root not written.
#[cfg(unix)]
pub fn root_with_opaque_atlas(shipped: &Path, slug: &str) -> tempfile::TempDir {
    let directory = mirror_without(shipped, slug);
    let atlas_file = &media_files(slug)[0];
    let shipped_atlas = shipped_atlas::ShippedAtlas::load(&shipped.join("textures"), slug)
        .expect("the unit's shipped atlas");
    let (meta, kept) = thinned_to_a_strip(shipped_atlas.metadata());
    let mut strip = Vec::new();
    for layer in &kept {
        strip.extend(
            shipped_atlas
                .frame(*layer)
                .expect("the unit's shipped frame")
                .into_raw(),
        );
    }
    let mut atlas = image::RgbaImage::from_raw(
        meta.frame_width,
        meta.frame_height * meta.total_frames,
        strip,
    )
    .expect("invariant: the strip holds every frame of the manifest's size");
    for pixel in atlas.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for (channel, slate) in SLATE_SRGB.iter().enumerate() {
            let mixed =
                (u32::from(pixel[channel]) * alpha + u32::from(*slate) * (255 - alpha) + 127) / 255;
            pixel[channel] = u8::try_from(mixed).expect("invariant: a mix of two bytes is a byte");
        }
        pixel[3] = u8::MAX;
    }
    atlas
        .save(directory.path().join("textures").join(atlas_file))
        .expect("the fixture atlas is written");
    write_manifest(
        directory.path(),
        slug,
        &FlipbookAtlasMeta {
            alpha: AtlasAlpha::Opaque,
            ..meta
        },
    );
    directory
}

/// A temporary assets root mirroring `shipped`, in which the manifest of unit `slug` also has a
/// Constructing slice: its Idle slice, held on its last frame, as the legacy slate manifests had.
/// The atlas is the shipped one; the provenance record is left out, unless the atlas is a GPU
/// file, which is admitted by the master its record names. The directory must outlive
/// every app booted from it.
///
/// # Panics
/// If the shipped root or the unit's manifest cannot be read, the manifest has no Idle slice, or
/// the temporary root cannot be written.
#[cfg(unix)]
pub fn root_with_constructing_alias(shipped: &Path, slug: &str) -> tempfile::TempDir {
    let directory = mirror_without(shipped, slug);
    link_atlas(shipped, directory.path(), slug);
    let mut meta = shipped_manifest(shipped, slug);
    let mut constructing = meta
        .actions
        .get(&AnimState::Idle)
        .copied()
        .expect("the unit's manifest has an Idle slice");
    constructing.looping = false;
    constructing.hold_last_frame = true;
    meta.actions.insert(AnimState::Constructing, constructing);
    write_manifest(directory.path(), slug, &meta);
    directory
}

/// A temporary assets root mirroring `shipped`, in which the manifest of each unit of `slugs`
/// also has a damaged Idle slice (plan `2026-12-16-damaged-media-state.md`, D-1): a copy of its
/// `from` slice, so the damaged clip shows layers the undamaged Idle never shows. The atlases
/// are the shipped ones; the edited units' provenance records are left out. The directory must
/// outlive every app booted from it.
///
/// # Panics
/// If the shipped root or a manifest cannot be read, a unit's manifest has no `from` slice, or
/// the temporary root cannot be written.
#[cfg(unix)]
pub fn root_with_damaged_idle(
    shipped: &Path,
    slugs: &[&str],
    from: AnimState,
) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary root");
    for entry in std::fs::read_dir(shipped).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "textures" {
            std::os::unix::fs::symlink(entry.path(), directory.path().join(entry.file_name()))
                .expect("link to a shipped entry");
        }
    }
    let textures = directory.path().join("textures");
    std::fs::create_dir(&textures).expect("temporary textures directory");
    let edited: Vec<[String; 4]> = slugs.iter().map(|slug| media_files(slug)).collect();
    for entry in std::fs::read_dir(shipped.join("textures")).expect("shipped textures") {
        let entry = entry.expect("shipped texture");
        let name = entry.file_name();
        let skipped = edited
            .iter()
            .any(|files| files[1..].iter().any(|file| name == file.as_str()));
        if !skipped {
            std::os::unix::fs::symlink(entry.path(), textures.join(&name))
                .expect("link to a shipped texture");
        }
    }
    for slug in slugs {
        let mut meta = shipped_manifest(shipped, slug);
        let slice = meta
            .actions
            .get(&from)
            .copied()
            .expect("the unit's manifest has the slice its damaged Idle copies");
        meta.damaged.insert(AnimState::Idle, slice);
        write_manifest(directory.path(), slug, &meta);
    }
    directory
}
