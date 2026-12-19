//! `verify-media`: checks the media an atlas's provenance names in the media repository (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.5 (2)).
//!
//! # Responsibility
//! For every atlas whose record carries a `media` reference, the committed PNG and manifest
//! must hash as recorded. For every state of such an atlas whose record carries a `media` reference
//! ([`crate::provenance::MediaReference`]), [`verify_media`] reads the clip and the plate set
//! from a checkout of the pinned commit (`<checkouts>/<commit>/`) and checks:
//! - the clip's SHA-256 equals the record's `clip_sha256`;
//! - the SHA-256 of the plate set's `plates.ron` equals `plates_record_sha256`;
//! - the set passes P-1 (integrity, `plates_sha256`) and P-2 (identity) with the code
//!   `plates verify` and the bake run ([`crate::plates::verify_plate_set`]), and is the set
//!   the matte names;
//! - the clip's canonical decode equals the record's `decode.decoded_sha256` (S-1, which the
//!   test suite cannot run for clips that are not in the bundle).
//!
//! A reframed mode atlas whose record names its start picture in the repository
//! (`bake.reframe.picture`, plan `2026-12-17-mode-handin-v2.md`, D-7) must also have that
//! picture hash as `picture_sha256` at the commit its slices name.
//!
//! With a re-bake ([`RebakeCheck`]) it also re-bakes each such atlas through
//! [`rebake_from_provenance`] into a temporary directory and requires the PNG and the manifest
//! to equal the recorded `atlas_sha256` and `manifest_sha256` byte for byte.
//!
//! The master part (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, Amendment 2 §A2.6,
//! WP-M1): an atlas whose record cites its PNG master (`master`, [`MasterReference`]) is
//! selected too, even without media slices. Its master is read from
//! `<checkouts>/<master.commit>/<master.path>` (never from the textures directory) and must
//! hash as `atlas_sha256`; with a [`GpuCheck`] its pixels are decoded against the manifest and
//! the committed `<atlas>.ktx2` is checked against it (`encode-gpu --check`), and with
//! [`GpuCheck::exact`] re-encoded from it byte for byte (`encode-gpu --check --exact`).
//!
//! # How it fits
//! The `verify-media` command of the baker binary calls it; the `media-verify` CI job
//! (`tools/media_verify/run`) makes the sparse checkouts from the URL of
//! `assets/media/media_repository.ron` first, using [`referenced_paths`] to know which paths
//! each commit needs. `cargo gate` never runs it: it needs the network and, with the re-bake,
//! CPU hours (§A7.5 (3)).
//!
//! # Invariants
//! - Nothing under `assets/` is written; a re-bake writes only into its temporary directory.
//! - Nothing is skipped: a missing checkout, path or file is a failure of the atlas, never a
//!   pass.
//! - The baker never runs git here; the checkouts are made by the caller.

