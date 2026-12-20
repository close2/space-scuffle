//! The measures of tests T-2 to T-8 of matte v2 (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, §6): a keyed atlas state's
//! production matte against the independent reference ([`crate::matte_reference`], D-11).
//!
//! # Responsibility
//! - [`survey`] lists every state of every atlas of a textures directory with its matte as
//!   provenance records it (T-8): `Keyed` with today's spec hash, or a state that is **not
//!   keyed**, with the reason (no record, a record from before mattes, `per_clip: Opaque`, the
//!   reviewed branch's format 2), or a record that contradicts today's `media_style.ron`.
//!   Nothing is skipped silently: every state appears in the survey. An interim placeholder's
//!   state (plan `2026-12-15-swarm-playable.md`, D-1 to D-3) is judged through its donor's
//!   record ([`placeholder_status`]), never as a matte record of its own.
//! - [`load_keyed_state`] decodes a keyed state's clip again exactly as the bake did (frame size,
//!   rate, framing, budget and seam repair), re-measures its key and checks it against the
//!   record, and cuts the state's frames out of the atlas.
//! - [`check_state`] measures each frame (T-2 to T-6, and T-11 of Amendment 2) and each pair of
//!   consecutive frames (T-7) against the reference, and [`StateCheck::findings`] lists every
//!   bound broken. T-3 and T-4's first part are measured as Amendment 2 (A2.6) restates them:
//!   T-3 inside the reference eroded by 1 px, T-4 on pixels farther than `despill_band_px` from
//!   every near-key pixel.
//!
//! # How it fits
//! `tests/matte_v2_tests.rs` asserts that no finding exists on the shipped atlases and on a
//! synthetic keyed atlas; the `matte-sheet` command (`matte_sheet`) prints the same numbers next
//! to the pictures. The bake never calls this module.
//!
//! # Invariants
//! - Every bound is the plan's §6 definition, the same for every unit; none is fitted to a clip.
//! - T-4 and T-7 use the production's own distance (`canonical_decode::colour`) and ramp
//!   (`matte::measure`), because they check the production's invariants (D-6, D-8); T-2, T-3,
//!   T-5 and T-6 judge the production matte by the reference alone.

use crate::canonical_decode::colour::{oklab_distance, oklab_from_srgb};
use crate::clip_review::DEFAULT_FFMPEG_PATH;
use crate::error::BakerError;
use crate::ffmpeg_importer::{decode_repaired_source, keyed_crossfade, FrameSpec};
use crate::manifest::SliceKey;
use crate::matte::measure::KeyMeasurement;
use crate::matte::{key_clip, ClipMatte, MatteError, MatteSpec, RimCounts, StateMatte, PER_MILLE};
use crate::matte_reference::chebyshev_distance;
use crate::matte_reference::{
    ratio, ReferenceError, ReferenceFrame, ReferenceKey, ReferenceRegion,
};
use crate::prompts::MediaStyle;
use crate::provenance::{MediaProvenance, ProvenanceError, StateProvenance};
use crate::rebake::{seams_for, slices};
use image::RgbaImage;
use std::path::{Path, PathBuf};

/// T-2: an alpha at or above this many 255ths counts as opaque in the reference interior.
pub const T2_OPAQUE_ALPHA: u8 = 250;
/// T-2: the least share of the reference interior that must be opaque in every frame.
pub const T2_MIN_INTERIOR_OPAQUE_SHARE: f64 = 0.995;
/// T-3: an alpha below this many 255ths counts as transparent.
pub const T3_TRANSPARENT_BELOW: u8 = 128;
/// T-3: the largest 4-connected transparent region allowed inside the reference silhouette
/// that is not reference background, in pixels.
pub const T3_MAX_REGION_PX: usize = 4;
/// T-3 as restated by Amendment 2 (A2.6): the reference inside is eroded by this many pixels
/// (Chebyshev) from every reference background pixel before transparent regions are measured,
/// since a pixel about half covered lies on either side of 128 between two correct mattes.
pub const T3_EROSION_PX: u32 = 1;
/// T-4: an interior pixel darker than this OKLab lightness must be opaque (dark armour).
pub const T4_DARK_LIGHTNESS: f32 = 0.35;
/// T-5: how far a frame's mean alpha may lie from the reference mask's coverage (0 to 1).
pub const T5_MEAN_TOLERANCE: f64 = 0.01;
/// T-6: reference background farther than this from the inside must be transparent, in pixels.
pub const T6_FAR_BACKGROUND_PX: u32 = 8;
/// T-7: the quantisation allowance added to the ramp's sensitivity, in alpha steps.
pub const T7_QUANTISATION_STEPS: f32 = 1.0;
/// T-11 (Amendment 2, A2.8): how far a rim pixel's key-ward chroma may exceed the largest
/// key-ward chroma of the stored reference-interior colours near it, in OKLab: half a JND.
pub const T11_KEYWARD_TOLERANCE: f32 = 0.01;

