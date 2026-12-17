//! Re-baking an atlas from its provenance record, and deciding whether it needs one (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, §7 step (b), §8 and D-10).
//!
//! # Responsibility
//! - [`rebake_from_provenance`] bakes an atlas again from the clips, slice order, origins,
//!   frame size, rate, framing and reframe record its record names, with the seam repairs and
//!   the matte spec given now, and writes a new record (taken from the reviewed branch's
//!   `rebake-provenance`, `8cec6eca`, and extended).
//! - [`seams_for`] derives an atlas's seam repairs from `media_style.ron` as the bakes do, and
//!   [`slices`] lists its slices in atlas order; `matte_check` decodes keyed states with both.
//! - [`rebake_reasons`] lists why an atlas must be re-baked: a clip's bytes, its matte (the
//!   spec hash, which includes the matte algorithm's version), the frame budget (only when
//!   `rebake --frames` asks for another one, [`rebake_budget`]), or a seam repair changed. An empty list means the same inputs, so `rebake --changed-only` leaves the
//!   atlas alone and its bytes stay (policy 2 of §8).
//!
//! # How it fits
//! The `rebake` command of the baker binary loads every `*.provenance.ron`, derives each
//! atlas's seam repairs from `media_style.ron` as the bakes do, and calls these functions.
//!
//! - A plated state (plan `2026-12-09-grey-backdrop-ml-matting.md`) is re-baked from its plate
//!   set in the content-addressed store `<store>/<clip stem>/<plate-set id>/` ([`RebakeAlpha`]);
//!   its matte has changed when the `plates` parameters' hash differs from the recorded one.
//! - A slice whose record names its media (plan Amendment 7 §A7.4) is re-baked from the media
//!   repository checkout [`MediaCheckouts`] gives: its clip and plate set are read at their
//!   recorded paths there, not from the videos directory or the plate store.
//!
//! - A damaged slice (plan `2026-12-16-damaged-media-state.md`, D-1) is one more slice of the
//!   record: [`slices`] lists it, it is re-baked like a state, and its seam repair is its base
//!   state's.
//!
//! # Invariants
//! - A re-bake keeps what the record says about the clips and never invents an origin.
//! - Nothing is written for an atlas whose re-bake fails (a refused clip keeps its old atlas).

use crate::error::BakerError;
use crate::ffmpeg_importer::{FrameSpec, PlatesInputs};
use crate::frame_budget::AtlasFrameBudget;
use crate::loop_metrics::SeamRepair;
use crate::manifest::{SliceKey, DAMAGED_COMPANION_SUFFIX};
use crate::matte::{ClipMatte, MatteSpec, StateMatte};
use crate::mode_media::{ModeAtlasId, MODE_ATLAS_SEPARATOR};
use crate::plates::PlatesSpec;
use crate::prompts::MediaStyle;
use crate::provenance::{
    bake_named_slices, canonical, file_name_inside, file_sha256, resolve, MediaProvenance,
    MediaReference, MediaSource, ProvenanceError, SliceClip, StateProvenance,
};
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a re-bake keys or unmixes with, and where it finds the media: matte v4's spec, the
/// `plates` spec, the store of plate sets a plated state is re-baked from, and the media
/// repository checkouts a slice with a `media` reference is re-baked from.
#[derive(Debug, Clone, Copy)]
pub struct RebakeAlpha<'a> {
    /// The `matte` block of `media_style.ron`.
    pub matte: &'a MatteSpec,
    /// The `plates` block of `media_style.ron`.
    pub plates: &'a PlatesSpec,
    /// The plate-set store; `None` refuses an atlas with a plated state that names no media.
    pub plates_store: Option<&'a Path>,
    /// The media checkouts; `None` refuses an atlas with a slice that names its media.
    pub media: Option<MediaCheckouts<'a>>,
}