use crate::canonical_decode::verify_decoded;
use crate::gpu_texture::{
    check_atlas, encode_atlas_bytes_match, identity_members, EncodeOptions, GpuFormatPolicy,
};
use crate::masters::{AtlasStore, MasterCheckout, MasterReference};
use crate::matte::StateMatte;
use crate::plates::record::PLATE_RECORD_FILE;
use crate::plates::verify_plate_set;
use crate::prompts::MediaStyle;
use crate::provenance::{
    file_sha256, resolve, MediaProvenance, MediaReference, ProvenanceError, StateProvenance,
};
use crate::rebake::{
    rebake_budget, rebake_from_provenance, seams_for, slices, MediaCheckouts, RebakeAlpha,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Failures to run the verification itself (as opposed to an atlas that fails it).
#[derive(Debug, thiserror::Error)]
pub enum MediaVerifyError {
    /// The textures directory could not be listed.
    #[error("cannot read '{path}': {source}")]
    Io {
        /// The directory.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A provenance record could not be read.
    #[error(transparent)]
    Provenance(#[from] ProvenanceError),
    /// An atlas asked for by name has no record, or its record names no media.
    #[error("no provenance record with media in '{dir}' for {names:?}")]
    AtlasesNotFound {
        /// The textures directory.
        dir: PathBuf,
        /// The names not found.
        names: Vec<String>,
    },
    /// The temporary directory of a re-bake could not be made.
    #[error("cannot make a temporary directory for the re-bake: {0}")]
    Scratch(#[source] std::io::Error),
}

/// The re-bake of [`verify_media`]: the style whose seams and alpha the bakes used, and the
/// bundle's `videos` directory for any slice of the atlas that names no media.
#[derive(Debug, Clone, Copy)]
pub struct RebakeCheck<'a> {
    /// `media_style.ron`.
    pub style: &'a MediaStyle,
    /// The bundle's `videos` directory.
    pub videos_dir: &'a Path,
}

/// The GPU-file part of [`verify_media`] for an atlas that cites its master.
#[derive(Debug, Clone, Copy)]
pub struct GpuCheck<'a> {
    /// `media_style.ron`'s `gpu_format`.
    pub policy: &'a GpuFormatPolicy,
    /// The encode options of `encode-gpu` (the style's frame budget, the worker threads).
    pub options: EncodeOptions,
    /// Also re-encode from the master and compare bytes (`encode-gpu --check --exact`).
    pub exact: bool,
}

/// What [`verify_media`] checks.
#[derive(Debug, Clone, Copy)]
pub struct MediaVerifyRequest<'a> {
    /// The directory of the atlases and their `<atlas>.provenance.ron` records.
    pub textures_dir: &'a Path,
    /// `<checkouts>/<commit>/` is a checkout of each pinned media commit.
    pub checkouts: &'a Path,
    /// FFmpeg, for the decodes.
    pub ffmpeg: &'a Path,
    /// The re-bake, if asked for.
    pub rebake: Option<RebakeCheck<'a>>,
    /// The GPU-file check of each atlas that cites its master, if asked for.
    pub gpu: Option<GpuCheck<'a>>,
}

/// The verdict on one atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasVerdict {
    /// The atlas name.
    pub name: String,
    /// How many of its slices name media.
    pub slices: usize,
    /// Whether it was re-baked.
    pub rebaked: bool,
    /// The master it cites, checked in its media commit.
    pub master: Option<MasterReference>,
    /// Every failure, `<slice>: <what>`; empty when it passed.
    pub failures: Vec<String>,
}

/// Every provenance record in `textures_dir` whose atlas has at least one slice with a `media`
/// reference or cites its master, and is not an interim placeholder's (whose donor's record is
/// checked instead), sorted by name; only the `wanted` names when it is not empty.
///
/// # Errors
/// [`MediaVerifyError::Io`] or a record that does not load;
/// [`MediaVerifyError::AtlasesNotFound`] for a wanted name without such a record.
pub fn media_records(
    textures_dir: &Path,
    wanted: &[String],
) -> Result<Vec<MediaProvenance>, MediaVerifyError> {
    let io = |source| MediaVerifyError::Io {
        path: textures_dir.to_path_buf(),
        source,
    };
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(textures_dir).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let is_record = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".provenance.ron"));
        if is_record {
            paths.push(path);
        }
    }
    paths.sort();
    let mut records = Vec::new();
    for path in paths {
        let record = MediaProvenance::load(&path)?;
        let named = wanted.is_empty() || wanted.contains(&record.name);
        // An interim placeholder's slices are its donor's (plan `2026-12-15-swarm-playable.md`
        // D-3): its donor's record is checked, and re-baking them under the placeholder's name
        // would compare the wrong manifest.
        if named && record.placeholder.is_none() && (has_media(&record) || record.master.is_some())
        {
            records.push(record);
        }
    }
    records.sort_by(|left, right| left.name.cmp(&right.name));
    let found: BTreeSet<&str> = records.iter().map(|record| record.name.as_str()).collect();
    let missing: Vec<String> = wanted
        .iter()
        .filter(|name| !found.contains(name.as_str()))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(MediaVerifyError::AtlasesNotFound {
            dir: textures_dir.to_path_buf(),
            names: missing,
        });
    }
    Ok(records)
}

/// Whether any slice of `record` names its media.
fn has_media(record: &MediaProvenance) -> bool {
    slices(record)
        .iter()
        .any(|(_, slice)| slice.media.is_some())
}