/// Why a matte check could not run.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// The atlas's PNG master could not be found or differs from its record (plan
    /// `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6).
    #[error(transparent)]
    Master(#[from] crate::masters::MasterError),
    /// A provenance record could not be read.
    #[error(transparent)]
    Provenance(#[from] ProvenanceError),
    /// Decoding the clip again failed.
    #[error(transparent)]
    Baker(#[from] BakerError),
    /// Re-measuring the key failed: the clip no longer keys as recorded.
    #[error(transparent)]
    Matte(#[from] MatteError),
    /// The reference matte cannot be computed.
    #[error(transparent)]
    Reference(#[from] ReferenceError),
    /// A directory could not be listed.
    #[error("cannot read '{path}': {source}")]
    Io {
        /// The directory.
        path: PathBuf,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// An atlas could not be decoded.
    #[error("cannot decode the atlas '{path}': {source}")]
    Image {
        /// The atlas.
        path: PathBuf,
        /// The error.
        #[source]
        source: image::ImageError,
    },
    /// The record names no such slice.
    #[error("{atlas}: the record has no {slot} slice")]
    MissingSlice {
        /// The atlas.
        atlas: String,
        /// The slice.
        slot: SliceKey,
    },
    /// The state is not keyed under today's spec, so it has no matte to check.
    #[error("{atlas} {slot}: not keyed under today's media_style.ron")]
    NotKeyed {
        /// The atlas.
        atlas: String,
        /// The slice.
        slot: SliceKey,
    },
    /// The decode gave another number of frames than the record says the state holds.
    #[error("{atlas} {slot}: the record holds {recorded} frames, the decode gave {decoded}")]
    FrameCount {
        /// The atlas.
        atlas: String,
        /// The slice.
        slot: SliceKey,
        /// Frames in the record.
        recorded: u32,
        /// Frames decoded now.
        decoded: usize,
    },
    /// The atlas is smaller than the record's frames need, or a frame is larger than the square.
    #[error("{atlas} {slot}: the atlas is {width}x{height}, too small for the state's frames")]
    AtlasTooSmall {
        /// The atlas.
        atlas: String,
        /// The slice.
        slot: SliceKey,
        /// Atlas width in pixels.
        width: u32,
        /// Atlas height in pixels.
        height: u32,
    },
    /// The key measured now differs from the recorded one: the decode does not reproduce the
    /// bake's input (stop rule S-1's territory).
    #[error("{atlas} {slot}: the record measured key {recorded_key:?} and noise {recorded_noise} (milli), now {key:?} and {noise}")]
    MeasurementMismatch {
        /// The atlas.
        atlas: String,
        /// The slice.
        slot: SliceKey,
        /// Recorded key, OKLab thousandths.
        recorded_key: [i32; 3],
        /// Recorded noise, OKLab thousandths.
        recorded_noise: u32,
        /// Key measured now, OKLab thousandths.
        key: [i32; 3],
        /// Noise measured now, OKLab thousandths.
        noise: u32,
    },
}

/// Why a state has no matte to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotKeyedReason {
    /// The atlas has no provenance record.
    NoRecord,
    /// The record predates matte v2 (no `matte` field; its frames are opaque).
    BeforeMattes {
        /// The record's format version.
        format_version: u32,
    },
    /// `media_style.ron` declares the clip or its atlas `per_clip: Opaque`, and the record says so.
    PerClipOpaque,
    /// The reviewed branch's format-2 matte, which today's spec does not describe.
    LegacyV2,
    /// Baked from pre-matted alpha plates (plan `2026-12-09-grey-backdrop-ml-matting`), which
    /// matte v4's spec does not describe; `plates verify` and the strict audit check them.
    Plates,
    /// An interim placeholder's state (plan `2026-12-15-swarm-playable.md`, D-1 to D-3) whose
    /// donor's state is keyed: the placeholder's atlas is a byte copy of the donor's, so the
    /// donor's own survey entry runs T-2 to T-7 on the same pixels. A placeholder whose donor
    /// state is not keyed takes the donor state's own reason instead.
    InterimPlaceholder {
        /// The donor's catalog slug.
        donor: String,
    },
}

/// A record that contradicts today's `media_style.ron` (T-8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordProblem {
    /// Keyed with another spec hash than today's spec gives the clip.
    StaleSpec {
        /// The recorded hash.
        recorded: String,
        /// Today's hash.
        now: String,
    },
    /// Keyed, but today's spec declares the clip `Opaque`.
    KeyedButDeclaredOpaque,
    /// Recorded `Opaque`, but today's spec keys the clip.
    OpaqueButKeyedNow,
    /// A matte v2 record (format 3 or later) without a matte.
    NoMatteInV2Record {
        /// The record's format version.
        format_version: u32,
    },
    /// An interim placeholder's donor has no record in the same directory.
    PlaceholderDonorMissing {
        /// The donor's catalog slug.
        donor: String,
    },
    /// An interim placeholder names a donor that is itself a placeholder (D-1 rule 1).
    PlaceholderDonorIsPlaceholder {
        /// The donor's catalog slug.
        donor: String,
    },
    /// An interim placeholder's state is not the donor's state of the same slice, copied
    /// verbatim (D-3), so the donor's matte facts do not describe it.
    PlaceholderStateDiffers {
        /// The donor's catalog slug.
        donor: String,
    },
}

/// What the survey found for one state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SurveyStatus {
    /// Keyed with today's spec: T-2 to T-7 apply.
    Keyed,
    /// No matte to check, for a listed reason.
    NotKeyed(NotKeyedReason),
    /// The record contradicts today's spec (a T-8 failure).
    Problem(RecordProblem),
}

/// One state (or one atlas without a record) of a survey.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurveyEntry {
    /// The atlas name.
    pub atlas: String,
    /// The slice; `None` for an atlas without a record.
    pub slot: Option<SliceKey>,
    /// The clip's file name, when recorded.
    pub clip: Option<String>,
    /// The finding.
    pub status: SurveyStatus,
}

impl std::fmt::Display for SurveyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let slot = self
            .slot
            .map_or_else(|| "(atlas)".to_string(), |s| s.to_string());
        let clip = self.clip.as_deref().unwrap_or("-");
        let status = match &self.status {
            SurveyStatus::Keyed => "keyed".to_string(),
            SurveyStatus::NotKeyed(NotKeyedReason::NoRecord) => {
                "not keyed: no provenance record".into()
            }
            SurveyStatus::NotKeyed(NotKeyedReason::BeforeMattes { format_version }) => {
                format!("not keyed: format {format_version} record from before matte v2 (opaque)")
            }
            SurveyStatus::NotKeyed(NotKeyedReason::PerClipOpaque) => {
                "not keyed: per_clip Opaque in media_style.ron".into()
            }
            SurveyStatus::NotKeyed(NotKeyedReason::LegacyV2) => {
                "not keyed: the reviewed branch's format-2 matte".into()
            }
            SurveyStatus::NotKeyed(NotKeyedReason::Plates) => {
                "not keyed: baked from pre-matted alpha plates".into()
            }
            SurveyStatus::NotKeyed(NotKeyedReason::InterimPlaceholder { donor }) => {
                format!("not keyed here: interim placeholder of keyed donor '{donor}'")
            }
            SurveyStatus::Problem(problem) => format!("T-8 PROBLEM: {problem:?}"),
        };
        write!(f, "{} {slot} ({clip}): {status}", self.atlas)
    }
}

/// Every state of every atlas of a textures directory, in name order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Survey {
    /// The entries.
    pub entries: Vec<SurveyEntry>,
}

impl Survey {
    /// The entries with `status` [`SurveyStatus::Keyed`].
    pub fn keyed(&self) -> impl Iterator<Item = &SurveyEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.status == SurveyStatus::Keyed)
    }

    /// The entries that are not keyed, for a listed reason.
    pub fn not_keyed(&self) -> impl Iterator<Item = &SurveyEntry> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.status, SurveyStatus::NotKeyed(_)))
    }

    /// The entries whose record contradicts today's spec.
    pub fn problems(&self) -> impl Iterator<Item = &SurveyEntry> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.status, SurveyStatus::Problem(_)))
    }
}

/// The stem of a clip file name.
fn stem_of(clip: &str) -> &str {
    Path::new(clip)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
}

/// T-8 for one recorded state: its matte against what today's spec gives the clip.
#[must_use]
pub fn state_status(
    record: &MediaProvenance,
    state: &StateProvenance,
    matte: &MatteSpec,
) -> SurveyStatus {
    let treatment = matte.treatment(&record.name, stem_of(&state.clip));
    match (&state.matte, treatment) {
        (Some(StateMatte::Keyed { spec_sha256, .. }), ClipMatte::Key(key)) => {
            let now = matte.clip_sha256(&key);
            if *spec_sha256 == now {
                SurveyStatus::Keyed
            } else {
                SurveyStatus::Problem(RecordProblem::StaleSpec {
                    recorded: spec_sha256.clone(),
                    now,
                })
            }
        }
        (Some(StateMatte::Keyed { .. }), ClipMatte::Opaque) => {
            SurveyStatus::Problem(RecordProblem::KeyedButDeclaredOpaque)
        }
        (Some(StateMatte::Opaque { .. }), ClipMatte::Opaque) => {
            SurveyStatus::NotKeyed(NotKeyedReason::PerClipOpaque)
        }
        (Some(StateMatte::Opaque { .. }), ClipMatte::Key(_)) => {
            SurveyStatus::Problem(RecordProblem::OpaqueButKeyedNow)
        }
        (Some(StateMatte::LegacyV2(_)), _) => SurveyStatus::NotKeyed(NotKeyedReason::LegacyV2),
        (Some(StateMatte::Plates { .. }), _) => SurveyStatus::NotKeyed(NotKeyedReason::Plates),
        (None, _) if record.format_version >= crate::provenance::PROVENANCE_FORMAT_VERSION => {
            SurveyStatus::Problem(RecordProblem::NoMatteInV2Record {
                format_version: record.format_version,
            })
        }
        (None, _) => SurveyStatus::NotKeyed(NotKeyedReason::BeforeMattes {
            format_version: record.format_version,
        }),
    }
}