/// Where a re-bake reads a slice whose record names its media (plan Amendment 7 §A7.4).
#[derive(Debug, Clone, Copy)]
pub enum MediaCheckouts<'a> {
    /// One checkout for every slice (`rebake --media-source ROOT=COMMIT`); the new record
    /// names this source's commit.
    Source(&'a MediaSource),
    /// `<dir>/<commit>/` holds a checkout of each recorded commit (`verify-media`); the new
    /// record keeps each slice's recorded reference.
    PerCommit(&'a Path),
}

/// A slice's clip and plate set read from the media repository, and the reference the new
/// record names.
struct MediaInputs {
    /// The clip.
    clip: PathBuf,
    /// The plate-set directory, for a plated slice.
    plates: Option<PathBuf>,
    /// The reference to record.
    reference: MediaReference,
}

/// Where `record`, the `slot` slice of atlas `name`, is in `checkouts`; `None` for a record
/// that names no media.
///
/// # Errors
/// [`ProvenanceError::MediaSourceRequired`] without checkouts;
/// [`ProvenanceError::MediaPathOutside`] for a recorded path or commit that is not a relative
/// path of normal components; the errors of [`MediaSource::reference`].
fn media_inputs(
    name: &str,
    slot: SliceKey,
    record: &StateProvenance,
    checkouts: Option<MediaCheckouts<'_>>,
) -> Result<Option<MediaInputs>, ProvenanceError> {
    let Some(reference) = &record.media else {
        return Ok(None);
    };
    let checkouts = checkouts.ok_or_else(|| ProvenanceError::MediaSourceRequired {
        name: name.to_string(),
        slot,
    })?;
    let root = match checkouts {
        MediaCheckouts::Source(source) => Some(source.root().to_path_buf()),
        MediaCheckouts::PerCommit(dir) => resolve(dir, &reference.commit),
    };
    let outside = |path: &str| ProvenanceError::MediaPathOutside {
        slot,
        path: PathBuf::from(path),
        root: root.clone().unwrap_or_default(),
    };
    let root = root.clone().ok_or_else(|| outside(&reference.commit))?;
    let clip = resolve(&root, &reference.clip).ok_or_else(|| outside(&reference.clip))?;
    let plates = match &reference.plates {
        Some(dir) => Some(resolve(&root, dir).ok_or_else(|| outside(dir))?),
        None => None,
    };
    let reference = match checkouts {
        MediaCheckouts::Source(source) => source.reference(slot, &clip, plates.as_deref())?,
        MediaCheckouts::PerCommit(_) => reference.clone(),
    };
    Ok(Some(MediaInputs {
        clip,
        plates,
        reference,
    }))
}

/// Why an atlas needs a re-bake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebakeReason {
    /// A clip's bytes differ from its recorded SHA-256, or the clip is gone.
    ClipChanged {
        /// The slice.
        slot: SliceKey,
        /// The clip's file name.
        clip: String,
    },
    /// The matte a clip would get now differs from the recorded one: another spec hash (which
    /// covers the matte algorithm's version), another treatment, or no matte recorded at all.
    MatteChanged {
        /// The slice.
        slot: SliceKey,
    },
    /// The frame budget per state differs from the recorded one.
    BudgetChanged {
        /// The recorded budget.
        recorded: u32,
        /// The budget now.
        now: u32,
    },
    /// A slice's seam repair (its base state's, for a damaged variant) differs from the
    /// recorded one.
    SeamChanged {
        /// The slice.
        slot: SliceKey,
    },
}

impl std::fmt::Display for RebakeReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ClipChanged { slot, clip } => write!(f, "{slot}: clip '{clip}' changed"),
            Self::MatteChanged { slot } => write!(f, "{slot}: matte changed"),
            Self::BudgetChanged { recorded, now } => {
                write!(f, "frame budget {recorded} is now {now}")
            }
            Self::SeamChanged { slot } => write!(f, "{slot}: seam repair changed"),
        }
    }
}