/// Every `(commit, path)` the `records` name in the media repository: each clip, each plate
/// set's directory, a reframed mode's start picture, as recorded, and the cited master of each record and of every other atlas
/// of its identity in `textures_dir` (a GPU encode reads the whole identity). A sparse checkout
/// of these paths is all [`verify_media`] reads.
///
/// # Errors
/// [`MediaVerifyError::Io`] when the directory cannot be listed, or a companion's record does
/// not load.
pub fn referenced_paths(
    records: &[MediaProvenance],
    textures_dir: &Path,
) -> Result<BTreeSet<(String, String)>, MediaVerifyError> {
    let mut paths = media_paths_of(records);
    for record in records.iter().filter(|record| record.master.is_some()) {
        let members =
            identity_members(textures_dir, &record.name).map_err(|error| MediaVerifyError::Io {
                path: textures_dir.to_path_buf(),
                source: std::io::Error::other(error.to_string()),
            })?;
        for member in members {
            let path = textures_dir.join(format!("{member}.provenance.ron"));
            if !path.is_file() {
                continue;
            }
            if let Some(master) = MediaProvenance::load(&path)?.master {
                paths.insert((master.commit, master.path));
            }
        }
    }
    Ok(paths)
}

/// The clips, plate sets and reframed mode start pictures of `records` (a picture at every
/// commit its atlas's slices name; plan `2026-12-17-mode-handin-v2.md`, D-7).
fn media_paths_of(records: &[MediaProvenance]) -> BTreeSet<(String, String)> {
    let mut paths = BTreeSet::new();
    for record in records {
        let picture = record
            .bake
            .reframe
            .as_ref()
            .and_then(|reframe| reframe.picture.clone());
        for media in slices(record)
            .into_iter()
            .filter_map(|(_, slice)| slice.media.as_ref())
        {
            for path in std::iter::once(media.clip.clone())
                .chain(media.plates.clone())
                .chain(picture.clone())
            {
                paths.insert((media.commit.clone(), path));
            }
        }
    }
    paths
}

/// The commits the slices of `record` name in their `media`, sorted and without repeats.
fn media_commits(record: &MediaProvenance) -> BTreeSet<&str> {
    slices(record)
        .into_iter()
        .filter_map(|(_, slice)| slice.media.as_ref().map(|media| media.commit.as_str()))
        .collect()
}

/// The reframed start picture `record` names in the media repository hashes as recorded at
/// every commit its slices name (plan `2026-12-17-mode-handin-v2.md`, D-7); `Ok` for a record
/// that names none. `Err` names the first commit where it is missing or differs.
fn check_reframe_picture(record: &MediaProvenance, checkouts: &Path) -> Result<(), String> {
    let Some(reframe) = &record.bake.reframe else {
        return Ok(());
    };
    let Some(picture) = &reframe.picture else {
        return Ok(());
    };
    for commit in media_commits(record) {
        let path = resolve(checkouts, commit)
            .filter(|root| root.is_dir())
            .ok_or_else(|| {
                format!(
                    "commit '{commit}' is not checked out under '{}'",
                    checkouts.display()
                )
            })
            .and_then(|root| {
                resolve(&root, picture).ok_or_else(|| {
                    format!("'{picture}' is not a relative path of normal components")
                })
            })?;
        let actual = file_sha256(&path).map_err(|error| error.to_string())?;
        if actual != reframe.picture_sha256 {
            return Err(format!(
                "the reframed start picture '{picture}' hashes {actual} at commit {commit}, the record says {}",
                reframe.picture_sha256
            ));
        }
    }
    Ok(())
}