/// T-8 for one state of an interim placeholder (plan `2026-12-15-swarm-playable.md`, D-1 to
/// D-3): the placeholder carries its donor's matte facts by reference, so the state is judged
/// through the donor's record `donor_record` (named `donor`, `None` when it has no record), and
/// only when it is the donor's state of the same slice copied verbatim. A placeholder never
/// passes as a real matte record of its own: its format-5 record is never read as one, and a
/// keyed donor state is reported as [`NotKeyedReason::InterimPlaceholder`], since the donor's
/// own entry checks the same pixels.
#[must_use]
pub fn placeholder_status(
    donor: &str,
    donor_record: Option<&MediaProvenance>,
    slot: SliceKey,
    state: &StateProvenance,
    matte: &MatteSpec,
) -> SurveyStatus {
    let donor = donor.to_string();
    let Some(donor_record) = donor_record else {
        return SurveyStatus::Problem(RecordProblem::PlaceholderDonorMissing { donor });
    };
    if donor_record.placeholder.is_some() {
        return SurveyStatus::Problem(RecordProblem::PlaceholderDonorIsPlaceholder { donor });
    }
    let donor_state = slices(donor_record)
        .into_iter()
        .find_map(|(donor_slot, donor_state)| (donor_slot == slot).then_some(donor_state));
    match donor_state {
        Some(donor_state) if donor_state == state => {
            match state_status(donor_record, donor_state, matte) {
                SurveyStatus::Keyed => {
                    SurveyStatus::NotKeyed(NotKeyedReason::InterimPlaceholder { donor })
                }
                other => other,
            }
        }
        _ => SurveyStatus::Problem(RecordProblem::PlaceholderStateDiffers { donor }),
    }
}

/// The names of the files in `dir` that end with `suffix`, without it, sorted.
fn names_with_suffix(dir: &Path, suffix: &str) -> Result<Vec<String>, CheckError> {
    let io = |source| CheckError::Io {
        path: dir.to_path_buf(),
        source,
    };
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io)? {
        let name = entry.map_err(io)?.file_name();
        if let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(suffix)) {
            names.push(stem.to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// Surveys every atlas of `textures_dir` (every `.flipbook.ron` manifest and every
/// `.provenance.ron` record) under today's spec `matte` (T-8).
///
/// # Errors
/// [`CheckError::Io`] when the directory cannot be read, [`CheckError::Provenance`] for a
/// record that does not load.
pub fn survey(textures_dir: &Path, matte: &MatteSpec) -> Result<Survey, CheckError> {
    let records = names_with_suffix(textures_dir, ".provenance.ron")?;
    let mut entries = Vec::new();
    for atlas in names_with_suffix(textures_dir, ".flipbook.ron")? {
        if records.binary_search(&atlas).is_err() {
            entries.push(SurveyEntry {
                atlas,
                slot: None,
                clip: None,
                status: SurveyStatus::NotKeyed(NotKeyedReason::NoRecord),
            });
        }
    }
    for name in &records {
        let path = textures_dir.join(format!("{name}.provenance.ron"));
        let record = MediaProvenance::load(&path)?;
        let donor = match &record.placeholder {
            Some(placeholder) if records.binary_search(&placeholder.donor).is_ok() => {
                let path = textures_dir.join(format!("{}.provenance.ron", placeholder.donor));
                Some(MediaProvenance::load(&path)?)
            }
            _ => None,
        };
        for (slot, state) in slices(&record) {
            let status = match &record.placeholder {
                Some(placeholder) => {
                    placeholder_status(&placeholder.donor, donor.as_ref(), slot, state, matte)
                }
                None => state_status(&record, state, matte),
            };
            entries.push(SurveyEntry {
                atlas: record.name.clone(),
                slot: Some(slot),
                clip: Some(state.clip.clone()),
                status,
            });
        }
    }
    entries.sort_by(|a, b| (&a.atlas, a.slot).cmp(&(&b.atlas, b.slot)));
    Ok(Survey { entries })
}

/// One keyed state, decoded again, with its atlas frames.
#[derive(Debug, Clone)]
pub struct KeyedState {
    /// The atlas name.
    pub atlas: String,
    /// The slice.
    pub slot: SliceKey,
    /// The clip's file name.
    pub clip: String,
    /// The bake's input: the kept frames at the decode geometry after the scale lock and before
    /// the cross-fade (the source frames the matte keys, Amendment 3, A3.2), opaque.
    pub observed: Vec<RgbaImage>,
    /// The same frames as the atlas stores them (straight alpha), cut to the clip's own region.
    pub matted: Vec<RgbaImage>,
    /// The clip's declared key, sRGB bytes.
    pub declared_key: [u8; 3],
    /// The key measured now (equal to the record's, checked).
    pub measurement: KeyMeasurement,
    /// The opaque share the record holds, per mille.
    pub recorded_coverage_permille: u32,
    /// The matte spec the state was checked under (today's `media_style.ron` block): T-4 and
    /// T-11 read its `despill_band_px` and `foreground_radius_px`.
    pub spec: MatteSpec,
    /// The rim cases of the state's frames as the production matte refines them again
    /// (Amendment 2, A2.5): diagnostics for the contact sheet.
    pub rim: RimCounts,
    /// The source frames keyed again by the production matte, before the cross-fade (A3.2).
    pub rekeyed: Vec<RgbaImage>,
    /// How many last frames the bake cross-faded toward frame 0.
    pub crossfade_frames: usize,
}

/// Where a keyed state is read from.
#[derive(Debug, Clone, Copy)]
pub struct StateSource<'a> {
    /// The atlas's record.
    pub record: &'a MediaProvenance,
    /// The slice.
    pub slot: SliceKey,
    /// The decoded atlas PNG.
    pub atlas: &'a RgbaImage,
    /// The directory of the clips.
    pub videos_dir: &'a Path,
    /// Today's style (matte spec and seam repairs).
    pub style: &'a MediaStyle,
}

/// Decodes `atlas`'s PNG master: `<atlas>.png` of the textures directory, or the master in the
/// store's media checkout ([`crate::masters::AtlasStore::master_png`]).
///
/// # Errors
/// [`CheckError::Master`] when the master cannot be found or differs from its record;
/// [`CheckError::Image`].
pub fn load_atlas<'a>(
    store: impl Into<crate::masters::AtlasStore<'a>>,
    atlas: &str,
) -> Result<RgbaImage, CheckError> {
    let path = store.into().master_png(atlas)?;
    image::open(&path)
        .map(|image| image.to_rgba8())
        .map_err(|source| CheckError::Image { path, source })
}