/// The frame budget a re-bake of `prior` uses: `style`'s atlas limit and trim margin with the
/// recorded frames per slice, so the atlas keeps its approved frame count, or `frames` per
/// slice when `rebake --frames` raises it (plan `2026-12-16-flipbook-media-memory.md`, §10).
/// Every other bake parameter still comes from the record.
#[must_use]
pub fn rebake_budget(
    style: &AtlasFrameBudget,
    prior: &MediaProvenance,
    frames: Option<u32>,
) -> AtlasFrameBudget {
    budget_for_record(style, prior.bake.max_frames_per_state, frames)
}

/// [`rebake_budget`] of a record whose bake kept `recorded` frames per slice.
fn budget_for_record(
    style: &AtlasFrameBudget,
    recorded: u32,
    frames: Option<u32>,
) -> AtlasFrameBudget {
    style.with_per_slice(frames.unwrap_or(recorded))
}

/// The seam repairs `media_style.ron` asks for each state of `prior`, as the bakes derive them:
/// the mode's `loops` for a mode atlas (`<slug>-<mode>`), the identity's `loops` otherwise. The
/// record alone cannot tell them (a scale lock under its threshold records 0 per mille). A
/// damaged variant uses its base state's repair (plan `2026-12-16-damaged-media-state.md`,
/// D-1), so the states of `damaged` are looked up too, and a damaged companion (`<slug>.damaged`)
/// takes its identity's overrides.
#[must_use]
pub fn seams_for(style: &MediaStyle, prior: &MediaProvenance) -> BTreeMap<AnimState, SeamRepair> {
    let mode = prior
        .name
        .split_once(MODE_ATLAS_SEPARATOR)
        .and_then(|(slug, stance)| style.modes.spec(ModeAtlasId { slug, stance }));
    // A damaged companion (`<slug>.damaged`) takes its identity's overrides.
    let identity = prior
        .name
        .strip_suffix(DAMAGED_COMPANION_SUFFIX)
        .unwrap_or(&prior.name);
    match mode {
        Some(spec) => spec
            .loops
            .iter()
            .filter_map(|(state, loop_spec)| Some((*state, loop_spec.seam?)))
            .collect(),
        None => prior
            .states
            .keys()
            .chain(prior.damaged.keys())
            .filter_map(|state| {
                let seam = style.loops.spec_for(identity, *state)?.seam?;
                Some((*state, seam))
            })
            .collect(),
    }
}

/// Every slice of `prior` with its record, in atlas order (by first frame).
#[must_use]
pub fn slices(prior: &MediaProvenance) -> Vec<(SliceKey, &StateProvenance)> {
    let mut ordered: Vec<(SliceKey, &StateProvenance)> = prior.slices().collect();
    ordered.sort_by_key(|(slot, record)| (record.start_frame, *slot));
    ordered
}

/// Whether the `recorded` matte of clip `clip` in atlas `atlas` is the one `matte` would give
/// it now, as far as that is known without baking: the treatment and, for a keyed clip, the
/// spec hash.
fn matte_matches(
    recorded: Option<&StateMatte>,
    atlas: &str,
    clip: &str,
    alpha: RebakeAlpha<'_>,
) -> bool {
    let stem = Path::new(clip)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let matte = alpha.matte;
    if let Some(StateMatte::Plates { params_sha256, .. }) = recorded {
        return *params_sha256 == alpha.plates.params_sha256();
    }
    match (matte.treatment(atlas, stem), recorded) {
        (ClipMatte::Key(key), Some(StateMatte::Keyed { spec_sha256, .. })) => {
            *spec_sha256 == matte.clip_sha256(&key)
        }
        (ClipMatte::Opaque, Some(StateMatte::Opaque { .. })) => true,
        _ => false,
    }
}