/// Checks every atlas of `records` against the media checkouts as the module docs say, and
/// re-bakes it when `request.rebake` asks; one verdict per atlas, in the order of `records`.
///
/// # Errors
/// [`MediaVerifyError::Scratch`] when a re-bake's temporary directory cannot be made. Every
/// failure of an atlas is in its verdict instead.
pub fn verify_media(
    records: &[MediaProvenance],
    request: &MediaVerifyRequest<'_>,
) -> Result<Vec<AtlasVerdict>, MediaVerifyError> {
    let mut verdicts = Vec::with_capacity(records.len());
    for record in records {
        let mut failures = Vec::new();
        if let Err(message) = check_files(record, request) {
            failures.push(message);
        }
        if let Err(message) = check_reframe_picture(record, request.checkouts) {
            failures.push(format!("reframe: {message}"));
        }
        let mut count = 0;
        for (slot, slice) in slices(record) {
            let Some(media) = &slice.media else {
                continue;
            };
            count += 1;
            if let Err(message) = check_slice(slice, media, request) {
                failures.push(format!("{slot}: {message}"));
            }
        }
        if record.master.is_some() {
            failures.extend(check_master(record, request));
        }
        let rebaked = match request.rebake {
            Some(check) if has_media(record) => {
                if let Err(message) = check_rebake(record, check, request.checkouts)? {
                    failures.push(message);
                }
                true
            }
            _ => false,
        };
        verdicts.push(AtlasVerdict {
            name: record.name.clone(),
            slices: count,
            rebaked,
            master: record.master.clone(),
            failures,
        });
    }
    Ok(verdicts)
}

/// The checks of one slice; `Err` names the first that fails.
fn check_slice(
    slice: &StateProvenance,
    media: &MediaReference,
    request: &MediaVerifyRequest<'_>,
) -> Result<(), String> {
    let root = resolve(request.checkouts, &media.commit)
        .filter(|root| root.is_dir())
        .ok_or_else(|| {
            format!(
                "commit '{}' is not checked out under '{}'",
                media.commit,
                request.checkouts.display()
            )
        })?;
    let at = |relative: &str| {
        resolve(&root, relative)
            .ok_or_else(|| format!("'{relative}' is not a relative path of normal components"))
    };
    let clip = at(&media.clip)?;
    let actual = file_sha256(&clip).map_err(|error| error.to_string())?;
    if actual != slice.clip_sha256 {
        return Err(format!(
            "clip '{}' hashes {actual}, the record says {}",
            media.clip, slice.clip_sha256
        ));
    }
    let decoded = match (&media.plates, &slice.matte) {
        (Some(dir), Some(StateMatte::Plates { plates_sha256, .. })) => {
            let dir = at(dir)?;
            check_plates_record(&dir, media)?;
            let (plates, decode) = verify_plate_set(request.ffmpeg, &clip, &dir, &media.clip)
                .map_err(|error| error.to_string())?;
            if plates.record.plates_sha256 != *plates_sha256 {
                return Err(format!(
                    "the plate set's plates_sha256 {} is not the matte's {plates_sha256}",
                    plates.record.plates_sha256
                ));
            }
            Some(decode.decoded_sha256)
        }
        (None, Some(StateMatte::Plates { .. })) => {
            return Err("the state was baked from plates, but its media names none".into())
        }
        (Some(_), _) => return Err("its media names plates, but the state is not plated".into()),
        (None, _) => None,
    };
    let recorded = slice
        .decode
        .as_ref()
        .ok_or_else(|| "the record holds no canonical decode to check (S-1)".to_string())?;
    match decoded {
        Some(decoded) if decoded == recorded.decoded_sha256 => Ok(()),
        Some(decoded) => Err(format!(
            "S-1: the canonical decode hashes {decoded}, the record says {}",
            recorded.decoded_sha256
        )),
        None => verify_decoded(request.ffmpeg, &clip, recorded).map_err(|e| e.to_string()),
    }
}

/// The SHA-256 of `<dir>/plates.ron` equals the reference's `plates_record_sha256`.
fn check_plates_record(dir: &Path, media: &MediaReference) -> Result<(), String> {
    let actual = file_sha256(&dir.join(PLATE_RECORD_FILE)).map_err(|error| error.to_string())?;
    match &media.plates_record_sha256 {
        Some(recorded) if *recorded == actual => Ok(()),
        recorded => Err(format!(
            "{PLATE_RECORD_FILE} hashes {actual}, the record says {recorded:?}"
        )),
    }
}