/// Decodes a keyed state's clip as the bake did and cuts its frames from the atlas.
///
/// # Errors
/// [`CheckError::MissingSlice`], [`CheckError::NotKeyed`] for a state that is not keyed with
/// today's spec, any decode error, [`CheckError::FrameCount`],
/// [`CheckError::MeasurementMismatch`] and [`CheckError::AtlasTooSmall`].
pub fn load_keyed_state(source: StateSource<'_>) -> Result<KeyedState, CheckError> {
    let StateSource {
        record,
        slot,
        atlas,
        videos_dir,
        style,
    } = source;
    let ordered = slices(record);
    let state = ordered
        .iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, state)| *state)
        .ok_or_else(|| CheckError::MissingSlice {
            atlas: record.name.clone(),
            slot,
        })?;
    let not_keyed = || CheckError::NotKeyed {
        atlas: record.name.clone(),
        slot,
    };
    let (
        ClipMatte::Key(key),
        Some(StateMatte::Keyed {
            coverage_permille,
            key_oklab_milli,
            noise_milli,
            ..
        }),
    ) = (
        style.matte.treatment(&record.name, stem_of(&state.clip)),
        &state.matte,
    )
    else {
        return Err(not_keyed());
    };
    let spec = FrameSpec {
        size: record.bake.frame_size,
        fps: record.bake.fps,
        framing: record.bake.framing,
        budget: crate::rebake::rebake_budget(&style.frame_budget, record, None),
    };
    // A damaged variant takes its base state's repair (plan
    // `2026-12-16-damaged-media-state.md`, D-1).
    let seam = slot
        .base_state()
        .and_then(|anim| seams_for(style, record).get(&anim).copied());
    let label = format!("{} {slot}", record.name);
    let content = decode_repaired_source(
        Path::new(DEFAULT_FFMPEG_PATH),
        &videos_dir.join(&state.clip),
        spec,
        spec.budget.frames_per_state(ordered.len()),
        &label,
        seam,
    )?;
    if content.frames.len() != state.frame_count as usize {
        return Err(CheckError::FrameCount {
            atlas: record.name.clone(),
            slot,
            recorded: state.frame_count,
            decoded: content.frames.len(),
        });
    }
    let keyed = key_clip(&content.frames, &key, &style.matte, content.inputs, &label)?;
    let measurement = keyed.measurement;
    if measurement.key_oklab_milli() != *key_oklab_milli
        || measurement.noise_milli() != *noise_milli
    {
        return Err(CheckError::MeasurementMismatch {
            atlas: record.name.clone(),
            slot,
            recorded_key: *key_oklab_milli,
            recorded_noise: *noise_milli,
            key: measurement.key_oklab_milli(),
            noise: measurement.noise_milli(),
        });
    }
    let matted = cut_frames(atlas, state, spec.size, &content.frames).ok_or_else(|| {
        CheckError::AtlasTooSmall {
            atlas: record.name.clone(),
            slot,
            width: atlas.width(),
            height: atlas.height(),
        }
    })?;
    Ok(KeyedState {
        atlas: record.name.clone(),
        slot,
        clip: state.clip.clone(),
        observed: content.frames,
        matted,
        declared_key: key.srgb,
        measurement,
        recorded_coverage_permille: *coverage_permille,
        spec: style.matte.clone(),
        rim: keyed.rim,
        rekeyed: keyed.frames,
        crossfade_frames: content
            .seam
            .map_or(0, |seam| usize::from(seam.crossfade_frames)),
    })
}

/// The state's frames of `atlas`, each cut to the region the bake centred the clip's own
/// pixels in (`framing::keyed_to_square`); `None` when the atlas is too small.
fn cut_frames(
    atlas: &RgbaImage,
    state: &StateProvenance,
    frame_size: u32,
    observed: &[RgbaImage],
) -> Option<Vec<RgbaImage>> {
    let (width, height) = observed.first()?.dimensions();
    if width > frame_size || height > frame_size || atlas.width() < frame_size {
        return None;
    }
    let left = (frame_size - width) / 2;
    let top = (frame_size - height) / 2;
    (0..state.frame_count)
        .map(|index| {
            let y = (state.start_frame + index).checked_mul(frame_size)? + top;
            (y + height <= atlas.height())
                .then(|| image::imageops::crop_imm(atlas, left, y, width, height).to_image())
        })
        .collect()
}

/// The measures of one frame (plan §6, T-2 to T-6), counts in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameCheck {
    /// Index of the frame within the state.
    pub frame: usize,
    /// T-2: pixels of the reference interior.
    pub interior_px: u64,
    /// T-2: of those, pixels with alpha at least [`T2_OPAQUE_ALPHA`].
    pub interior_opaque_px: u64,
    /// T-3: the largest 4-connected region of alpha below [`T3_TRANSPARENT_BELOW`] inside the
    /// reference inside eroded by [`T3_EROSION_PX`] from the reference background.
    pub largest_transparent_region_px: usize,
    /// T-4 (first part, as Amendment 2 restates it): pixels at least `t₁` from the key and
    /// farther than `despill_band_px` (Chebyshev) from every pixel nearer than `t₁`.
    pub edge_unit_px: u64,
    /// T-4: of those, pixels that are not opaque.
    pub edge_unit_not_opaque_px: u64,
    /// T-4: interior pixels darker than [`T4_DARK_LIGHTNESS`].
    pub dark_interior_px: u64,
    /// T-4: of those, pixels that are not opaque.
    pub dark_interior_not_opaque_px: u64,
    /// T-5: the frame's mean alpha (0 to 1).
    pub mean_alpha: f64,
    /// T-5: the reference mask's coverage (0 to 1).
    pub reference_coverage: f64,
    /// T-5: the least alpha over the reference interior; `None` without an interior.
    pub interior_min_alpha: Option<u8>,
    /// T-6: reference background pixels farther than [`T6_FAR_BACKGROUND_PX`] from the inside.
    pub far_background_px: u64,
    /// T-6: of those, pixels that are not fully transparent.
    pub far_background_visible_px: u64,
    /// Pixels with alpha 255, for the coverage the record holds.
    pub opaque_px: u64,
    /// T-11: visible pixels within `despill_band_px` of a stored transparent pixel that have a
    /// reference-interior pixel within `foreground_radius_px`, so a bound.
    pub rim_bounded_px: u64,
    /// T-11: of those, pixels more key-ward than the bound allows.
    pub rim_over_px: u64,
    /// T-11: the largest key-ward chroma excess `κ − λ_ref` of a bounded rim pixel (OKLab);
    /// `None` without one.
    pub rim_worst_excess: Option<f32>,
    /// T-11: visible rim pixels with no reference-interior pixel in their window (not
    /// bounded; Amendment 2's no-donor case), counted.
    pub rim_unbounded_px: u64,
}

impl FrameCheck {
    /// T-2's share: opaque pixels of the reference interior (1 when the interior is empty).
    #[must_use]
    pub fn interior_opaque_share(&self) -> f64 {
        if self.interior_px == 0 {
            return 1.0;
        }
        ratio(
            usize::try_from(self.interior_opaque_px).unwrap_or(usize::MAX),
            usize::try_from(self.interior_px).unwrap_or(usize::MAX),
        )
    }
}

/// T-7 over one state: consecutive frames whose colour at a pixel differs by at most the
/// clip's noise `n` may differ in alpha by at most `n / (t₁ − t₀)` plus one quantisation step.
#[derive(Debug, Clone, PartialEq)]
pub struct TemporalCheck {
    /// Pixel pairs whose colour moved by at most `n`.
    pub steady_px: u64,
    /// Of those, pairs whose alpha moved by more than the bound.
    pub violations: u64,
    /// The bound, in alpha steps (of 255).
    pub bound_steps: f32,
    /// The largest alpha change of a steady pair, in alpha steps.
    pub worst_steps: u8,
}