/// Whether `seam`, the repair asked for now, would repeat the recorded one. A record that says
/// whether the lock was asked (a plated state's) is compared with it; an older one is read from
/// its enlargement, which is 0 without a lock.
fn seam_matches(recorded: &StateProvenance, seam: Option<&SeamRepair>) -> bool {
    match (recorded.seam, seam) {
        (None, None) => true,
        (Some(record), Some(seam)) => {
            record.crossfade_frames == seam.crossfade_frames
                && match record.scale_lock {
                    Some(asked) => asked == seam.scale_lock,
                    None => seam.scale_lock || record.scale_permille == 0,
                }
        }
        _ => false,
    }
}

/// Why `prior` would bake differently now from the clips in `videos_dir` (or, for a slice that
/// names its media, in `alpha`'s media checkouts) with the seam repairs `seams` and the matte
/// spec `matte`; empty when its inputs are unchanged (D-10).
///
/// # Errors
/// [`ProvenanceError::Io`] when a present clip cannot be read; the errors of resolving a slice
/// in the media checkouts ([`ProvenanceError::MediaSourceRequired`],
/// [`ProvenanceError::MediaPathOutside`]).
pub fn rebake_reasons(
    prior: &MediaProvenance,
    videos_dir: &Path,
    (seams, budget): (&BTreeMap<AnimState, SeamRepair>, AtlasFrameBudget),
    alpha: RebakeAlpha<'_>,
) -> Result<Vec<RebakeReason>, ProvenanceError> {
    let mut reasons = Vec::new();
    let ordered = slices(prior);
    for (slot, record) in &ordered {
        let path = match media_inputs(&prior.name, *slot, record, alpha.media)? {
            Some(media) => media.clip,
            None => videos_dir.join(&record.clip),
        };
        let same_bytes = path.is_file() && file_sha256(&path)? == record.clip_sha256;
        if !same_bytes {
            reasons.push(RebakeReason::ClipChanged {
                slot: *slot,
                clip: record.clip.clone(),
            });
        }
        if !matte_matches(record.matte.as_ref(), &prior.name, &record.clip, alpha) {
            reasons.push(RebakeReason::MatteChanged { slot: *slot });
        }
        if let Some(state) = slot.base_state() {
            if !seam_matches(record, seams.get(&state)) {
                reasons.push(RebakeReason::SeamChanged { slot: *slot });
            }
        }
    }
    let now = u32::try_from(budget.frames_per_state(ordered.len())).unwrap_or(u32::MAX);
    if now != prior.bake.max_frames_per_state {
        reasons.push(RebakeReason::BudgetChanged {
            recorded: prior.bake.max_frames_per_state,
            now,
        });
    }
    Ok(reasons)
}