/// Re-bakes `record` from the checkouts into a temporary directory; the inner `Err` names a
/// re-bake that failed or whose PNG or manifest differs from the record.
///
/// # Errors
/// [`MediaVerifyError::Scratch`] when the temporary directory cannot be made.
fn check_rebake(
    record: &MediaProvenance,
    check: RebakeCheck<'_>,
    checkouts: &Path,
) -> Result<Result<(), String>, MediaVerifyError> {
    let scratch = tempfile::tempdir().map_err(MediaVerifyError::Scratch)?;
    let alpha = RebakeAlpha {
        matte: &check.style.matte,
        plates: &check.style.plates,
        plates_store: None,
        media: Some(MediaCheckouts::PerCommit(checkouts)),
    };
    let seams = seams_for(check.style, record);
    let budget = rebake_budget(&check.style.frame_budget, record, None);
    let rebaked = match rebake_from_provenance(
        record,
        check.videos_dir,
        scratch.path(),
        (&seams, budget),
        alpha,
    ) {
        Ok(rebaked) => rebaked,
        Err(error) => return Ok(Err(format!("the re-bake failed: {error}"))),
    };
    let mut differs = Vec::new();
    if rebaked.atlas_sha256 != record.atlas_sha256 {
        differs.push(format!(
            "the atlas PNG hashes {}, the record says {}",
            rebaked.atlas_sha256, record.atlas_sha256
        ));
    }
    if rebaked.manifest_sha256 != record.manifest_sha256 {
        differs.push(format!(
            "the manifest hashes {}, the record says {}",
            rebaked.manifest_sha256, record.manifest_sha256
        ));
    }
    Ok(if differs.is_empty() {
        Ok(())
    } else {
        Err(format!("re-bake: {}", differs.join("; ")))
    })
}

/// The committed manifest of `record` hashes as recorded, and so does its atlas PNG: the cited
/// master in its media commit for a record with `master` (and a PNG still beside the record,
/// if any), else `<atlas>.png` of the textures directory. So a re-bake equal to the record is
/// equal to the shipped files.
fn check_files(record: &MediaProvenance, request: &MediaVerifyRequest<'_>) -> Result<(), String> {
    let textures_dir = request.textures_dir;
    let png = textures_dir.join(format!("{}.png", record.name));
    let manifest = textures_dir.join(format!("{}.flipbook.ron", record.name));
    let mut files = vec![(manifest, &record.manifest_sha256)];
    if record.master.is_some() {
        cited_store(request)
            .master_png(&record.name)
            .map_err(|error| error.to_string())?;
        if png.is_file() {
            files.push((png, &record.atlas_sha256));
        }
    } else {
        files.push((png, &record.atlas_sha256));
    }
    for (path, recorded) in files {
        let actual = file_sha256(&path).map_err(|error| error.to_string())?;
        if actual != *recorded {
            return Err(format!(
                "'{}' hashes {actual}, the record says {recorded}",
                path.display()
            ));
        }
    }
    Ok(())
}

/// The store that reads every cited master from its commit's checkout.
fn cited_store<'a>(request: &MediaVerifyRequest<'a>) -> AtlasStore<'a> {
    AtlasStore {
        textures: request.textures_dir,
        checkout: Some(MasterCheckout::PerCommit(request.checkouts)),
    }
}

/// The GPU-file checks of a record that cites its master (see the module docs); one failure
/// line per check that fails.
fn check_master(record: &MediaProvenance, request: &MediaVerifyRequest<'_>) -> Vec<String> {
    let Some(gpu) = request.gpu else {
        return Vec::new();
    };
    let store = cited_store(request);
    let mut failures = Vec::new();
    if let Err(error) = check_atlas(store, &record.name, gpu.policy, false) {
        failures.push(format!("encode-gpu --check: {error}"));
    }
    if gpu.exact {
        match encode_atlas_bytes_match(store, &record.name, gpu.options, gpu.policy) {
            Ok(true) => {}
            Ok(false) => failures.push(
                "encode-gpu --check --exact: a fresh encode of the master differs from the KTX2"
                    .into(),
            ),
            Err(error) => failures.push(format!("encode-gpu --check --exact: {error}")),
        }
    }
    failures
}