/// The measures of one keyed state.
#[derive(Debug, Clone, PartialEq)]
pub struct StateCheck {
    /// The atlas name.
    pub atlas: String,
    /// The slice.
    pub slot: SliceKey,
    /// Per frame, T-2 to T-6.
    pub frames: Vec<FrameCheck>,
    /// T-7.
    pub temporal: TemporalCheck,
    /// The opaque share the record holds, per mille.
    pub recorded_coverage_permille: u32,
    /// The opaque share of the atlas's frames now, per mille, rounded down as the bake rounds.
    pub atlas_coverage_permille: u32,
    /// The rim cases of the state (Amendment 2, A2.5).
    pub rim: RimCounts,
    /// Per frame, the pixels in which the atlas differs from the re-keyed source frame
    /// (unblended frames) or from the keyed cross-fade of the re-keyed source frames (the last
    /// `crossfade_frames`, T-12).
    pub rekey_mismatch_px: Vec<u64>,
    /// How many last frames are cross-faded.
    pub crossfade_frames: usize,
}

/// A bound of §6 that a state breaks.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    /// T-2: too little of the reference interior is opaque.
    InteriorNotOpaque {
        /// The frame.
        frame: usize,
        /// The opaque share.
        share: f64,
    },
    /// T-3: a transparent region inside the unit.
    InteriorHole {
        /// The frame.
        frame: usize,
        /// Its size in pixels.
        region_px: usize,
    },
    /// T-4: unit-coloured pixels of the outer band are not opaque.
    EdgeNotOpaque {
        /// The frame.
        frame: usize,
        /// How many.
        px: u64,
    },
    /// T-4: dark interior pixels are not opaque.
    DarkNotOpaque {
        /// The frame.
        frame: usize,
        /// How many.
        px: u64,
    },
    /// T-5: the frame's mean alpha is off the reference coverage.
    MeanOff {
        /// The frame.
        frame: usize,
        /// Mean alpha (0 to 1).
        mean: f64,
        /// Reference coverage (0 to 1).
        coverage: f64,
    },
    /// T-5: an interior pixel is not opaque enough.
    InteriorMinimum {
        /// The frame.
        frame: usize,
        /// The least interior alpha.
        alpha: u8,
    },
    /// T-6: backdrop far from the unit is kept.
    BackdropKept {
        /// The frame.
        frame: usize,
        /// How many pixels.
        px: u64,
    },
    /// T-7: alpha flickers where the colour holds still.
    Flicker {
        /// Steady pairs over the bound.
        violations: u64,
        /// The largest change, in alpha steps.
        worst_steps: u8,
        /// The bound, in alpha steps.
        bound_steps: f32,
    },
    /// T-11: rim pixels are more key-ward than the reference interior near them.
    RimKeyward {
        /// The frame.
        frame: usize,
        /// How many pixels.
        px: u64,
        /// The largest excess over the bound's reference, OKLab.
        worst_excess: f32,
    },
    /// An unblended atlas frame is not the re-keyed source frame (A3.2).
    AtlasNotRekeyed {
        /// The frame.
        frame: usize,
        /// Differing pixels.
        px: u64,
    },
    /// T-12: a cross-faded atlas frame is not the keyed cross-fade of the re-keyed source
    /// frames (A3.2).
    CrossfadeMismatch {
        /// The frame.
        frame: usize,
        /// Differing pixels.
        px: u64,
    },
    /// T-8: the atlas's opaque share is not the recorded one.
    CoverageNotRecorded {
        /// Recorded, per mille.
        recorded: u32,
        /// In the atlas, per mille.
        atlas: u32,
    },
}

impl Finding {
    /// Whether the finding is a **reported measurement** rather than a failure (plan
    /// Amendment 5, after the owner's answer (a) to Q0158): T-7's flicker and T-11's key-ward
    /// rim chroma are printed with the bound they were held to and recorded in the evidence,
    /// but they do not fail a check. Every other finding fails.
    #[must_use]
    pub fn is_reported(&self) -> bool {
        matches!(self, Self::Flicker { .. } | Self::RimKeyward { .. })
    }
}

impl StateCheck {
    /// The findings that fail the state: [`Self::findings`] less the reported measurements
    /// ([`Finding::is_reported`]).
    #[must_use]
    pub fn failures(&self) -> Vec<Finding> {
        self.findings()
            .into_iter()
            .filter(|finding| !finding.is_reported())
            .collect()
    }

    /// Every bound this state breaks, reported measurements included; empty when it passes T-2
    /// to T-7 and T-11 and its coverage matches the record.
    #[must_use]
    pub fn findings(&self) -> Vec<Finding> {
        let mut findings = Vec::new();
        for check in &self.frames {
            frame_findings(check, &mut findings);
        }
        if self.temporal.violations > 0 {
            findings.push(Finding::Flicker {
                violations: self.temporal.violations,
                worst_steps: self.temporal.worst_steps,
                bound_steps: self.temporal.bound_steps,
            });
        }
        let unblended = self.rekey_mismatch_px.len() - self.crossfade_frames;
        for (frame, px) in self.rekey_mismatch_px.iter().copied().enumerate() {
            if px > 0 && frame < unblended {
                findings.push(Finding::AtlasNotRekeyed { frame, px });
            } else if px > 0 {
                findings.push(Finding::CrossfadeMismatch { frame, px });
            }
        }
        if self.recorded_coverage_permille != self.atlas_coverage_permille {
            findings.push(Finding::CoverageNotRecorded {
                recorded: self.recorded_coverage_permille,
                atlas: self.atlas_coverage_permille,
            });
        }
        findings
    }
}

/// The findings of one frame's measures.
fn frame_findings(check: &FrameCheck, findings: &mut Vec<Finding>) {
    let frame = check.frame;
    let share = check.interior_opaque_share();
    if share < T2_MIN_INTERIOR_OPAQUE_SHARE {
        findings.push(Finding::InteriorNotOpaque { frame, share });
    }
    if check.largest_transparent_region_px > T3_MAX_REGION_PX {
        findings.push(Finding::InteriorHole {
            frame,
            region_px: check.largest_transparent_region_px,
        });
    }
    if check.edge_unit_not_opaque_px > 0 {
        findings.push(Finding::EdgeNotOpaque {
            frame,
            px: check.edge_unit_not_opaque_px,
        });
    }
    if check.dark_interior_not_opaque_px > 0 {
        findings.push(Finding::DarkNotOpaque {
            frame,
            px: check.dark_interior_not_opaque_px,
        });
    }
    if (check.mean_alpha - check.reference_coverage).abs() > T5_MEAN_TOLERANCE {
        findings.push(Finding::MeanOff {
            frame,
            mean: check.mean_alpha,
            coverage: check.reference_coverage,
        });
    }
    if let Some(alpha) = check.interior_min_alpha.filter(|a| *a < T2_OPAQUE_ALPHA) {
        findings.push(Finding::InteriorMinimum { frame, alpha });
    }
    if check.far_background_visible_px > 0 {
        findings.push(Finding::BackdropKept {
            frame,
            px: check.far_background_visible_px,
        });
    }
    if check.rim_over_px > 0 {
        findings.push(Finding::RimKeyward {
            frame,
            px: check.rim_over_px,
            worst_excess: check.rim_worst_excess.unwrap_or(0.0),
        });
    }
}