/// Re-bakes the atlas `prior` describes from its recorded clips inside `videos_dir` into
/// `output_dir`, keeping its frame size, rate, framing, reframe record, slice order and clip
/// origins, with the seam repairs `seams`, the frame budget `budget` ([`rebake_budget`]) and
/// matte v2 under `matte`. A slice that names its
/// media is read from `alpha`'s media checkouts instead, its plate set included, and keeps a
/// `media` reference. Writes the atlas, its manifest and a new provenance record, and returns
/// the record.
///
/// # Errors
/// [`ProvenanceError::SliceOutsideVideos`] for a recorded clip that is not in `videos_dir`;
/// [`ProvenanceError::MediaSourceRequired`] or [`ProvenanceError::MediaPathOutside`] for a
/// slice that names its media but cannot be found in the checkouts; every error of
/// `provenance::bake_with_provenance_with_matte`, the matte's refusals among them. Nothing is
/// written on error.
pub fn rebake_from_provenance(
    prior: &MediaProvenance,
    videos_dir: &Path,
    output_dir: &Path,
    (seams, budget): (&BTreeMap<AnimState, SeamRepair>, AtlasFrameBudget),
    alpha: RebakeAlpha<'_>,
) -> Result<MediaProvenance, ProvenanceError> {
    // The videos directory is resolved only for a slice that names no media: an atlas whose
    // every slice names its media re-bakes without it (the bundle holds no clips since the
    // owner removed `assets/videos/` on 2026-12-16).
    let mut videos: Option<PathBuf> = None;
    let mut clips = Vec::new();
    let mut names = Vec::new();
    let mut plate_sets = BTreeMap::new();
    for (slot, record) in slices(prior) {
        let media = media_inputs(&prior.name, slot, record, alpha.media)?;
        if let Some(StateMatte::Plates { plate_set_id, .. }) = &record.matte {
            let set = match media.as_ref().and_then(|media| media.plates.clone()) {
                Some(dir) => dir,
                None => plate_store_set(prior, slot, record, plate_set_id, alpha)?,
            };
            plate_sets.insert(slot, set);
        }
        let (path, name, reference) = if let Some(media) = media {
            let name = media
                .clip
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_string();
            (media.clip, name, Some(media.reference))
        } else {
            let path = videos_dir.join(&record.clip);
            let videos = match &videos {
                Some(videos) => videos,
                None => videos.insert(canonical(videos_dir)?),
            };
            let name = file_name_inside(videos, &path).ok_or_else(|| {
                ProvenanceError::SliceOutsideVideos {
                    slot,
                    clip: path.clone(),
                    videos: videos_dir.to_path_buf(),
                }
            })?;
            (path, name, None)
        };
        names.push(name);
        clips.push(SliceClip {
            slot,
            path,
            origin: record.origin.clone(),
            media: reference,
        });
    }
    let spec = FrameSpec {
        size: prior.bake.frame_size,
        fps: prior.bake.fps,
        framing: prior.bake.framing,
        budget,
    };
    bake_named_slices(
        &prior.name,
        &clips,
        names,
        output_dir,
        spec,
        (seams, prior.bake.reframe.clone()),
        (
            Some(alpha.matte),
            (!plate_sets.is_empty()).then_some(PlatesInputs {
                spec: alpha.plates,
                sets: &plate_sets,
            }),
        ),
    )
}

/// The plate set `plate_set_id` of a plated slice that names no media, in the plate store
/// (`<store>/<clip stem>/<plate-set id>/`).
///
/// # Errors
/// [`BakerError::ValidationFailed`] (through [`ProvenanceError::Bake`]) without a store.
fn plate_store_set(
    prior: &MediaProvenance,
    slot: SliceKey,
    record: &StateProvenance,
    plate_set_id: &str,
    alpha: RebakeAlpha<'_>,
) -> Result<PathBuf, ProvenanceError> {
    let store = alpha
        .plates_store
        .ok_or_else(|| BakerError::ValidationFailed {
            name: prior.name.clone(),
            reason: format!("the {slot} slice is plated; re-baking it needs --plates-store"),
        })?;
    let stem = Path::new(&record.clip)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    Ok(store.join(stem).join(plate_set_id))
}

#[cfg(test)]
mod tests {
    use super::budget_for_record;
    use crate::frame_budget::{AtlasFrameBudget, MAX_ATLAS_FRAMES};

    const STYLE: AtlasFrameBudget = AtlasFrameBudget {
        per_slice: 24,
        max_per_atlas: MAX_ATLAS_FRAMES,
        trim_margin_mip: 3,
    };

    #[test]
    fn a_rebake_keeps_the_recorded_frames_unless_asked_for_more() {
        // An approved 3-slice atlas of 10 frames each re-bakes with 10, not the style's 24.
        let kept = budget_for_record(&STYLE, 10, None);
        assert_eq!(kept.frames_per_state(3), 10);
        assert_eq!(
            (kept.max_per_atlas, kept.trim_margin_mip),
            (MAX_ATLAS_FRAMES, 3)
        );
        // `rebake --frames 24` raises it; nothing else of the budget changes.
        let raised = budget_for_record(&STYLE, 10, Some(24));
        assert_eq!(raised, STYLE);
        assert_eq!(raised.frames_per_state(3), 24);
    }
}