/// The reference key of a keyed state's clip (D-11: the declared key's channels, the clip's own
/// border).
///
/// # Errors
/// [`CheckError::Reference`].
pub fn reference_key(state: &KeyedState) -> Result<ReferenceKey, CheckError> {
    Ok(ReferenceKey::measure(&state.observed, state.declared_key)?)
}

/// Measures a keyed state against the reference (T-2 to T-7).
///
/// # Errors
/// [`CheckError::Reference`] when the reference cannot be computed.
pub fn check_state(state: &KeyedState) -> Result<StateCheck, CheckError> {
    let key = reference_key(state)?;
    let measurement = &state.measurement;
    let mut frames = Vec::with_capacity(state.observed.len());
    let mut temporal = TemporalCheck {
        steady_px: 0,
        violations: 0,
        bound_steps: measurement.noise / (measurement.ramp_end - measurement.ramp_start)
            * f32::from(u8::MAX)
            + T7_QUANTISATION_STEPS,
        worst_steps: 0,
    };
    let mut previous: Option<(Vec<[f32; 3]>, &RgbaImage)> = None;
    let (mut opaque, mut total) = (0_u64, 0_u64);
    let unblended = state.matted.len().saturating_sub(state.crossfade_frames);
    for (index, (observed, stored)) in state.observed.iter().zip(&state.matted).enumerate() {
        // A3.2: T-2 to T-7 and T-11 judge the matte on the source frames; an unblended atlas
        // frame is one (checked to equal the re-keyed frame below), a cross-faded one is
        // replaced by its re-keyed source frame.
        let matted = if index < unblended {
            stored
        } else {
            state.rekeyed.get(index).unwrap_or(stored)
        };
        let oklab: Vec<[f32; 3]> = observed
            .pixels()
            .map(|p| oklab_from_srgb([p[0], p[1], p[2]]))
            .collect();
        let reference = ReferenceFrame::of(observed, &key);
        let check = check_frame(
            index,
            (&oklab, matted),
            &reference,
            measurement,
            &state.spec,
        );
        opaque += stored
            .pixels()
            .map(|p| u64::from(p[3] == u8::MAX))
            .sum::<u64>();
        total += u64::from(observed.width()) * u64::from(observed.height());
        frames.push(check);
        if let Some((before, matted_before)) = &previous {
            temporal_pair(
                (before, matted_before),
                (&oklab, matted),
                measurement,
                &mut temporal,
            );
        }
        previous = Some((oklab, matted));
    }
    let atlas_coverage_permille =
        u32::try_from(opaque * u64::from(PER_MILLE) / total.max(1)).unwrap_or(u32::MAX);
    Ok(StateCheck {
        atlas: state.atlas.clone(),
        slot: state.slot,
        frames,
        temporal,
        recorded_coverage_permille: state.recorded_coverage_permille,
        atlas_coverage_permille,
        rim: state.rim,
        rekey_mismatch_px: rekey_mismatch(state)?,
        crossfade_frames: state.crossfade_frames,
    })
}

/// Per atlas frame, the pixels that differ from what the bake makes of the re-keyed source
/// frames: the frame itself, or for the last `crossfade_frames` their keyed cross-fade (T-12).
///
/// # Errors
/// [`CheckError::Baker`] for a cross-fade the frames cannot take.
fn rekey_mismatch(state: &KeyedState) -> Result<Vec<u64>, CheckError> {
    let expected = keyed_crossfade(
        state.rekeyed.clone(),
        state.crossfade_frames,
        state.spec.pad_px,
    )?;
    Ok(state
        .matted
        .iter()
        .enumerate()
        .map(|(index, stored)| {
            expected.get(index).map_or_else(
                || u64::from(stored.width()) * u64::from(stored.height()),
                |want| {
                    stored
                        .pixels()
                        .zip(want.pixels())
                        .map(|(a, b)| u64::from(a != b))
                        .sum()
                },
            )
        })
        .collect())
}

/// T-2 to T-6 and T-11 of one frame. `oklab` holds the observed frame's colours, `matted` the
/// atlas's frame cut to the same region; `spec` gives T-4's and T-11's pixel distances.
#[must_use]
pub fn check_frame(
    frame: usize,
    (oklab, matted): (&[[f32; 3]], &RgbaImage),
    reference: &ReferenceFrame,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
) -> FrameCheck {
    let alpha: Vec<u8> = matted.pixels().map(|p| p[3]).collect();
    let mut check = FrameCheck {
        frame,
        interior_px: 0,
        interior_opaque_px: 0,
        largest_transparent_region_px: 0,
        edge_unit_px: 0,
        edge_unit_not_opaque_px: 0,
        dark_interior_px: 0,
        dark_interior_not_opaque_px: 0,
        mean_alpha: 0.0,
        reference_coverage: reference.coverage(),
        interior_min_alpha: None,
        far_background_px: 0,
        far_background_visible_px: 0,
        opaque_px: 0,
        rim_bounded_px: 0,
        rim_over_px: 0,
        rim_worst_excess: None,
        rim_unbounded_px: 0,
    };
    let size = (reference.width as usize, reference.height as usize);
    let distance: Vec<f32> = oklab
        .iter()
        .map(|lab| oklab_distance(*lab, measurement.key_oklab))
        .collect();
    let to_keyish = chebyshev_distance(size, |index| distance[index] < measurement.ramp_end);
    let mut alpha_sum = 0_u64;
    for (index, &a) in alpha.iter().enumerate() {
        alpha_sum += u64::from(a);
        let opaque = a == u8::MAX;
        check.opaque_px += u64::from(opaque);
        if reference.interior[index] {
            check.interior_px += 1;
            check.interior_opaque_px += u64::from(a >= T2_OPAQUE_ALPHA);
            check.interior_min_alpha = Some(check.interior_min_alpha.map_or(a, |m| m.min(a)));
            if oklab[index][0] < T4_DARK_LIGHTNESS {
                check.dark_interior_px += 1;
                check.dark_interior_not_opaque_px += u64::from(!opaque);
            }
        }
        let deep = to_keyish[index] > spec.despill_band_px;
        if deep && distance[index] >= measurement.ramp_end {
            check.edge_unit_px += 1;
            check.edge_unit_not_opaque_px += u64::from(!opaque);
        }
        if reference.region[index].is_background()
            && reference.to_inside[index] > T6_FAR_BACKGROUND_PX
        {
            check.far_background_px += 1;
            check.far_background_visible_px += u64::from(a != 0);
        }
    }
    // An alpha sum and a pixel count of one frame are far below 2^52, so both are exact.
    #[allow(clippy::cast_precision_loss)]
    let (sum, pixels) = (alpha_sum as f64, alpha.len().max(1) as f64);
    check.mean_alpha = sum / f64::from(u8::MAX) / pixels;
    check.largest_transparent_region_px = largest_region(&alpha, reference);
    rim_chroma(matted, reference, measurement, spec, &mut check);
    check
}

/// The key-ward chroma `κ(X) = (a_X, b_X)·û` of an sRGB colour, with `û` the unit chroma
/// direction `direction` of the key (Amendment 2, A2.5).
#[must_use]
pub fn keyward_chroma(rgb: [u8; 3], direction: [f32; 2]) -> f32 {
    let lab = oklab_from_srgb(rgb);
    lab[1] * direction[0] + lab[2] * direction[1]
}

/// The unit OKLab chroma direction `û` of a key, `None` for a grey key.
#[must_use]
pub fn key_direction(key_oklab: [f32; 3]) -> Option<[f32; 2]> {
    let [_, a, b] = key_oklab;
    let chroma = (a * a + b * b).sqrt();
    (chroma > 0.0).then(|| [a / chroma, b / chroma])
}

/// T-11 of one frame (Amendment 2, A2.8): every visible pixel within `despill_band_px` of a
/// stored transparent pixel has `κ ≤ λ_ref + T11_KEYWARD_TOLERANCE`, where `λ_ref` is the
/// largest `κ` among the stored colours of reference-interior pixels within
/// `foreground_radius_px`. A rim pixel with no such pixel is counted as unbounded.
fn rim_chroma(
    matted: &RgbaImage,
    reference: &ReferenceFrame,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    check: &mut FrameCheck,
) {
    let Some(direction) = key_direction(measurement.key_oklab) else {
        return;
    };
    let (width, height) = (reference.width as usize, reference.height as usize);
    let raw = matted.as_raw();
    let rgb = |index: usize| [raw[4 * index], raw[4 * index + 1], raw[4 * index + 2]];
    let to_clear = chebyshev_distance((width, height), |index| raw[4 * index + 3] == 0);
    let kappa: Vec<Option<f32>> = (0..width * height)
        .map(|index| reference.interior[index].then(|| keyward_chroma(rgb(index), direction)))
        .collect();
    let radius = spec.foreground_radius_px as usize;
    for index in 0..width * height {
        if raw[4 * index + 3] == 0 || to_clear[index] > spec.despill_band_px {
            continue;
        }
        let (x, y) = (index % width, index / width);
        let mut bound: Option<f32> = None;
        for wy in y.saturating_sub(radius)..=(y + radius).min(height - 1) {
            for wx in x.saturating_sub(radius)..=(x + radius).min(width - 1) {
                if let Some(k) = kappa[wy * width + wx] {
                    bound = Some(bound.map_or(k, |b: f32| b.max(k)));
                }
            }
        }
        let Some(bound) = bound else {
            check.rim_unbounded_px += 1;
            continue;
        };
        let excess = keyward_chroma(rgb(index), direction) - bound;
        check.rim_bounded_px += 1;
        check.rim_worst_excess = Some(check.rim_worst_excess.map_or(excess, |w| w.max(excess)));
        check.rim_over_px += u64::from(excess > T11_KEYWARD_TOLERANCE);
    }
}

/// T-3: the largest 4-connected region of pixels with alpha below [`T3_TRANSPARENT_BELOW`]
/// inside the reference, farther than [`T3_EROSION_PX`] from every reference background pixel.
fn largest_region(alpha: &[u8], reference: &ReferenceFrame) -> usize {
    let width = reference.width as usize;
    let height = reference.height as usize;
    let candidate = |index: usize| {
        reference.region[index] == ReferenceRegion::Inside
            && reference.to_background[index] > T3_EROSION_PX
            && alpha[index] < T3_TRANSPARENT_BELOW
    };
    let mut seen = vec![false; alpha.len()];
    let mut stack = Vec::new();
    let mut largest = 0;
    for start in 0..alpha.len() {
        if seen[start] || !candidate(start) {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut size = 0;
        while let Some(index) = stack.pop() {
            size += 1;
            let (x, y) = (index % width, index / width);
            let neighbours = [
                (x > 0).then(|| index - 1),
                (x + 1 < width).then_some(index + 1),
                (y > 0).then(|| index - width),
                (y + 1 < height).then_some(index + width),
            ];
            for next in neighbours.into_iter().flatten() {
                if !seen[next] && candidate(next) {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        largest = largest.max(size);
    }
    largest
}

/// T-7 on one pair of consecutive frames, added to `temporal`.
fn temporal_pair(
    (before, matted_before): (&[[f32; 3]], &RgbaImage),
    (after, matted_after): (&[[f32; 3]], &RgbaImage),
    measurement: &KeyMeasurement,
    temporal: &mut TemporalCheck,
) {
    let alphas = matted_before.pixels().zip(matted_after.pixels());
    for ((lab_before, lab_after), (a, b)) in before.iter().zip(after).zip(alphas) {
        if oklab_distance(*lab_before, *lab_after) > measurement.noise {
            continue;
        }
        temporal.steady_px += 1;
        let change = a[3].abs_diff(b[3]);
        temporal.worst_steps = temporal.worst_steps.max(change);
        if f32::from(change) > temporal.bound_steps {
            temporal.violations += 1;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    //! The survey's T-8 rule on every record shape, and the frame measures on in-memory frames
    //! keyed by the production matte (`matte::key_clip`), whole and damaged.
    use super::*;
    use crate::framing::BakeFraming;
    use crate::matte::{key_clip, test_spec, OpaqueReason};
    use crate::provenance::{BakeParameters, ClipOrigin, PROVENANCE_FORMAT_VERSION};
    use image::Rgba;
    use sim_types::enums::AnimState;
    use std::collections::BTreeMap;

    fn record(format_version: u32, matte: Option<StateMatte>) -> MediaProvenance {
        let state = StateProvenance {
            clip: "unit_idle.mp4".into(),
            clip_sha256: String::new(),
            start_frame: 0,
            frame_count: 1,
            origin: ClipOrigin::LegacyVeo {
                commit: String::new(),
            },
            bar_rgb: None,
            seam: None,
            decode: None,
            matte,
            media: None,
        };
        MediaProvenance {
            format_version,
            name: "unit".into(),
            atlas_sha256: String::new(),
            manifest_sha256: String::new(),
            master: None,
            bake: BakeParameters {
                frame_size: 64,
                fps: 15,
                max_frames_per_state: 1,
                ffmpeg_version: String::new(),
                framing: BakeFraming::CenterCrop,
                reframe: None,
            },
            states: BTreeMap::from([(AnimState::Idle, state)]),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            placeholder: None,
        }
    }

    fn status(record: &MediaProvenance, spec: &MatteSpec) -> SurveyStatus {
        state_status(record, &record.states[&AnimState::Idle], spec)
    }

    #[test]
    fn t8_every_record_shape_has_its_status() {
        let spec = test_spec();
        let keyed = |hash: String| StateMatte::Keyed {
            spec_sha256: hash,
            key_oklab_milli: [0; 3],
            noise_milli: 0,
            coverage_permille: 0,
        };
        let opaque = StateMatte::Opaque {
            reason: OpaqueReason::PerClipOpaque,
        };
        let today = spec.clip_sha256(&spec.key);
        let v3 = PROVENANCE_FORMAT_VERSION;
        assert_eq!(
            status(&record(v3, Some(keyed(today.clone()))), &spec),
            SurveyStatus::Keyed
        );
        assert!(matches!(
            status(&record(v3, Some(keyed("old".into()))), &spec),
            SurveyStatus::Problem(RecordProblem::StaleSpec { .. })
        ));
        assert_eq!(
            status(&record(v3, Some(opaque.clone())), &spec),
            SurveyStatus::Problem(RecordProblem::OpaqueButKeyedNow)
        );
        assert_eq!(
            status(&record(v3, None), &spec),
            SurveyStatus::Problem(RecordProblem::NoMatteInV2Record { format_version: v3 })
        );
        assert_eq!(
            status(&record(1, None), &spec),
            SurveyStatus::NotKeyed(NotKeyedReason::BeforeMattes { format_version: 1 })
        );
        let mut declared = spec.clone();
        declared.per_clip.insert("unit".into(), ClipMatte::Opaque);
        assert_eq!(
            status(&record(v3, Some(opaque)), &declared),
            SurveyStatus::NotKeyed(NotKeyedReason::PerClipOpaque)
        );
        assert_eq!(
            status(&record(v3, Some(keyed(today))), &declared),
            SurveyStatus::Problem(RecordProblem::KeyedButDeclaredOpaque)
        );
    }

    /// A placeholder of `unit` named `holder`, its states copied from `donor`.
    fn placeholder_of(donor: &MediaProvenance) -> MediaProvenance {
        let mut holder = donor.clone();
        holder.name = "holder".into();
        holder.format_version = crate::provenance::PLACEHOLDER_PROVENANCE_FORMAT_VERSION;
        holder.placeholder = Some(crate::provenance::PlaceholderRecord {
            donor: donor.name.clone(),
            donor_atlas_sha256: String::new(),
            donor_manifest_sha256: String::new(),
            donor_provenance_sha256: String::new(),
            authority: "Q0223 (b)".into(),
        });
        holder
    }

    fn holder_status(holder: &MediaProvenance, donor: Option<&MediaProvenance>) -> SurveyStatus {
        let placeholder = holder.placeholder.as_ref().expect("a placeholder record");
        placeholder_status(
            &placeholder.donor,
            donor,
            SliceKey::Action(AnimState::Idle),
            &holder.states[&AnimState::Idle],
            &test_spec(),
        )
    }

    #[test]
    fn t8_a_placeholder_is_judged_through_its_donor_and_never_as_its_own_record() {
        let spec = test_spec();
        let donor = record(1, None);
        let holder = placeholder_of(&donor);
        assert_eq!(
            holder_status(&holder, Some(&donor)),
            SurveyStatus::NotKeyed(NotKeyedReason::BeforeMattes { format_version: 1 })
        );
        let keyed = record(
            PROVENANCE_FORMAT_VERSION,
            Some(StateMatte::Keyed {
                spec_sha256: spec.clip_sha256(&spec.key),
                key_oklab_milli: [0; 3],
                noise_milli: 0,
                coverage_permille: 0,
            }),
        );
        assert_eq!(
            holder_status(&placeholder_of(&keyed), Some(&keyed)),
            SurveyStatus::NotKeyed(NotKeyedReason::InterimPlaceholder {
                donor: "unit".into()
            })
        );
        let broken = record(PROVENANCE_FORMAT_VERSION, None);
        assert_eq!(
            holder_status(&placeholder_of(&broken), Some(&broken)),
            SurveyStatus::Problem(RecordProblem::NoMatteInV2Record {
                format_version: PROVENANCE_FORMAT_VERSION
            })
        );
        assert_eq!(
            holder_status(&holder, None),
            SurveyStatus::Problem(RecordProblem::PlaceholderDonorMissing {
                donor: "unit".into()
            })
        );
        let mut edited = holder.clone();
        if let Some(state) = edited.states.get_mut(&AnimState::Idle) {
            state.frame_count = 2;
        }
        assert_eq!(
            holder_status(&edited, Some(&donor)),
            SurveyStatus::Problem(RecordProblem::PlaceholderStateDiffers {
                donor: "unit".into()
            })
        );
        let chained = placeholder_of(&donor);
        let second = placeholder_of(&chained);
        assert_eq!(
            holder_status(&second, Some(&chained)),
            SurveyStatus::Problem(RecordProblem::PlaceholderDonorIsPlaceholder {
                donor: "holder".into()
            })
        );
        // A format-5 record read as a matte record of its own would be a T-8 problem: the
        // survey never reads it so.
        assert!(matches!(
            status(&holder, &spec),
            SurveyStatus::Problem(RecordProblem::NoMatteInV2Record { .. })
        ));
    }

    /// Three 160×120 frames on the key: a grey body with a dark plate, swaying by a pixel.
    fn frames(key: [u8; 3]) -> Vec<RgbaImage> {
        (0..3)
            .map(|shift| {
                RgbaImage::from_fn(160, 120, |x, y| {
                    let x = x + shift;
                    let colour = if (60..110).contains(&x) && (35..85).contains(&y) {
                        [128, 128, 128]
                    } else if (45..60).contains(&x) && (50..70).contains(&y) {
                        [0x20, 0x20, 0x20]
                    } else {
                        key
                    };
                    Rgba([colour[0], colour[1], colour[2], 255])
                })
            })
            .collect()
    }

    fn keyed_state() -> KeyedState {
        let spec = test_spec();
        let observed = frames(spec.key.srgb);
        let keyed = key_clip(
            &observed,
            &spec.key,
            &spec,
            crate::matte::test_inputs(),
            "unit",
        )
        .expect("keys");
        KeyedState {
            atlas: "unit".into(),
            slot: SliceKey::Action(AnimState::Idle),
            clip: "unit_idle.mp4".into(),
            observed,
            matted: keyed.frames.clone(),
            declared_key: spec.key.srgb,
            measurement: keyed.measurement,
            recorded_coverage_permille: keyed.coverage_permille,
            spec,
            rim: keyed.rim,
            rekeyed: keyed.frames,
            crossfade_frames: 0,
        }
    }

    #[test]
    fn the_production_matte_of_a_clean_clip_has_no_finding() {
        let state = keyed_state();
        let check = check_state(&state).expect("checks");
        assert_eq!(check.findings(), Vec::new(), "{check:?}");
        let frame = &check.frames[0];
        assert!(
            frame.interior_px > 1500 && frame.dark_interior_px > 100,
            "{frame:?}"
        );
        assert!(
            frame.edge_unit_px > 100 && frame.far_background_px > 5000,
            "{frame:?}"
        );
    }

    #[test]
    fn a_transparent_region_inside_the_unit_is_measured_by_its_size() {
        let mut state = keyed_state();
        for (x, y) in [(80, 60), (81, 60), (80, 61), (81, 61), (82, 61)] {
            state.matted[0].put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
        let check = check_state(&state).expect("checks");
        assert_eq!(check.frames[0].largest_transparent_region_px, 5);
        assert!(check.findings().contains(&Finding::InteriorHole {
            frame: 0,
            region_px: 5
        }));
        assert!(check
            .findings()
            .contains(&Finding::InteriorMinimum { frame: 0, alpha: 0 }));
    }

    #[test]
    fn a_cut_plate_and_a_flicker_are_found() {
        let mut state = keyed_state();
        for y in 52..68 {
            for x in 47..58 {
                state.matted[1].put_pixel(x - 1, y, Rgba([0, 0, 0, 0]));
            }
        }
        let findings = check_state(&state).expect("checks").findings();
        assert!(
            findings
                .iter()
                .any(|f| matches!(f, Finding::DarkNotOpaque { frame: 1, .. })),
            "{findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| matches!(f, Finding::Flicker { .. })),
            "{findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| matches!(f, Finding::CoverageNotRecorded { .. })),
            "{findings:?}"
        );
    }
}
