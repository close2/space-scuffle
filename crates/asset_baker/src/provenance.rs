//! Provenance records of baked atlases, the data-defined required set, and their verification
//! (plan `docs/plans/2026-11-04-phase-8-5-veo-media.md`, decision D-6).
//!
//! # Responsibility
//! - **Format.** [`MediaProvenance`] is `assets/textures/<slug>.provenance.ron`: for each baked
//!   state, the clip's file name in the bake's videos directory (and, for a state baked with
//!   `--media-source`, its place in the media repository; the bundle itself holds no clips
//!   since the owner removed `assets/videos/` on 2026-12-16), its SHA-256, its frame range in the atlas and its
//!   [`ClipOrigin`], the bar colour of a letterboxed clip and the [`SeamRecord`] of a repaired
//!   looping state; the bake parameters, including the framing; and the SHA-256 of the atlas
//!   PNG and its manifest.
//! - **Writing.** [`bake_with_provenance`] bakes clips into an atlas and writes the record in
//!   the same step, so a baked atlas never lacks one. [`veo_origin_from_ledger`] finds the
//!   ledger line that downloaded a clip, which is how a paid clip's origin is known.
//! - **Required set.** [`RequiredSet`] is `assets/media/required_set.ron`: the identities that
//!   `audit-media --strict` requires to be verified, each with a [`Tier`]. Identities live in
//!   data only (charter §3.3).
//! - **Verification.** [`verify_provenance`] returns every [`UnverifiedReason`] that keeps an
//!   identity's installed media from being `Verified`; `media_audit` turns an empty list into
//!   that status.
//!
//! # How it fits
//! `asset_baker bake-unit-videos` calls [`bake_with_provenance`]; `asset_baker audit-media`
//! loads the required set and the ledger and calls `media_audit::audit_media`, which calls
//! [`verify_provenance`] for each identity whose atlas loaded.
//!
//! # Invariants
//! - Verification checks committed bytes against recorded hashes; it never re-bakes, so an
//!   FFmpeg upgrade cannot change a verdict (the version is recorded for the record only).
//! - A clip is named by its file name within the videos directory, never by a path, so a
//!   record cannot point outside the bundle. A state baked with `--media-source` (plan
//!   `2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7) also names where the clip and its
//!   plate set are in the media repository ([`MediaReference`]); the audit then checks that
//!   reference's form ([`reference_problem`]) instead of the bundle's copy of the clip, and
//!   `verify-media` checks its contents.
//! - `LegacyVeo` is real Veo output whose request was not recorded; it says so instead of
//!   inventing an operation. `ExternalVeo` is real Veo output an outside generator handed in;
//!   it cites the ledger's `external_downloaded` line and must agree with it field for field.
//!   `ExternalClip` is another generator's clip: hand-in v2 records it and it is checked the
//!   same way; without a ledger line (a scratch bake) it stays unverified. `Veo` cites the
//!   ledger line that downloaded the clip, and its end
//!   frame (`last_frame_sha256`, plan `2026-11-04-veo-seamless-loops.md` D-4) must equal the
//!   one the request's `request_started` line recorded.
//! - Written files end every line in `\n` on every host.
//! - Fields added after format version 1 (`framing`, `bar_rgb`, `seam`, `decode`) are
//!   defaulted, so every version 1 file still loads and says truthfully what it was: a centre
//!   crop without bars or seam repair, scaled by FFmpeg. `seam` is written only when a repair
//!   was done, and `decode` only by a canonical decode (D-10 of plan
//!   `2026-11-30-unit-matte-v2-and-glass-landing`); [`crate::canonical_decode::verify_decoded`]
//!   re-decodes a clip against it.
//! - A state's matte agrees with the alpha route of its clip's style generation
//!   (`media_style.ron` `routes`) when the audit is given the routes; a plated state needs a
//!   generation with the plates route.
//! - **Format 3** (D-10 of that plan) adds each state's `matte` ([`StateMatte`]): `Keyed` with
//!   the spec hash, measured key, noise and coverage, or `Opaque` for a `per_clip: Opaque`
//!   clip. It is written only by a bake with a matte spec. Format 1 records (no matte) and the
//!   reviewed branch's format 2 records (its own matte shape) still read.
//! - **Format 5** (plan `2026-12-15-swarm-playable.md`, D-3) is an interim placeholder's
//!   record: a byte copy of a verified donor atlas under another identity's name, with
//!   [`PlaceholderRecord`] naming the donor and its files. Its states are the donor's, so their
//!   ledger lines are matched against the donor; the audit grades it `InterimPlaceholder`, never
//!   `Verified`.
//! - **Damaged slices** (plan `2026-12-16-damaged-media-state.md`, D-1): a record's `damaged`
//!   map holds the [`StateProvenance`] of each damaged variant, keyed by its base state, beside
//!   `states` and `morphs`. Like `morphs` it is neither read nor written while empty, so every
//!   record written before it keeps its text and hash, and no format version is spent: an older
//!   baker reading a newer record fails loudly (`deny_unknown_fields`). Verification checks a
//!   damaged slice exactly as a state ([`MediaProvenance::slices`] walks all three maps) and
//!   names it by [`SliceKey::label`] (`Damaged Idle`).

use crate::canonical_decode::DecodeRecord;
use crate::error::BakerError;
use crate::ffmpeg_importer::{bake_slices_with_plates, FrameSpec, PlatesInputs};
use crate::framing::BakeFraming;
use crate::ledger::{sha256_hex, ClipGenerator, LedgerEvent, LedgerRecord, NumberedRecord};
use crate::loop_metrics::SeamRepair;
use crate::manifest::{FlipbookAtlasMeta, Morph, SliceKey};
use crate::masters::{master_problem, MasterReference};
pub use crate::matte::{MatteSpec, OpaqueReason, StateMatte};
use crate::media::{atlas_paths, LoadedUnitMedia};
use crate::style_generations::StyleGenerations;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use sim_core::UnitCatalog;
use sim_types::enums::AnimState;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

mod media_reference;
pub use media_reference::{
    reference_problem, resolve, MediaReference, MediaRepository, MediaSource, MEDIA_REPOSITORY_FILE,
};

/// Version of the provenance file format written by this module.
/// Format 1 is the original; 2 was the reviewed branch's matte (read only); 3 adds matte v2
/// (plan `2026-11-30-unit-matte-v2-and-glass-landing.md`, D-10).
pub const PROVENANCE_FORMAT_VERSION: u32 = 3;

/// The provenance format of a record that holds a plated state ([`StateMatte::Plates`]) or an
/// [`ClipOrigin::ExternalClip`] (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-9). Every
/// other record is still written as [`PROVENANCE_FORMAT_VERSION`], so its bytes do not change.
pub const PLATES_PROVENANCE_FORMAT_VERSION: u32 = 4;

/// The provenance format of an interim placeholder's record, one that carries
/// [`MediaProvenance::placeholder`] (plan `2026-12-15-swarm-playable.md`, D-3). Every other
/// record keeps its format, so its bytes do not change.
pub const PLACEHOLDER_PROVENANCE_FORMAT_VERSION: u32 = 5;

/// The oldest provenance format this module still reads and verifies.
pub const OLDEST_PROVENANCE_FORMAT_VERSION: u32 = 1;

/// Version of the required-set file format read by this module.
pub const REQUIRED_SET_FORMAT_VERSION: u32 = 1;

/// The required set's path relative to the asset root.
pub const REQUIRED_SET_FILE: &str = "media/required_set.ron";

/// The FFmpeg executable the baker runs (the same one `ffmpeg_importer` uses).
const FFMPEG_PATH: &str = "/usr/bin/ffmpeg";

/// Failures to read, write or produce provenance records and the required set.
#[derive(Debug, thiserror::Error)]
pub enum ProvenanceError {
    /// A file could not be read or written.
    #[error("provenance I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A file is not valid RON of the expected shape.
    #[error("cannot parse '{path}': {source}")]
    Parse {
        /// The file.
        path: PathBuf,
        /// Parser error.
        #[source]
        source: ron::error::SpannedError,
    },
    /// A record could not be encoded.
    #[error("cannot encode provenance for '{name}': {source}")]
    Encode {
        /// The atlas name.
        name: String,
        /// Encoder error.
        #[source]
        source: ron::Error,
    },
    /// The slug cannot name a file.
    #[error("invalid identity {slug:?} for a provenance file")]
    InvalidSlug {
        /// The rejected slug.
        slug: String,
    },
    /// A clip to bake is not a file directly inside the videos directory, so the record could
    /// not name it.
    #[error(
        "clip '{clip}' for {state:?} is not a file directly inside the videos directory '{videos}'"
    )]
    ClipOutsideVideos {
        /// The state of the clip.
        state: AnimState,
        /// The clip.
        clip: PathBuf,
        /// The videos directory.
        videos: PathBuf,
    },
    /// Two clips were given for one state.
    #[error("two clips were given for {state:?}")]
    DuplicateState {
        /// The repeated state.
        state: AnimState,
    },
    /// A mode clip to bake is not a file directly inside the videos directory, so the record
    /// could not name it.
    #[error(
        "clip '{clip}' for the {slot} slice is not a file directly inside the videos directory '{videos}'"
    )]
    SliceOutsideVideos {
        /// The slice of the clip.
        slot: SliceKey,
        /// The clip.
        clip: PathBuf,
        /// The videos directory.
        videos: PathBuf,
    },
    /// The FFmpeg version could not be read.
    #[error("cannot read the FFmpeg version from '{path}': {reason}")]
    FfmpegVersion {
        /// The executable.
        path: PathBuf,
        /// What went wrong.
        reason: String,
    },
    /// Baking itself failed.
    #[error(transparent)]
    Bake(#[from] BakerError),
    /// A clip or plate set to bake with `--media-source` is not inside the media checkout, so
    /// the record could not name it (plan Amendment 7 §A7.4).
    #[error("the {slot} slice's '{path}' is not inside the media checkout '{root}'")]
    MediaPathOutside {
        /// The slice.
        slot: SliceKey,
        /// The clip or plate-set directory.
        path: PathBuf,
        /// The checkout's root.
        root: PathBuf,
    },
    /// A reframed mode's start picture is not inside the `--media-source` checkout, so the
    /// record could not name it (plan `2026-12-17-mode-handin-v2.md`, D-7).
    #[error("the reframed start picture '{path}' is not inside the media checkout '{root}'")]
    MediaPictureOutside {
        /// The picture.
        path: PathBuf,
        /// The checkout's root.
        root: PathBuf,
    },
    /// `--media-source` is not `ROOT=COMMIT` with a full lowercase commit hash.
    #[error("--media-source '{value}' is invalid: {reason}")]
    MediaSourceInvalid {
        /// The value given.
        value: String,
        /// What is wrong.
        reason: String,
    },
    /// A slice whose record names its media can be re-baked only from a media checkout.
    #[error("'{name}': the {slot} slice's clip is in the media repository; re-baking it needs --media-source")]
    MediaSourceRequired {
        /// The atlas.
        name: String,
        /// The slice.
        slot: SliceKey,
    },
    /// `media/media_repository.ron` does not name a repository the audit accepts.
    #[error("'{path}' is invalid: {reason}")]
    MediaRepositoryInvalid {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// The required set is not usable.
    #[error("required set '{source_name}' is invalid: {reason}")]
    RequiredSetInvalid {
        /// Where it came from.
        source_name: String,
        /// What is wrong with it.
        reason: String,
    },
}

/// Where one clip came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ClipOrigin {
    /// A clip generated by this pipeline, recorded in the ledger.
    Veo {
        /// Model identifier of the request.
        model: String,
        /// Operation resource name that produced the clip.
        operation: String,
        /// SHA-256 of the prompt text, lowercase hex.
        prompt_sha256: String,
        /// SHA-256 of the keyframe image sent, if any.
        keyframe_sha256: Option<String>,
        /// SHA-256 of the end frame sent as `lastFrame`, if any, as the request's ledger line
        /// records it; the strict audit checks the two agree. Absent in records written before
        /// end frames existed.
        #[serde(default)]
        last_frame_sha256: Option<String>,
        /// One-based line of the ledger's `downloaded` record of this clip.
        ledger_line: usize,
        /// The style generation the request's prompt was composed on (plan
        /// `2026-12-03-swarm-media` A1.3), copied from the clip's ledger line; the strict audit
        /// checks the clip against that generation. Absent in records written before
        /// generations existed, and then not written, so such records keep their exact text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
    },
    /// A real Veo clip generated outside this pipeline by an outside agent with its own tokens,
    /// handed in and recorded by `import-handin` (ledger event `external_downloaded`). It costs
    /// this project nothing. The strict audit checks every field against the cited line.
    ExternalVeo {
        /// Model identifier the outside generator used.
        model: String,
        /// Operation resource name, if the service gave one.
        operation: Option<String>,
        /// SHA-256 of the prompt text sent, lowercase hex.
        prompt_sha256: String,
        /// Why the prompt differs from the catalog's, for a documented variant; else `None`.
        prompt_variant: Option<String>,
        /// SHA-256 of the start picture sent, if any.
        keyframe_sha256: Option<String>,
        /// SHA-256 of the end picture sent as `lastFrame`, if any.
        last_frame_sha256: Option<String>,
        /// The outside generator, `<environment>: <agent>`.
        generator: String,
        /// One-based line of the ledger's `external_downloaded` record of this clip.
        ledger_line: usize,
        /// The style generation the request's prompt was composed on (plan
        /// `2026-12-03-swarm-media` A1.3), as its `external_downloaded` line records it; the strict audit
        /// checks the clip against that generation. Absent in records written before
        /// generations existed, and then not written, so such records keep their exact text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
    },
    /// A clip made outside this pipeline by a generator other than Veo's API (for example
    /// Google Flow with Omni), handed in by the owner (plan
    /// `2026-12-09-grey-backdrop-ml-matting.md`, D-9). The strict audit requires its ledger
    /// line and prompt; a non-strict scratch bake may leave both `None`, and the record then
    /// says "unrecorded".
    ExternalClip {
        /// The generator, for example the service and mode.
        generator: String,
        /// The model the generator showed.
        model: String,
        /// SHA-256 of the prompt text, lowercase hex, when recorded.
        prompt_sha256: Option<String>,
        /// Why the prompt differs from the catalog's, for a documented variant.
        prompt_variant: Option<String>,
        /// SHA-256 of the start picture, if any.
        keyframe_sha256: Option<String>,
        /// SHA-256 of the end picture, if any.
        last_frame_sha256: Option<String>,
        /// The style generation the prompt was composed on, if recorded.
        style_version: Option<String>,
        /// One-based line of the ledger's hand-in record of this clip, when recorded.
        ledger_line: Option<usize>,
    },
    /// A clip committed by the original Veo work (plan 06), for which no operation was kept.
    LegacyVeo {
        /// Full SHA-1 of the commit that added the clip, lowercase hex.
        commit: String,
    },
}

impl ClipOrigin {
    /// The style generation the clip's prompt was composed on, when the origin records one.
    #[must_use]
    pub fn style_version(&self) -> Option<&str> {
        match self {
            Self::Veo { style_version, .. }
            | Self::ExternalVeo { style_version, .. }
            | Self::ExternalClip { style_version, .. } => style_version.as_deref(),
            Self::LegacyVeo { .. } => None,
        }
    }
}

/// One baked state: its clip, its frames and its origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateProvenance {
    /// File name of the clip inside the bundle's `videos` directory.
    pub clip: String,
    /// SHA-256 of the clip, lowercase hex.
    pub clip_sha256: String,
    /// First frame of the state in the atlas.
    pub start_frame: u32,
    /// Number of frames of the state in the atlas.
    pub frame_count: u32,
    /// Where the clip came from.
    pub origin: ClipOrigin,
    /// The bar colour drawn around this clip's frames, as sRGB bytes measured from the clip's
    /// own border; `None` for a centre crop or a clip that filled the square. Absent in
    /// records written before letterboxing existed.
    #[serde(default)]
    pub bar_rgb: Option<[u8; 3]>,
    /// The seam repair done on this state's frames (plan
    /// `docs/plans/2026-11-04-veo-seamless-loops.md`, D-4 and D-5); `None` for a state baked
    /// without one. Absent in records written before seam repair existed, and not written when
    /// `None`, so such records keep their exact text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seam: Option<SeamRecord>,
    /// The canonical decode of this clip (plan
    /// `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1 and D-10): the SHA-256
    /// of the raw YUV stream, the decoder and the colour conversion. Absent in records written
    /// before the canonical decode existed (their atlases were scaled by FFmpeg), and then not
    /// written, so such records keep their exact text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decode: Option<DecodeRecord>,
    /// The matte of this state's frames (plan
    /// `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-10): `Keyed` or a listed
    /// `Opaque`. `None` for a bake without a matte spec and for records written before mattes
    /// existed, whose frames are opaque; then not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte: Option<StateMatte>,
    /// Where the clip and the plate set are in the media repository (plan
    /// `2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.4), for a state baked with
    /// `--media-source`; its clip is then not looked up in the bundle's `videos` directory.
    /// Only format-4 records carry it. Absent otherwise, and then not written, so every
    /// existing record keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaReference>,
}

/// How a state's kept frames were chosen from its decoded clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameSampling {
    /// Evenly from the first frame to the last, both kept
    /// (`ffmpeg_importer::evenly_spaced_indices`): every state without a seam repair.
    Span,
    /// Evenly over one loop period, the final frame left out so that every step, the wrap from
    /// the last kept frame back to the first included, has the same length
    /// (`ffmpeg_importer::evenly_spaced_loop_indices`).
    Loop,
}

/// What the seam repair did to one looping state's kept frames (D-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamRecord {
    /// How the kept frames were chosen.
    pub sampling: FrameSampling,
    /// The scale lock's enlargement of the most enlarged kept frame (the first, for a camera
    /// push-in), in per mille; 0 when no scale lock was asked for or the zoom was under the
    /// lock's 0.5 % threshold.
    pub scale_permille: u32,
    /// How many of the last kept frames were blended toward frame 0.
    pub crossfade_frames: u8,
    /// Whether the seam asked for the scale lock. Recorded by plated bakes (format 4, plan
    /// `2026-12-09-grey-backdrop-ml-matting.md` Amendment 3 §A3.5), whose lock may measure no
    /// zoom and record `scale_permille` 0 either way; absent from opaque and keyed records,
    /// which keep their bytes, and for which a re-bake reads the lock from `scale_permille`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_lock: Option<bool>,
}

/// How the atlas was baked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakeParameters {
    /// Side of each square frame, in pixels.
    pub frame_size: u32,
    /// Playback rate, in frames per second.
    pub fps: u32,
    /// Most frames each state could keep within the texture height limit.
    pub max_frames_per_state: u32,
    /// First line of `ffmpeg -version`.
    pub ffmpeg_version: String,
    /// How each clip frame was fitted into the square. Absent in records written before
    /// letterboxing existed, which were all centre crops.
    #[serde(default)]
    pub framing: BakeFraming,
    /// The start picture a mode's clips were reframed with ([`ReframeRecord`]); absent for every
    /// atlas whose clips were not reframed, so their records keep their bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reframe: Option<ReframeRecord>,
}

/// How a mode atlas's clips were reframed (a mode's `reframe` in `media_style.ron`, plan
/// `2026-11-09-effect-visualization.md` Amendment 16): the parameters of the reframed start
/// picture ([`crate::framing::reframe_picture`]) and its bytes. The bake's own crop is
/// [`BakeFraming::ReframedLetterbox`] in `framing`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReframeRecord {
    /// Scale of the unit in the reframed picture, in thousandths.
    pub scale_permille: u32,
    /// Blend of the shrunk picture into its margin, in thousandths of the picture's height
    /// (not the bake's bar feather).
    pub picture_feather_permille: u32,
    /// SHA-256 of the reframed start picture, lowercase hex.
    pub picture_sha256: String,
    /// The reframed start picture's path in the media repository, relative to its root and
    /// `/`-separated (`raw/keyframes_g3/<slug>-<mode>_reframed_idle.png`), written when the
    /// bake was given `--media-source` (plan `2026-12-17-mode-handin-v2.md`, D-7). The
    /// repository commit is that of the atlas's slices' `media`, and `verify-media` checks
    /// `picture_sha256` there. Absent, and then neither read nor written, for a picture that
    /// is only in the bundle, so every record written before it keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// The provenance record of one atlas, `<slug>.provenance.ron`. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaProvenance {
    /// [`PROVENANCE_FORMAT_VERSION`] when written.
    pub format_version: u32,
    /// Identity (atlas name).
    pub name: String,
    /// SHA-256 of the atlas PNG, lowercase hex.
    pub atlas_sha256: String,
    /// SHA-256 of the `.flipbook.ron` manifest, lowercase hex.
    pub manifest_sha256: String,
    /// Where the atlas's PNG master is in the media repository (plan
    /// `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6; written by `masters pin`).
    /// Absent, and then neither read nor written, while the master is still `<atlas>.png`
    /// beside the record, so every record written before keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<MasterReference>,
    /// How the atlas was baked.
    pub bake: BakeParameters,
    /// Every baked state.
    pub states: BTreeMap<AnimState, StateProvenance>,
    /// Every baked morph of a mode atlas (plan `2026-11-09-effect-visualization.md` WP13).
    /// Empty, and then neither read nor written, for a default atlas, so every record written
    /// before mode atlases keeps its exact text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub morphs: BTreeMap<Morph, StateProvenance>,
    /// Every baked damaged variant (plan `2026-12-16-damaged-media-state.md`, D-1), keyed by its
    /// base state. Empty, and then neither read nor written, for every record without one, so
    /// those keep their exact text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub damaged: BTreeMap<AnimState, StateProvenance>,
    /// Set only on an interim placeholder's record (plan `2026-12-15-swarm-playable.md`, D-3):
    /// the atlas is a byte copy of the donor's verified atlas, `bake`, `states` and `morphs` are
    /// the donor's record's, and the record is [`PLACEHOLDER_PROVENANCE_FORMAT_VERSION`].
    /// Absent, and then neither read nor written, on every real record, so those keep their
    /// bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<PlaceholderRecord>,
}

/// What an interim placeholder's record says about its donor (plan
/// `2026-12-15-swarm-playable.md`, D-1 and D-3): which identity's verified atlas it shows, the
/// donor's files as they were when it was installed, and who authorised it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceholderRecord {
    /// The donor's exact catalog slug.
    pub donor: String,
    /// SHA-256 of the donor's atlas PNG, lowercase hex; equal to the record's `atlas_sha256`,
    /// since the placeholder's PNG is a byte copy.
    pub donor_atlas_sha256: String,
    /// SHA-256 of the donor's `.flipbook.ron` manifest, lowercase hex.
    pub donor_manifest_sha256: String,
    /// SHA-256 of the donor's `.provenance.ron` record, lowercase hex.
    pub donor_provenance_sha256: String,
    /// The owner answer that authorises the placeholder (e.g. `Q0223 (b)`).
    pub authority: String,
}

impl MediaProvenance {
    /// Every slice's record with its key, in key order: the states, then the damaged variants,
    /// then the morphs ([`SliceKey`]'s order).
    pub fn slices(&self) -> impl Iterator<Item = (SliceKey, &StateProvenance)> {
        let states = self
            .states
            .iter()
            .map(|(state, record)| (SliceKey::Action(*state), record));
        let damaged = self
            .damaged
            .iter()
            .map(|(state, record)| (SliceKey::Damaged(*state), record));
        let morphs = self
            .morphs
            .iter()
            .map(|(morph, record)| (SliceKey::Morph(*morph), record));
        states.chain(damaged).chain(morphs)
    }

    /// The record of the slice `key`, if the atlas has one.
    #[must_use]
    pub fn slice(&self, key: SliceKey) -> Option<&StateProvenance> {
        match key {
            SliceKey::Action(state) => self.states.get(&state),
            SliceKey::Damaged(state) => self.damaged.get(&state),
            SliceKey::Morph(morph) => self.morphs.get(&morph),
        }
    }

    /// Stores `record` as the slice `key`'s, returning the record it replaces, if any.
    pub fn insert_slice(
        &mut self,
        key: SliceKey,
        record: StateProvenance,
    ) -> Option<StateProvenance> {
        match key {
            SliceKey::Action(state) => self.states.insert(state, record),
            SliceKey::Damaged(state) => self.damaged.insert(state, record),
            SliceKey::Morph(morph) => self.morphs.insert(morph, record),
        }
    }

    /// Writes the record as pretty RON with `\n` line ends.
    ///
    /// # Errors
    /// [`ProvenanceError::Encode`] or [`ProvenanceError::Io`].
    pub fn save(&self, path: &Path) -> Result<(), ProvenanceError> {
        let text =
            ron::ser::to_string_pretty(self, PrettyConfig::default().new_line("\n".to_string()))
                .map_err(|source| ProvenanceError::Encode {
                    name: self.name.clone(),
                    source,
                })?;
        std::fs::write(path, text + "\n").map_err(|source| ProvenanceError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Reads a record.
    ///
    /// # Errors
    /// [`ProvenanceError::Io`] or [`ProvenanceError::Parse`].
    pub fn load(path: &Path) -> Result<Self, ProvenanceError> {
        let text = std::fs::read_to_string(path).map_err(|source| ProvenanceError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        ron::from_str(&text).map_err(|source| ProvenanceError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }
}

/// The provenance file of the atlas `slug` in `textures_dir`: an identity's, or its damaged
/// companion's (`<slug>.damaged`, [`crate::media::atlas_paths`]).
///
/// # Errors
/// [`ProvenanceError::InvalidSlug`] for a name that cannot name a portable file.
pub fn provenance_path(textures_dir: &Path, slug: &str) -> Result<PathBuf, ProvenanceError> {
    atlas_paths(textures_dir, slug).map_err(|_| ProvenanceError::InvalidSlug {
        slug: slug.to_string(),
    })?;
    Ok(textures_dir.join(format!("{slug}.provenance.ron")))
}

// --- Writing ---------------------------------------------------------------------------------

/// One clip to bake, with its origin.
#[derive(Debug, Clone)]
pub struct BakeClip {
    /// The state the clip shows.
    pub state: AnimState,
    /// The clip, a file directly inside the videos directory.
    pub path: PathBuf,
    /// Where it came from.
    pub origin: ClipOrigin,
}

/// Bakes `clips` into `<output_dir>/<slug>.{png,flipbook.ron}` and writes the provenance record
/// beside them, returning it.
///
/// Every clip must be a file directly inside `videos_dir` (the bundle's `videos` directory),
/// because the record names it by file name. `spec` gives the frame side in pixels, the rate in
/// frames per second and the framing, which the record keeps with each clip's bar colour.
/// Nothing is written if a clip is refused.
///
/// No state gets a seam repair; [`bake_with_provenance_and_seams`] is the same bake with one.
///
/// # Errors
/// [`ProvenanceError::ClipOutsideVideos`], [`ProvenanceError::DuplicateState`], any baking
/// error, [`ProvenanceError::FfmpegVersion`] or an I/O error.
pub fn bake_with_provenance(
    slug: &str,
    clips: &[BakeClip],
    videos_dir: &Path,
    output_dir: &Path,
    spec: FrameSpec,
) -> Result<MediaProvenance, ProvenanceError> {
    bake_with_provenance_and_seams(slug, clips, videos_dir, output_dir, spec, &BTreeMap::new())
}

/// [`bake_with_provenance`], with the seam repair `seams` names for each looping state (plan
/// `docs/plans/2026-11-04-veo-seamless-loops.md`, D-5); the record keeps what each repair did
/// ([`SeamRecord`]). A state `seams` does not name is baked exactly as without it; an entry
/// for a state no clip shows is ignored.
///
/// # Errors
/// As [`bake_with_provenance`], and [`BakerError::SeamRepairRefused`] or
/// [`BakerError::ValidationFailed`] (a seam on a state that does not loop) through
/// [`ProvenanceError::Bake`].
pub fn bake_with_provenance_and_seams(
    slug: &str,
    clips: &[BakeClip],
    videos_dir: &Path,
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
) -> Result<MediaProvenance, ProvenanceError> {
    bake_with_provenance_with_matte(slug, clips, videos_dir, output_dir, spec, seams, None)
}

/// [`bake_with_provenance_and_seams`] with matte v2: each clip is keyed as `matte` says, and the
/// record keeps each state's [`StateMatte`] (plan
/// `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-9 and D-10). `None` bakes
/// without a matte, as [`bake_with_provenance_and_seams`].
///
/// # Errors
/// As [`bake_with_provenance_and_seams`], and [`BakerError::Matte`] (through
/// [`ProvenanceError::Bake`]) for an invalid spec or a clip the matte refuses. Nothing is
/// written then.
pub fn bake_with_provenance_with_matte(
    slug: &str,
    clips: &[BakeClip],
    videos_dir: &Path,
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
    matte: Option<&MatteSpec>,
) -> Result<MediaProvenance, ProvenanceError> {
    bake_with_provenance_with_plates(
        slug,
        clips,
        (videos_dir, output_dir),
        spec,
        seams,
        (matte, None),
        None,
    )
}

/// [`bake_with_provenance_with_matte`] with pre-matted alpha plates (plan
/// `2026-12-09-grey-backdrop-ml-matting.md`, D-4): each state `plates` names skips the keyer and
/// is baked from its plate set ([`crate::plates::bake_plated_clip`]); its record holds a
/// [`StateMatte::Plates`], and a record with one is written as
/// [`PLATES_PROVENANCE_FORMAT_VERSION`].
///
/// With `media` (`--media-source`, plan Amendment 7 §A7.4) every state's record also names
/// where its clip and plate set are in the media repository ([`MediaReference`]); a record
/// with one is written as [`PLATES_PROVENANCE_FORMAT_VERSION`] too.
///
/// # Errors
/// As [`bake_with_provenance_with_matte`], and [`BakerError::Plates`] (through
/// [`ProvenanceError::Bake`]) for a refused plate set; [`ProvenanceError::MediaPathOutside`]
/// for a clip or plate set outside `media`'s checkout. Nothing is written then.
pub fn bake_with_provenance_with_plates(
    slug: &str,
    clips: &[BakeClip],
    (videos_dir, output_dir): (&Path, &Path),
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
    (matte, plates): (Option<&MatteSpec>, Option<PlatesInputs<'_>>),
    media: Option<&MediaSource>,
) -> Result<MediaProvenance, ProvenanceError> {
    let names = clip_names(clips, videos_dir)?;
    let mut slices: Vec<SliceClip> = clips
        .iter()
        .map(|clip| SliceClip {
            slot: SliceKey::Action(clip.state),
            path: clip.path.clone(),
            origin: clip.origin.clone(),
            media: None,
        })
        .collect();
    attach_media(&mut slices, media, plates)?;
    bake_named_slices(
        slug,
        &slices,
        names,
        output_dir,
        spec,
        (seams, None),
        (matte, plates),
    )
}

/// One clip of a mode atlas to bake, with its slice and origin.
#[derive(Debug, Clone)]
pub struct SliceClip {
    /// The slice the clip shows: a state in the mode, or a morph.
    pub slot: SliceKey,
    /// The clip, a file directly inside the videos directory.
    pub path: PathBuf,
    /// Where it came from.
    pub origin: ClipOrigin,
    /// Where the clip and its plate set are in the media repository, recorded as the slice's
    /// `media`; `None` for a clip that is only in the videos directory.
    pub media: Option<MediaReference>,
}

/// Sets each slice's `media` to its reference in `media`'s checkout, the plate set from
/// `plates` included; leaves every slice as it is without `media`.
///
/// # Errors
/// [`ProvenanceError::MediaPathOutside`] or [`ProvenanceError::Io`] from
/// [`MediaSource::reference`].
fn attach_media(
    slices: &mut [SliceClip],
    media: Option<&MediaSource>,
    plates: Option<PlatesInputs<'_>>,
) -> Result<(), ProvenanceError> {
    let Some(media) = media else {
        return Ok(());
    };
    for slice in slices {
        let set = plates.and_then(|plates| plates.sets.get(&slice.slot));
        slice.media = Some(media.reference(slice.slot, &slice.path, set.map(PathBuf::as_path))?);
    }
    Ok(())
}

/// Bakes the clips of a mode atlas (plan `2026-11-09-effect-visualization.md` WP13) into
/// `<output_dir>/<atlas>.{png,flipbook.ron}` and writes `<atlas>.provenance.ron` beside them, as
/// [`bake_with_provenance_and_seams`] does for a default atlas: the states go to `states`, the
/// morphs to `morphs`. `atlas` is the mode atlas's name
/// ([`crate::mode_media::ModeAtlasId::atlas_name`]).
///
/// # Errors
/// [`ProvenanceError::SliceOutsideVideos`], a slice given twice (through
/// [`ProvenanceError::Bake`]), any baking error, [`ProvenanceError::FfmpegVersion`] or an I/O
/// error. Nothing is written if a clip is refused. `reframe` is recorded in the bake
/// parameters when the mode's clips were reframed.
pub fn bake_mode_with_provenance(
    atlas: &str,
    clips: &[SliceClip],
    videos_dir: &Path,
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
    reframe: Option<ReframeRecord>,
) -> Result<MediaProvenance, ProvenanceError> {
    bake_mode_with_provenance_with_matte(
        atlas,
        clips,
        (videos_dir, output_dir),
        spec,
        (seams, reframe),
        (None, None),
        None,
    )
}

/// [`bake_mode_with_provenance`] with matte v2, as [`bake_with_provenance_with_matte`]; a
/// `per_clip` entry may name the mode atlas or a clip's stem; the slices `plates` names are
/// baked from their pre-matted alpha plates instead (plan
/// `2026-12-09-grey-backdrop-ml-matting.md`, D-4). The seam repairs and the reframe record
/// come as one pair, and so do the matte spec and the plates; `media` records each slice's
/// place in the media repository, as for [`bake_with_provenance_with_plates`], over any
/// `media` the clips carry.
///
/// # Errors
/// As [`bake_mode_with_provenance`], and [`BakerError::Matte`] (through
/// [`ProvenanceError::Bake`]) for an invalid spec or a refused clip; [`BakerError::Plates`]
/// for a refused plate set; [`ProvenanceError::MediaPathOutside`] for a clip or plate set
/// outside `media`'s checkout.
pub fn bake_mode_with_provenance_with_matte(
    atlas: &str,
    clips: &[SliceClip],
    (videos_dir, output_dir): (&Path, &Path),
    spec: FrameSpec,
    (seams, reframe): (&BTreeMap<AnimState, SeamRepair>, Option<ReframeRecord>),
    (matte, plates): (Option<&MatteSpec>, Option<PlatesInputs<'_>>),
    media: Option<&MediaSource>,
) -> Result<MediaProvenance, ProvenanceError> {
    bake_slices_with_provenance(
        atlas,
        clips,
        (videos_dir, output_dir),
        spec,
        (seams, reframe),
        (matte, plates),
        media,
    )
}

/// Bakes `clips`, one per slice and packed in the order given, into
/// `<output_dir>/<name>.{png,flipbook.ron}` and writes `<name>.provenance.ron` beside them: the
/// shared form of [`bake_mode_with_provenance_with_matte`] (a mode atlas's states and morphs)
/// and of `bake-unit-videos` with damaged clips (plan `2026-12-16-damaged-media-state.md` WP2):
/// an identity's states then their damaged variants (the packed layout), or a damaged
/// companion `<slug>.damaged` of damaged variants only (Amendment 1). Each slice keeps
/// `spec.budget.frames_per_state(clips.len())` frames, so every slice counts, damaged ones
/// included; a damaged variant takes its base state's seam repair from `seams`.
///
/// # Errors
/// As [`bake_mode_with_provenance_with_matte`]. Nothing is written if a clip is refused.
pub fn bake_slices_with_provenance(
    name: &str,
    clips: &[SliceClip],
    (videos_dir, output_dir): (&Path, &Path),
    spec: FrameSpec,
    (seams, reframe): (&BTreeMap<AnimState, SeamRepair>, Option<ReframeRecord>),
    (matte, plates): (Option<&MatteSpec>, Option<PlatesInputs<'_>>),
    media: Option<&MediaSource>,
) -> Result<MediaProvenance, ProvenanceError> {
    let atlas = name;
    let videos = canonical(videos_dir)?;
    let names = clips
        .iter()
        .map(|clip| {
            file_name_inside(&videos, &clip.path).ok_or_else(|| {
                ProvenanceError::SliceOutsideVideos {
                    slot: clip.slot,
                    clip: clip.path.clone(),
                    videos: videos_dir.to_path_buf(),
                }
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut clips = clips.to_vec();
    attach_media(&mut clips, media, plates)?;
    bake_named_slices(
        atlas,
        &clips,
        names,
        output_dir,
        spec,
        (seams, reframe),
        (matte, plates),
    )
}

/// The shared bake of [`bake_with_provenance_with_matte`],
/// [`bake_mode_with_provenance_with_matte`] and `rebake`: `names` holds each clip's file name
/// inside the videos directory, in the order of `clips`; the seam repairs and the reframe
/// record (if any) come as one pair. Each clip's `media` is recorded as its slice's.
pub(crate) fn bake_named_slices(
    name: &str,
    clips: &[SliceClip],
    names: Vec<String>,
    output_dir: &Path,
    spec: FrameSpec,
    (seams, reframe): (&BTreeMap<AnimState, SeamRepair>, Option<ReframeRecord>),
    (matte_spec, plates): (Option<&MatteSpec>, Option<PlatesInputs<'_>>),
) -> Result<MediaProvenance, ProvenanceError> {
    let ffmpeg_version = ffmpeg_version(Path::new(FFMPEG_PATH))?;
    let pairs: Vec<(SliceKey, &Path)> = clips
        .iter()
        .map(|clip| (clip.slot, clip.path.as_path()))
        .collect();
    let crate::SliceBake {
        meta,
        bar_rgb,
        seam,
        decode,
        matte,
    } = bake_slices_with_plates(name, &pairs, output_dir, spec, seams, (matte_spec, plates))?;
    let frame_size = spec.size;
    let (png, manifest) =
        atlas_paths(output_dir, name).map_err(|_| ProvenanceError::InvalidSlug {
            slug: name.to_string(),
        })?;
    let mut slices = Vec::with_capacity(clips.len());
    for (clip, clip_name) in clips.iter().zip(names) {
        let slice = meta
            .slice(clip.slot)
            .ok_or_else(|| BakerError::ValidationFailed {
                name: name.to_string(),
                reason: format!("the baked manifest has no {} slice", clip.slot),
            })?;
        let record = StateProvenance {
            clip: clip_name,
            clip_sha256: file_sha256(&clip.path)?,
            start_frame: slice.start_frame,
            frame_count: slice.frame_count,
            origin: clip.origin.clone(),
            bar_rgb: bar_rgb.get(&clip.slot).copied().flatten(),
            seam: seam.get(&clip.slot).copied().flatten(),
            decode: decode.get(&clip.slot).cloned(),
            matte: matte.get(&clip.slot).cloned().flatten(),
            media: clip.media.clone(),
        };
        slices.push((clip.slot, record));
    }
    let plated = slices.iter().any(|(_, record)| {
        matches!(record.matte, Some(StateMatte::Plates { .. }))
            || matches!(record.origin, ClipOrigin::ExternalClip { .. })
            || record.media.is_some()
    });
    let mut provenance = MediaProvenance {
        format_version: if plated {
            PLATES_PROVENANCE_FORMAT_VERSION
        } else {
            PROVENANCE_FORMAT_VERSION
        },
        name: name.to_string(),
        atlas_sha256: file_sha256(&png)?,
        manifest_sha256: file_sha256(&manifest)?,
        master: None,
        bake: BakeParameters {
            frame_size,
            fps: spec.fps,
            max_frames_per_state: u32::try_from(spec.budget.frames_per_state(clips.len()))
                .unwrap_or(u32::MAX),
            ffmpeg_version,
            framing: spec.framing,
            reframe,
        },
        states: BTreeMap::new(),
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        placeholder: None,
    };
    for (slot, record) in slices {
        provenance.insert_slice(slot, record);
    }
    provenance.save(&provenance_path(output_dir, name)?)?;
    Ok(provenance)
}

/// The file name of `path` when it is a file directly inside the canonical directory `videos`.
pub(crate) fn file_name_inside(videos: &Path, path: &Path) -> Option<String> {
    let path = std::fs::canonicalize(path).ok()?;
    let name = path.file_name()?.to_str()?.to_string();
    (path.parent() == Some(videos) && path.is_file()).then_some(name)
}

/// The file name of each clip, refusing one outside `videos_dir` or a repeated state.
fn clip_names(clips: &[BakeClip], videos_dir: &Path) -> Result<Vec<String>, ProvenanceError> {
    let videos = canonical(videos_dir)?;
    let mut seen = BTreeSet::new();
    clips
        .iter()
        .map(|clip| {
            if !seen.insert(clip.state) {
                return Err(ProvenanceError::DuplicateState { state: clip.state });
            }
            let outside = || ProvenanceError::ClipOutsideVideos {
                state: clip.state,
                clip: clip.path.clone(),
                videos: videos_dir.to_path_buf(),
            };
            let path = canonical(&clip.path)?;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(outside)?;
            if path.parent() != Some(videos.as_path()) || !path.is_file() {
                return Err(outside());
            }
            Ok(name.to_string())
        })
        .collect()
}

pub(crate) fn canonical(path: &Path) -> Result<PathBuf, ProvenanceError> {
    std::fs::canonicalize(path).map_err(|source| ProvenanceError::Io {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn file_sha256(path: &Path) -> Result<String, ProvenanceError> {
    let bytes = std::fs::read(path).map_err(|source| ProvenanceError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(sha256_hex(&bytes))
}

/// The first line of `<ffmpeg> -version`.
///
/// # Errors
/// [`ProvenanceError::FfmpegVersion`] if it cannot be run or prints nothing.
pub fn ffmpeg_version(ffmpeg: &Path) -> Result<String, ProvenanceError> {
    let failed = |reason: String| ProvenanceError::FfmpegVersion {
        path: ffmpeg.to_path_buf(),
        reason,
    };
    let output = Command::new(ffmpeg)
        .arg("-version")
        .output()
        .map_err(|error| failed(error.to_string()))?;
    if !output.status.success() {
        return Err(failed(format!("exit status {}", output.status)));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .ok_or_else(|| failed("it printed no version".into()))
}

/// The origin of a clip with SHA-256 `clip_sha256` that the ledger downloaded for `slug`'s
/// `state`: the last such `downloaded` line, with the model, prompt and pictures of the request
/// whose operation produced it, or the last such `external_downloaded` line of a handed-in
/// clip ([`ClipOrigin::ExternalVeo`]), whichever is later. `None` if the ledger never recorded
/// these bytes for that clip.
#[must_use]
pub fn veo_origin_from_ledger(
    ledger: &[NumberedRecord],
    slug: &str,
    state: AnimState,
    clip_sha256: &str,
) -> Option<ClipOrigin> {
    slice_origin_from_ledger(ledger, slug, SliceKey::Action(state), clip_sha256)
}

/// [`veo_origin_from_ledger`] for any slice of `slug`'s default atlas: a state's clip as
/// there, a damaged variant's from the last `external_downloaded` line of its slot and bytes
/// (plan `2026-12-16-damaged-media-state.md` §5.3; a `downloaded` line names a state, never a
/// damaged variant). `None` for a morph, or if the ledger never recorded these bytes for the
/// slice.
#[must_use]
pub fn slice_origin_from_ledger(
    ledger: &[NumberedRecord],
    slug: &str,
    slot: SliceKey,
    clip_sha256: &str,
) -> Option<ClipOrigin> {
    let (line, operation) =
        ledger
            .iter()
            .rev()
            .find_map(|numbered| match &numbered.record.event {
                LedgerEvent::Downloaded {
                    slug: s,
                    state: st,
                    sha256,
                    operation,
                    ..
                } if s == slug && SliceKey::Action(*st) == slot && sha256 == clip_sha256 => {
                    Some((numbered.line, Some(operation.clone())))
                }
                LedgerEvent::ExternalDownloaded {
                    slug: s,
                    slot: st,
                    sha256,
                    ..
                } if s == slug && *st == slot && sha256 == clip_sha256 => {
                    Some((numbered.line, None))
                }
                _ => None,
            })?;
    let Some(operation) = operation else {
        return ledger
            .iter()
            .find(|numbered| numbered.line == line)
            .and_then(|numbered| external_origin(&numbered.record.event, line));
    };
    match started_request(ledger, &operation)? {
        LedgerEvent::RequestStarted {
            model,
            prompt_sha256,
            keyframe_sha256,
            last_frame_sha256,
            style_version,
            ..
        } => Some(ClipOrigin::Veo {
            model: model.clone(),
            operation,
            prompt_sha256: prompt_sha256.clone(),
            keyframe_sha256: keyframe_sha256.clone(),
            last_frame_sha256: last_frame_sha256.clone(),
            ledger_line: line,
            style_version: style_version.clone(),
        }),
        _ => None,
    }
}

/// The origin that an `external_downloaded` event on ledger line `line` gives its clip: a
/// [`ClipOrigin::ExternalVeo`] for a Veo clip (hand-in v1), a [`ClipOrigin::ExternalClip`]
/// citing the line for another generator's clip (hand-in v2). `None` for any other event.
#[must_use]
pub fn external_origin(event: &LedgerEvent, line: usize) -> Option<ClipOrigin> {
    match event {
        LedgerEvent::ExternalDownloaded {
            model,
            operation,
            prompt_sha256,
            prompt_variant,
            keyframe_sha256,
            last_frame_sha256,
            generator_environment,
            generator_agent,
            style_version,
            generator,
            ..
        } => {
            let described = format!("{generator_environment}: {generator_agent}");
            Some(match generator {
                ClipGenerator::Veo => ClipOrigin::ExternalVeo {
                    model: model.clone(),
                    operation: operation.clone(),
                    prompt_sha256: prompt_sha256.clone(),
                    prompt_variant: prompt_variant.clone(),
                    keyframe_sha256: keyframe_sha256.clone(),
                    last_frame_sha256: last_frame_sha256.clone(),
                    generator: described,
                    ledger_line: line,
                    style_version: style_version.clone(),
                },
                ClipGenerator::Other => ClipOrigin::ExternalClip {
                    generator: described,
                    model: model.clone(),
                    prompt_sha256: Some(prompt_sha256.clone()),
                    prompt_variant: prompt_variant.clone(),
                    keyframe_sha256: keyframe_sha256.clone(),
                    last_frame_sha256: last_frame_sha256.clone(),
                    style_version: style_version.clone(),
                    ledger_line: Some(line),
                },
            })
        }
        _ => None,
    }
}

/// The origin of a clip with SHA-256 `clip_sha256` that the ledger downloaded under any
/// subject: the last `downloaded` or `effect_clip_downloaded` line of these bytes and the
/// request whose operation produced it. Effect clips (plan
/// `2026-11-09-effect-visualization.md` §6.4, written by `asset_baker effect-veo`) are found by
/// their bytes alone. `None` if the ledger never downloaded these bytes.
#[must_use]
pub fn veo_origin_by_clip_sha256(
    ledger: &[NumberedRecord],
    clip_sha256: &str,
) -> Option<ClipOrigin> {
    let found = ledger
        .iter()
        .rev()
        .find_map(|numbered| match &numbered.record.event {
            LedgerEvent::Downloaded {
                slug,
                state,
                sha256,
                ..
            } if sha256 == clip_sha256 => Some(Err((slug.clone(), *state))),
            LedgerEvent::EffectClipDownloaded {
                sha256, operation, ..
            } if sha256 == clip_sha256 => Some(Ok((numbered.line, operation.clone()))),
            _ => None,
        })?;
    let (line, operation) = match found {
        Ok(effect) => effect,
        Err((slug, state)) => return veo_origin_from_ledger(ledger, &slug, state, clip_sha256),
    };
    match started_request(ledger, &operation)? {
        LedgerEvent::EffectClipRequestStarted {
            model,
            prompt_sha256,
            keyframe_sha256,
            ..
        } => Some(ClipOrigin::Veo {
            model: model.clone(),
            operation,
            prompt_sha256: prompt_sha256.clone(),
            keyframe_sha256: keyframe_sha256.clone(),
            last_frame_sha256: None,
            ledger_line: line,
            style_version: None,
        }),
        _ => None,
    }
}

/// The origin of a mode clip with SHA-256 `clip_sha256` that the ledger downloaded for
/// `slug`'s `slot` in mode `stance` (`mode_clip_downloaded`), with the model, prompt and
/// pictures of the request whose operation produced it. `None` if the ledger never downloaded
/// these bytes for that clip.
#[must_use]
pub fn veo_origin_of_mode_clip(
    ledger: &[NumberedRecord],
    slug: &str,
    stance: &str,
    slot: SliceKey,
    clip_sha256: &str,
) -> Option<ClipOrigin> {
    let (line, operation) =
        ledger
            .iter()
            .rev()
            .find_map(|numbered| match &numbered.record.event {
                LedgerEvent::ModeClipDownloaded {
                    slug: s,
                    stance: m,
                    slot: k,
                    sha256,
                    operation,
                    ..
                } if s == slug && m == stance && *k == slot && sha256 == clip_sha256 => {
                    Some((numbered.line, operation.clone()))
                }
                _ => None,
            })?;
    match started_request(ledger, &operation)? {
        LedgerEvent::ModeClipRequestStarted {
            model,
            prompt_sha256,
            keyframe_sha256,
            last_frame_sha256,
            style_version,
            ..
        } => Some(ClipOrigin::Veo {
            model: model.clone(),
            operation,
            prompt_sha256: prompt_sha256.clone(),
            keyframe_sha256: keyframe_sha256.clone(),
            last_frame_sha256: last_frame_sha256.clone(),
            ledger_line: line,
            style_version: style_version.clone(),
        }),
        _ => None,
    }
}

/// The origin of a mode clip with SHA-256 `clip_sha256` handed in for `slug`'s `slot` in mode
/// `stance` (plan `2026-12-17-mode-handin-v2.md`, D-3): the last
/// `external_mode_clip_downloaded` line of these bytes for that slot, as the
/// [`ClipOrigin::ExternalClip`] that [`external_mode_origin`] makes of it. `None` if the ledger
/// never recorded these bytes for that slot by hand-in.
#[must_use]
pub fn external_origin_of_mode_clip(
    ledger: &[NumberedRecord],
    slug: &str,
    stance: &str,
    slot: SliceKey,
    clip_sha256: &str,
) -> Option<ClipOrigin> {
    ledger
        .iter()
        .rev()
        .find_map(|numbered| match &numbered.record.event {
            LedgerEvent::ExternalModeClipDownloaded {
                slug: s,
                stance: m,
                slot: k,
                sha256,
                ..
            } if s == slug && m == stance && *k == slot && sha256 == clip_sha256 => {
                external_mode_origin(&numbered.record.event, numbered.line)
            }
            _ => None,
        })
}

/// The origin that an `external_mode_clip_downloaded` event on ledger line `line` gives its
/// clip: a [`ClipOrigin::ExternalClip`] citing the line, with the line's generator, model,
/// prompt hash, pictures and style generation. `None` for any other event.
#[must_use]
pub fn external_mode_origin(event: &LedgerEvent, line: usize) -> Option<ClipOrigin> {
    match event {
        LedgerEvent::ExternalModeClipDownloaded {
            model,
            generator_environment,
            generator_agent,
            prompt_sha256,
            style_version,
            keyframe_sha256,
            last_frame_sha256,
            ..
        } => Some(ClipOrigin::ExternalClip {
            generator: format!("{generator_environment}: {generator_agent}"),
            model: model.clone(),
            prompt_sha256: Some(prompt_sha256.clone()),
            prompt_variant: None,
            keyframe_sha256: Some(keyframe_sha256.clone()),
            last_frame_sha256: last_frame_sha256.clone(),
            style_version: Some(style_version.clone()),
            ledger_line: Some(line),
        }),
        _ => None,
    }
}

/// The `request_started` (or `effect_clip_request_started`, `mode_clip_request_started`) event
/// of the request whose operation the ledger named `operation`.
fn started_request<'a>(ledger: &'a [NumberedRecord], operation: &str) -> Option<&'a LedgerEvent> {
    let request_id = ledger
        .iter()
        .find_map(|numbered| match &numbered.record.event {
            LedgerEvent::OperationNamed {
                operation: named,
                request_id,
                ..
            }
            | LedgerEvent::EffectClipOperationNamed {
                operation: named,
                request_id,
                ..
            }
            | LedgerEvent::ModeClipOperationNamed {
                operation: named,
                request_id,
                ..
            } if named == operation => Some(request_id.as_str()),
            _ => None,
        })?;
    ledger
        .iter()
        .map(|numbered| &numbered.record.event)
        .find(|event| {
            matches!(event, LedgerEvent::RequestStarted { request_id: started, .. }
            | LedgerEvent::EffectClipRequestStarted { request_id: started, .. }
            | LedgerEvent::ModeClipRequestStarted { request_id: started, .. }
            if started == request_id)
        })
}

// --- The required set ------------------------------------------------------------------------

/// How an identity of the required set is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tier {
    /// Needed for the Phase 8 exit: everything a player fields or builds in the skirmish.
    Required,
    /// Added by the expansion batches, required once added.
    Expansion,
}

/// One identity the strict audit requires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredIdentity {
    /// Exact catalog slug.
    pub slug: String,
    /// Its tier.
    pub tier: Tier,
}

/// The identities `audit-media --strict` requires to be verified (`media/required_set.ron`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredSet {
    /// [`REQUIRED_SET_FORMAT_VERSION`].
    pub format_version: u32,
    /// The identities, each once.
    pub identities: Vec<RequiredIdentity>,
}

impl RequiredSet {
    /// A set of `identities` at the current format version, not checked against a catalog.
    #[must_use]
    pub fn new(identities: Vec<RequiredIdentity>) -> Self {
        Self {
            format_version: REQUIRED_SET_FORMAT_VERSION,
            identities,
        }
    }

    /// Reads the set at `path` and checks it against `catalog`.
    ///
    /// # Errors
    /// [`ProvenanceError::Io`], or as [`Self::from_ron_str`].
    pub fn load(path: &Path, catalog: &UnitCatalog) -> Result<Self, ProvenanceError> {
        let text = std::fs::read_to_string(path).map_err(|source| ProvenanceError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text, &path.display().to_string(), catalog)
    }

    /// Parses a set and checks it against `catalog`.
    ///
    /// # Errors
    /// [`ProvenanceError::RequiredSetInvalid`] for malformed RON, another format version, an
    /// empty list, a repeated slug or a slug the catalog does not hold exactly.
    pub fn from_ron_str(text: &str, catalog: &UnitCatalog) -> Result<Self, ProvenanceError> {
        Self::parse(text, "<string>", catalog)
    }

    fn parse(
        text: &str,
        source_name: &str,
        catalog: &UnitCatalog,
    ) -> Result<Self, ProvenanceError> {
        let invalid = |reason: String| ProvenanceError::RequiredSetInvalid {
            source_name: source_name.to_string(),
            reason,
        };
        let set: Self = ron::from_str(text).map_err(|error| invalid(error.to_string()))?;
        if set.format_version != REQUIRED_SET_FORMAT_VERSION {
            return Err(invalid(format!(
                "format_version {} is not {REQUIRED_SET_FORMAT_VERSION}",
                set.format_version
            )));
        }
        if set.identities.is_empty() {
            return Err(invalid("it lists no identity".into()));
        }
        let mut seen = BTreeSet::new();
        for identity in &set.identities {
            if !seen.insert(identity.slug.as_str()) {
                return Err(invalid(format!("'{}' is listed twice", identity.slug)));
            }
            if catalog.get_by_slug(&identity.slug).is_none() {
                return Err(invalid(format!(
                    "'{}' is not a catalog identity",
                    identity.slug
                )));
            }
        }
        Ok(set)
    }

    /// The tier of `slug`, if the set lists it.
    #[must_use]
    pub fn tier_of(&self, slug: &str) -> Option<Tier> {
        self.identities
            .iter()
            .find(|identity| identity.slug == slug)
            .map(|identity| identity.tier)
    }
}

// --- Verification ----------------------------------------------------------------------------

/// Why an identity's installed media is not `Verified`. Each names what to fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason")]
pub enum UnverifiedReason {
    /// No `<slug>.provenance.ron` exists.
    ProvenanceMissing,
    /// The provenance file cannot be read or parsed.
    ProvenanceUnreadable {
        /// The error.
        message: String,
    },
    /// The record is for another identity or format version.
    ProvenanceMismatch {
        /// What differs.
        message: String,
    },
    /// The record's `master` citation is malformed ([`crate::masters::master_problem`]; plan
    /// `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6). The cited master itself is
    /// checked by `verify-media`, which has the media repository.
    MasterCitationInvalid {
        /// What is wrong.
        message: String,
    },
    /// The atlas PNG's bytes differ from the recorded hash.
    AtlasHashMismatch {
        /// Recorded SHA-256.
        recorded: String,
        /// SHA-256 of the file now.
        actual: String,
    },
    /// The manifest's bytes differ from the recorded hash.
    ManifestHashMismatch {
        /// Recorded SHA-256.
        recorded: String,
        /// SHA-256 of the file now.
        actual: String,
    },
    /// A recorded clip name is not a plain file name.
    ClipNameInvalid {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// The recorded name.
        clip: String,
    },
    /// A recorded clip cannot be read.
    ClipUnreadable {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// The recorded name.
        clip: String,
        /// The error.
        message: String,
    },
    /// A clip's bytes differ from the recorded hash.
    ClipHashMismatch {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// The recorded name.
        clip: String,
        /// Recorded SHA-256.
        recorded: String,
        /// SHA-256 of the file now.
        actual: String,
    },
    /// The identity publishes a state that the atlas or the record lacks.
    PublishedActionMissing {
        /// The state.
        state: AnimState,
    },
    /// The manifest lists a state the record does not account for.
    UnrecordedAction {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
    },
    /// The record lists a state the manifest lacks.
    RecordedActionMissingFromAtlas {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
    },
    /// A state's frame range in the manifest differs from the record.
    FrameRangeMismatch {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
    },
    /// Two states' frame ranges overlap.
    SharedFrameRange {
        /// The slices.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize_pair")]
        slots: [SliceKey; 2],
    },
    /// Two states were baked from the same clip bytes.
    SharedClip {
        /// The slices.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize_pair")]
        slots: [SliceKey; 2],
    },
    /// A frame of the state's range is a frame of the concept atlas.
    ConceptFrames {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
    },
    /// A `LegacyVeo` origin does not name a full commit hash.
    InvalidLegacyCommit {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// The recorded value.
        commit: String,
    },
    /// A `Veo` origin cannot be checked because no ledger was supplied.
    LedgerNotSupplied {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
    },
    /// The cited ledger line is not the `downloaded` record of this clip.
    LedgerLineMismatch {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// The cited line.
        line: usize,
        /// What is wrong with it.
        message: String,
    },
    /// The ledger records a review rejection of these clip bytes, not withdrawn since.
    RejectedInReview {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
    },
    /// A slice of a mode atlas does not match its record or the ledger: its clip is unreadable
    /// or differs from the record, or its cited ledger line is not that clip's
    /// `mode_clip_downloaded` line.
    ModeClipMismatch {
        /// The slice.
        #[serde(serialize_with = "crate::manifest::slice_name::serialize")]
        slot: SliceKey,
        /// What is wrong.
        message: String,
    },
    /// The ledger rejected these mode clip bytes in review and never withdrew the rejection
    /// (`mode_clip_rejected` without a later `mode_clip_rejection_withdrawn`).
    ModeClipRejected {
        /// The slice.
        #[serde(serialize_with = "crate::manifest::slice_name::serialize")]
        slot: SliceKey,
    },
    /// A `Veo` origin's end frame (`last_frame_sha256`) differs from the one the request's
    /// `request_started` line recorded.
    LastFrameMismatch {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// The provenance record's value.
        recorded: Option<String>,
        /// The ledger's value, `None` also when the request's line was not found.
        requested: Option<String>,
    },
    /// A clip whose origin names a style generation does not carry it (plan
    /// `2026-12-03-swarm-media` A1.3): the generation is not registered, the request's ledger
    /// line records another one, or the texts it sent lack the generation's sentence or terms.
    StyleGenerationMismatch {
        /// The state, or the mode atlas slice, as text.
        slice: String,
        /// The generation the origin names.
        style_version: String,
        /// What differs.
        message: String,
    },
    /// An `ExternalClip` origin that cannot be verified (plan
    /// `2026-12-09-grey-backdrop-ml-matting.md`, D-9): no ledger line or no prompt is recorded
    /// (a scratch bake's `--external-origin`). A recorded one is checked against its
    /// `external_downloaded` line like an `ExternalVeo` origin ([`Self::LedgerLineMismatch`]).
    ExternalClipUnverified {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// Why.
        message: String,
    },
    /// A plated state's tool or alpha source is not accepted, or its parameters are not
    /// today's (P-8).
    PlatesNotAccepted {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// Why.
        message: String,
    },
    /// A state's `media` reference is malformed (plan Amendment 7 §A7.5 (1),
    /// [`reference_problem`]), or no media repository is declared for it.
    MediaReferenceInvalid {
        /// The state, or the mode atlas slice, as text.
        state: String,
        /// What is wrong.
        message: String,
    },
    /// A state's matte disagrees with the alpha route of the style generation its clip was
    /// asked on (`media_style.ron` `routes`, plan `2026-12-09-grey-backdrop-ml-matting` D-6):
    /// for example a grey clip baked opaque, or a plated state whose clip names no generation
    /// with the plates route.
    RouteMismatch {
        /// The slice: a state, or a state's damaged variant.
        #[serde(serialize_with = "crate::manifest::slice_label::serialize")]
        slot: SliceKey,
        /// What differs.
        message: String,
    },
    /// An interim placeholder's donor files are not the ones it was installed from (plan
    /// `2026-12-15-swarm-playable.md`, D-3): the donor's atlas, manifest or record changed, or
    /// the placeholder's recorded atlas is not the donor's. Re-run `placeholders install`.
    PlaceholderDonorChanged {
        /// The donor.
        donor: String,
        /// What differs.
        message: String,
    },
    /// An interim placeholder's donor does not audit `Verified` (D-1 rule 1).
    PlaceholderDonorUnverified {
        /// The donor.
        donor: String,
    },
    /// An interim placeholder's record is not listed with its donor, under a grant of the
    /// record's authority, in `media/interim_placeholders.ron`, or no list was supplied.
    PlaceholderNotListed {
        /// The donor the record names.
        donor: String,
    },
    /// An interim placeholder's manifest is not its donor's with only `name` changed (D-1
    /// rule 3).
    PlaceholderManifestDiffers {
        /// The donor.
        donor: String,
        /// What differs.
        message: String,
    },
    /// A damaged companion (`<slug>.damaged`, plan `2026-12-16-damaged-media-state.md`
    /// Amendment 1) does not load, or does not fit its identity's atlas
    /// ([`FlipbookAtlasMeta::validate_companion`]).
    CompanionInvalid {
        /// Why.
        message: String,
    },
}

impl std::fmt::Display for UnverifiedReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProvenanceMissing => write!(f, "no provenance file"),
            Self::ProvenanceUnreadable { message } => write!(f, "provenance unreadable: {message}"),
            Self::ProvenanceMismatch { message } => write!(f, "provenance mismatch: {message}"),
            Self::MasterCitationInvalid { message } => write!(f, "master citation: {message}"),
            Self::CompanionInvalid { message } => write!(f, "damaged companion: {message}"),
            Self::AtlasHashMismatch { .. } => write!(f, "atlas bytes differ from the record"),
            Self::ManifestHashMismatch { .. } => write!(f, "manifest bytes differ from the record"),
            Self::ClipNameInvalid { slot, clip } => {
                write!(f, "{}: clip name '{clip}' is not a file name", slot.label())
            }
            Self::ClipUnreadable {
                slot,
                clip,
                message,
            } => write!(f, "{}: clip '{clip}' unreadable: {message}", slot.label()),
            Self::ClipHashMismatch { slot, clip, .. } => {
                write!(f, "{}: clip '{clip}' differs from the record", slot.label())
            }
            Self::PublishedActionMissing { state } => {
                write!(f, "{state:?} is published but has no baked clip")
            }
            Self::UnrecordedAction { slot } => {
                write!(f, "{} is in the manifest but not in the record", slot.label())
            }
            Self::RecordedActionMissingFromAtlas { slot } => {
                write!(f, "{} is in the record but not in the manifest", slot.label())
            }
            Self::FrameRangeMismatch { slot } => {
                write!(f, "{}: frame range differs from the record", slot.label())
            }
            Self::SharedFrameRange { slots } => {
                write!(f, "{} and {} share frames", slots[0].label(), slots[1].label())
            }
            Self::SharedClip { slots } => {
                write!(f, "{} and {} come from one clip", slots[0].label(), slots[1].label())
            }
            Self::ConceptFrames { slot } => {
                write!(f, "{} contains frames of the concept atlas", slot.label())
            }
            Self::InvalidLegacyCommit { slot, commit } => {
                write!(f, "{}: '{commit}' is not a full commit hash", slot.label())
            }
            Self::LedgerNotSupplied { slot } => {
                write!(
                    f,
                    "{}: Veo origin, but no ledger was supplied (--ledger)", slot.label()
                )
            }
            Self::LedgerLineMismatch {
                slot,
                line,
                message,
            } => write!(f, "{}: ledger line {line}: {message}", slot.label()),
            Self::RejectedInReview { slot } => {
                write!(f, "{}: the clip was rejected in review and not withdrawn", slot.label())
            }
            Self::ModeClipMismatch { slot, message } => write!(f, "{slot}: {message}"),
            Self::ModeClipRejected { slot } => {
                write!(f, "{slot}: the clip was rejected in review and not withdrawn")
            }
            Self::LastFrameMismatch {
                slot,
                recorded,
                requested,
            } => write!(
                f,
                "{}: the recorded end frame {recorded:?} differs from the request's {requested:?}", slot.label()
            ),
            Self::StyleGenerationMismatch {
                slice,
                style_version,
                message,
            } => write!(f, "{slice}: style generation '{style_version}': {message}"),
            Self::ExternalClipUnverified { slot, message } => {
                write!(f, "{}: external clip unverified: {message}", slot.label())
            }
            Self::PlatesNotAccepted { slot, message } => {
                write!(f, "{}: P-8: {message}", slot.label())
            }
            Self::RouteMismatch { slot, message } => {
                write!(f, "{}: alpha route: {message}", slot.label())
            }
            Self::MediaReferenceInvalid { state, message } => {
                write!(f, "{state}: media reference: {message}")
            }
            Self::PlaceholderDonorChanged { donor, message } => {
                write!(f, "placeholder of '{donor}': donor changed: {message}")
            }
            Self::PlaceholderDonorUnverified { donor } => {
                write!(f, "placeholder of '{donor}': the donor is not verified")
            }
            Self::PlaceholderNotListed { donor } => write!(
                f,
                "placeholder of '{donor}': not listed with that donor and authority in the placeholder list"
            ),
            Self::PlaceholderManifestDiffers { donor, message } => {
                write!(f, "placeholder of '{donor}': manifest differs: {message}")
            }
        }
    }
}

/// What [`verify_provenance`] checks an identity against.
#[derive(Debug, Clone, Copy)]
pub struct VerifyContext<'a> {
    /// The bundle's `textures` directory.
    pub textures_dir: &'a Path,
    /// The bundle's `videos` directory.
    pub videos_dir: &'a Path,
    /// The states the simulation can publish for the identity.
    pub published: &'a [AnimState],
    /// The ledger, if supplied.
    pub ledger: Option<&'a [NumberedRecord]>,
    /// BLAKE3 hashes of the RGBA bytes of every frame of the concept atlas.
    pub concept_frames: &'a BTreeSet<[u8; 32]>,
    /// The registered style generations (`media_style.ron`), which a clip whose origin names
    /// one is checked against; without them such a clip is unverified.
    pub styles: Option<&'a StyleGenerations>,
    /// The `plates` block of `media_style.ron`, whose accepted tools a plated state's tool and
    /// alpha source must be among (P-8); without it a plated state is unverified.
    pub plates: Option<&'a crate::plates::PlatesSpec>,
    /// The `routes` of `media_style.ron` (D-6): each state's matte must agree with the route
    /// of the generation its clip was asked on. Without them no state is checked for its route.
    pub routes: Option<&'a BTreeMap<String, crate::plates::AlphaRoute>>,
    /// The declared media repository (`media/media_repository.ron`); without it no state's
    /// `media` reference is well formed.
    pub media_repository: Option<&'a MediaRepository>,
    /// The interim placeholder list (`media/interim_placeholders.ron`, plan
    /// `2026-12-15-swarm-playable.md` D-2); without it no placeholder record is listed.
    pub placeholders: Option<&'a crate::placeholders::PlaceholderList>,
}

/// What [`verify_provenance_verdict`] found: every reason the identity's media is not
/// verified, and the placeholder part of its record, if it is an interim placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceVerdict {
    /// Every reason; empty when the record passed every check.
    pub reasons: Vec<UnverifiedReason>,
    /// The record's [`MediaProvenance::placeholder`], when it was read. A record with it and
    /// no reasons is an interim placeholder, never `Verified` (plan
    /// `2026-12-15-swarm-playable.md`, D-3).
    pub placeholder: Option<PlaceholderRecord>,
}

/// Every reason why `media` of `slug` is not verified; empty when it passed every check. An
/// empty list for an interim placeholder's record still does not make it `Verified`: callers
/// that grade media use [`verify_provenance_verdict`], which says whether it is one.
#[must_use]
pub fn verify_provenance(
    slug: &str,
    media: &LoadedUnitMedia,
    context: &VerifyContext<'_>,
) -> Vec<UnverifiedReason> {
    verify_provenance_verdict(slug, media, context).reasons
}

/// Every reason why `media` of `slug` is not verified, and whether its record is an interim
/// placeholder's. See the module docs. A placeholder's record is checked like a real one,
/// except that its clips' ledger lines are matched against its donor, and
/// [`check_placeholder`] checks the donor's files, the manifest and the list.
#[must_use]
pub fn verify_provenance_verdict(
    slug: &str,
    media: &LoadedUnitMedia,
    context: &VerifyContext<'_>,
) -> ProvenanceVerdict {
    let failed = |reason| ProvenanceVerdict {
        reasons: vec![reason],
        placeholder: None,
    };
    let path = match provenance_path(context.textures_dir, slug) {
        Ok(path) => path,
        Err(error) => {
            return failed(UnverifiedReason::ProvenanceUnreadable {
                message: error.to_string(),
            })
        }
    };
    if !path.is_file() {
        return failed(UnverifiedReason::ProvenanceMissing);
    }
    let provenance = match MediaProvenance::load(&path) {
        Ok(provenance) => provenance,
        Err(error) => {
            return failed(UnverifiedReason::ProvenanceUnreadable {
                message: error.to_string(),
            })
        }
    };
    let mut reasons = Vec::new();
    check_identity(slug, &provenance, &mut reasons);
    // A placeholder's clips were downloaded for its donor, so their ledger lines name it.
    let origin_slug = provenance
        .placeholder
        .as_ref()
        .map_or(slug, |placeholder| placeholder.donor.as_str());
    if let Some(placeholder) = &provenance.placeholder {
        check_placeholder(slug, &provenance, placeholder, context, &mut reasons);
    }
    check_files(slug, &provenance, context.textures_dir, &mut reasons);
    check_actions(
        &provenance,
        &media.metadata,
        context.published,
        &mut reasons,
    );
    check_sharing(&provenance, &mut reasons);
    check_concept_frames(&provenance, media, context.concept_frames, &mut reasons);
    check_slices(origin_slug, &provenance, context, &mut reasons);
    ProvenanceVerdict {
        reasons,
        placeholder: provenance.placeholder,
    }
}

/// The identity part of an atlas name and whether it names a damaged companion:
/// `("marine", true)` for `marine.damaged`, `("marine", false)` for `marine`.
fn split_companion(atlas: &str) -> (&str, bool) {
    atlas
        .strip_suffix(crate::manifest::DAMAGED_COMPANION_SUFFIX)
        .map_or((atlas, false), |identity| (identity, true))
}

/// Every reason why the damaged companion `<slug>.damaged` of the catalog identity `slug`
/// (plan `2026-12-16-damaged-media-state.md`, Amendment 1) is not verified, and whether its
/// record is an interim placeholder's. A companion is checked as [`verify_provenance_verdict`]
/// checks an identity, with three differences: it publishes no state of its own (each of its
/// damaged slices is checked against the identity's atlas by
/// [`FlipbookAtlasMeta::validate_companion`], reported as
/// [`UnverifiedReason::CompanionInvalid`]); its clips' ledger lines name the identity's slug
/// (a hand-in records `<slug>_damaged` against `slug`); and a placeholder companion is listed
/// by its identity's entry and copies its donor's companion. `context.published` is not read.
#[must_use]
pub fn verify_companion_verdict(slug: &str, context: &VerifyContext<'_>) -> ProvenanceVerdict {
    let atlas = crate::manifest::damaged_companion_name(slug);
    let failed = |reason| ProvenanceVerdict {
        reasons: vec![reason],
        placeholder: None,
    };
    let unreadable = |message: String| failed(UnverifiedReason::ProvenanceUnreadable { message });
    let path = match provenance_path(context.textures_dir, &atlas) {
        Ok(path) if path.is_file() => path,
        Ok(_) => return failed(UnverifiedReason::ProvenanceMissing),
        Err(error) => return unreadable(error.to_string()),
    };
    let provenance = match MediaProvenance::load(&path) {
        Ok(provenance) => provenance,
        Err(error) => return unreadable(error.to_string()),
    };
    let media = match crate::media::load_companion_media(context.textures_dir, slug, None) {
        Ok(media) => media,
        Err(error) => {
            return failed(UnverifiedReason::CompanionInvalid {
                message: error.to_string(),
            })
        }
    };
    let mut reasons = Vec::new();
    match crate::media::read_unit_manifest(context.textures_dir, slug) {
        Ok(identity) => {
            if let Err(error) = media.metadata.validate_companion(&identity.metadata) {
                reasons.push(UnverifiedReason::CompanionInvalid {
                    message: error.to_string(),
                });
            }
        }
        Err(error) => reasons.push(UnverifiedReason::CompanionInvalid {
            message: format!("its identity's manifest: {error}"),
        }),
    }
    check_identity(&atlas, &provenance, &mut reasons);
    let origin_slug = provenance
        .placeholder
        .as_ref()
        .map_or(slug, |placeholder| split_companion(&placeholder.donor).0);
    if let Some(placeholder) = &provenance.placeholder {
        check_placeholder(&atlas, &provenance, placeholder, context, &mut reasons);
    }
    check_files(&atlas, &provenance, context.textures_dir, &mut reasons);
    check_actions(&provenance, &media.metadata, &[], &mut reasons);
    check_sharing(&provenance, &mut reasons);
    check_concept_frames(&provenance, &media, context.concept_frames, &mut reasons);
    check_slices(origin_slug, &provenance, context, &mut reasons);
    ProvenanceVerdict {
        reasons,
        placeholder: provenance.placeholder,
    }
}

/// The per-slice checks of a record whose clips' ledger lines name `origin_slug`: the clip
/// (or its media reference), its origin, its plates, its route and its style generation.
fn check_slices(
    origin_slug: &str,
    provenance: &MediaProvenance,
    context: &VerifyContext<'_>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    for (slot, record) in provenance.slices() {
        check_clip(
            slot,
            record,
            (context.videos_dir, context.media_repository.is_some()),
            reasons,
        );
        check_origin(origin_slug, slot, record, context.ledger, reasons);
        check_plates(slot, record, context.plates, reasons);
        if let Some(routes) = context.routes {
            check_route(slot, record, routes, reasons);
        }
        if let Some(ledger) = context.ledger {
            if let Some((style_version, message)) =
                style_problem(ledger, (slot, &record.origin), context.styles)
            {
                reasons.push(UnverifiedReason::StyleGenerationMismatch {
                    slice: slot.label(),
                    style_version,
                    message,
                });
            }
        }
    }
}

/// The placeholder checks of plan `2026-12-15-swarm-playable.md` D-3 for the record of `slug`:
/// the donor's files hash as recorded and its atlas is this one's; the two manifests are equal
/// but for `name`; and the list names `slug` with this donor in a grant of the record's
/// authority (Amendment 2). That the donor itself audits
/// `Verified` is checked by the audit, which grades every identity
/// ([`crate::media_audit::audit_media`]).
fn check_placeholder(
    slug: &str,
    provenance: &MediaProvenance,
    placeholder: &PlaceholderRecord,
    context: &VerifyContext<'_>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    let donor = placeholder.donor.clone();
    // A placeholder's damaged companion `<slug>.damaged` copies its donor's `<donor>.damaged`
    // and is listed by its identity's entry (damaged-media plan Amendment 1 A1.4).
    let (own_identity, own_companion) = split_companion(slug);
    let (donor_identity, donor_companion) = split_companion(&donor);
    let listed = own_companion == donor_companion
        && context.placeholders.is_some_and(|list| {
            list.donor_of(own_identity) == Some(donor_identity)
                && list
                    .grant_of(own_identity)
                    .is_some_and(|grant| grant.authority == placeholder.authority)
        });
    if !listed {
        reasons.push(UnverifiedReason::PlaceholderNotListed {
            donor: donor.clone(),
        });
    }
    let changed = |message: String| UnverifiedReason::PlaceholderDonorChanged {
        donor: donor.clone(),
        message,
    };
    if placeholder.donor_atlas_sha256 != provenance.atlas_sha256 {
        reasons.push(changed("the recorded atlas is not the donor's".to_string()));
    }
    let (Ok((donor_png, donor_manifest)), Ok(donor_record)) = (
        atlas_paths(context.textures_dir, &donor),
        provenance_path(context.textures_dir, &donor),
    ) else {
        reasons.push(changed("the donor cannot name a file".to_string()));
        return;
    };
    let actual = |path: &Path| file_sha256(path).unwrap_or_else(|error| error.to_string());
    for (what, path, recorded) in [
        ("atlas", &donor_png, &placeholder.donor_atlas_sha256),
        (
            "manifest",
            &donor_manifest,
            &placeholder.donor_manifest_sha256,
        ),
        (
            "record",
            &donor_record,
            &placeholder.donor_provenance_sha256,
        ),
    ] {
        if actual(path) != *recorded {
            reasons.push(changed(format!(
                "its {what} differs from the recorded hash"
            )));
        }
    }
    let (Ok((_, own_manifest)), true) = (
        atlas_paths(context.textures_dir, slug),
        donor_manifest.is_file(),
    ) else {
        return;
    };
    if let Some(message) = manifest_difference(&own_manifest, &donor_manifest, slug) {
        reasons.push(UnverifiedReason::PlaceholderManifestDiffers { donor, message });
    }
}

/// Why the manifest at `own` is not the one at `donor` with only `name` set to `slug`; `None`
/// when it is (D-1 rule 3). Compared as parsed manifests, so that the check does not depend on
/// how either file was formatted.
fn manifest_difference(own: &Path, donor: &Path, slug: &str) -> Option<String> {
    let own = match FlipbookAtlasMeta::load_from_ron(own) {
        Ok(meta) => meta,
        Err(error) => return Some(format!("its own manifest does not load: {error}")),
    };
    let mut expected = match FlipbookAtlasMeta::load_from_ron(donor) {
        Ok(meta) => meta,
        Err(error) => return Some(format!("the donor's manifest does not load: {error}")),
    };
    expected.name = slug.to_string();
    (own != expected).then(|| "a field other than `name` differs".to_string())
}

/// The texts a clip's request sent and the generation its ledger line records: `(recorded
/// generation, prompt, negative prompt)`, for the origin's start line (a `Veo` origin) or its
/// `external_downloaded` line (an `ExternalVeo` origin, or an `ExternalClip` origin that cites
/// one); `None` when the line is not found or none is cited.
fn sent_texts<'a>(
    ledger: &'a [NumberedRecord],
    origin: &ClipOrigin,
) -> Option<(Option<&'a str>, &'a str, Option<&'a str>)> {
    match origin {
        ClipOrigin::Veo { operation, .. } => match started_request(ledger, operation)? {
            LedgerEvent::RequestStarted {
                style_version,
                prompt,
                parameters,
                ..
            }
            | LedgerEvent::ModeClipRequestStarted {
                style_version,
                prompt,
                parameters,
                ..
            } => Some((
                style_version.as_deref(),
                prompt,
                parameters.negative_prompt.as_deref(),
            )),
            _ => None,
        },
        ClipOrigin::ExternalVeo { ledger_line, .. }
        | ClipOrigin::ExternalClip {
            ledger_line: Some(ledger_line),
            ..
        } => ledger
            .iter()
            .find(|numbered| numbered.line == *ledger_line)
            .and_then(|numbered| match &numbered.record.event {
                LedgerEvent::ExternalDownloaded {
                    style_version,
                    prompt,
                    negative_prompt,
                    ..
                } => Some((
                    style_version.as_deref(),
                    prompt.as_str(),
                    negative_prompt.as_deref(),
                )),
                LedgerEvent::ExternalModeClipDownloaded {
                    style_version,
                    prompt,
                    ..
                } => Some((Some(style_version.as_str()), prompt.as_str(), None)),
                _ => None,
            }),
        ClipOrigin::LegacyVeo { .. } | ClipOrigin::ExternalClip { .. } => None,
    }
}

/// Why a clip of slice `slot` whose origin names a style generation does not carry it, as `(generation,
/// message)`; `None` when it does or when the origin names none (such a record is checked
/// exactly as before generations existed). See [`UnverifiedReason::StyleGenerationMismatch`].
fn style_problem(
    ledger: &[NumberedRecord],
    (slot, origin): (SliceKey, &ClipOrigin),
    styles: Option<&StyleGenerations>,
) -> Option<(String, String)> {
    let named = match origin {
        ClipOrigin::Veo { style_version, .. }
        | ClipOrigin::ExternalVeo { style_version, .. }
        | ClipOrigin::ExternalClip { style_version, .. } => style_version.as_deref()?,
        ClipOrigin::LegacyVeo { .. } => return None,
    };
    let problem = |message: String| Some((named.to_string(), message));
    let Some(styles) = styles else {
        return problem("no media style was supplied to check it against".to_string());
    };
    let Some((recorded, prompt, negative)) = sent_texts(ledger, origin) else {
        return problem("the clip's request line was not found in the ledger".to_string());
    };
    if recorded != Some(named) {
        return problem(format!("the ledger line records {recorded:?}"));
    }
    styles
        .check_sent(named, slot.base_state(), prompt, negative)
        .err()
        .and_then(|error| problem(error.to_string()))
}

fn check_identity(slug: &str, provenance: &MediaProvenance, reasons: &mut Vec<UnverifiedReason>) {
    if let Some(message) = master_problem(provenance) {
        reasons.push(UnverifiedReason::MasterCitationInvalid { message });
    }
    if provenance.name != slug {
        reasons.push(UnverifiedReason::ProvenanceMismatch {
            message: format!("it is for '{}'", provenance.name),
        });
    }
    let placeholder = provenance.placeholder.is_some();
    let version = provenance.format_version;
    if placeholder != (version == PLACEHOLDER_PROVENANCE_FORMAT_VERSION) {
        reasons.push(UnverifiedReason::ProvenanceMismatch {
            message: if placeholder {
                format!("a placeholder's record is format {PLACEHOLDER_PROVENANCE_FORMAT_VERSION}, not {version}")
            } else {
                format!("format {PLACEHOLDER_PROVENANCE_FORMAT_VERSION} is a placeholder's, but the record names no donor")
            },
        });
    } else if !(OLDEST_PROVENANCE_FORMAT_VERSION..=PLACEHOLDER_PROVENANCE_FORMAT_VERSION)
        .contains(&version)
    {
        reasons.push(UnverifiedReason::ProvenanceMismatch {
            message: format!("format_version {version}"),
        });
    }
}

fn check_files(
    slug: &str,
    provenance: &MediaProvenance,
    textures_dir: &Path,
    reasons: &mut Vec<UnverifiedReason>,
) {
    let Ok((png, manifest)) = atlas_paths(textures_dir, slug) else {
        return;
    };
    let actual = |path: &Path| file_sha256(path).unwrap_or_else(|error| error.to_string());
    let png_actual = actual(&png);
    if png_actual != provenance.atlas_sha256 {
        reasons.push(UnverifiedReason::AtlasHashMismatch {
            recorded: provenance.atlas_sha256.clone(),
            actual: png_actual,
        });
    }
    let manifest_actual = actual(&manifest);
    if manifest_actual != provenance.manifest_sha256 {
        reasons.push(UnverifiedReason::ManifestHashMismatch {
            recorded: provenance.manifest_sha256.clone(),
            actual: manifest_actual,
        });
    }
}

fn check_actions(
    provenance: &MediaProvenance,
    meta: &FlipbookAtlasMeta,
    published: &[AnimState],
    reasons: &mut Vec<UnverifiedReason>,
) {
    for state in published {
        if !provenance.states.contains_key(state) || !meta.actions.contains_key(state) {
            reasons.push(UnverifiedReason::PublishedActionMissing { state: *state });
        }
    }
    for (slot, _) in meta.slices() {
        if provenance.slice(slot).is_none() {
            reasons.push(UnverifiedReason::UnrecordedAction { slot });
        }
    }
    for (slot, record) in provenance.slices() {
        match meta.slice(slot) {
            None => {
                reasons.push(UnverifiedReason::RecordedActionMissingFromAtlas { slot });
            }
            Some(slice)
                if slice.start_frame != record.start_frame
                    || slice.frame_count != record.frame_count =>
            {
                reasons.push(UnverifiedReason::FrameRangeMismatch { slot });
            }
            Some(_) => {}
        }
    }
    let ranges: Vec<(SliceKey, u32, u32)> = meta
        .slices()
        .map(|(slot, slice)| {
            let end = slice.start_frame.saturating_add(slice.frame_count);
            (slot, slice.start_frame, end)
        })
        .collect();
    for (index, (a, a_start, a_end)) in ranges.iter().enumerate() {
        for (b, b_start, b_end) in ranges.iter().skip(index + 1) {
            if a_start < b_end && b_start < a_end {
                reasons.push(UnverifiedReason::SharedFrameRange { slots: [*a, *b] });
            }
        }
    }
}

fn check_sharing(provenance: &MediaProvenance, reasons: &mut Vec<UnverifiedReason>) {
    let records: Vec<(SliceKey, &StateProvenance)> = provenance.slices().collect();
    for (index, (a, first)) in records.iter().enumerate() {
        for (b, second) in records.iter().skip(index + 1) {
            if first.clip_sha256 == second.clip_sha256 || first.clip == second.clip {
                reasons.push(UnverifiedReason::SharedClip { slots: [*a, *b] });
            }
        }
    }
}

/// BLAKE3 hash of the RGBA bytes of each frame of `media`, in strip order.
#[must_use]
pub fn frame_hashes(media: &LoadedUnitMedia) -> Vec<[u8; 32]> {
    let frame_bytes = usize::try_from(media.metadata.frame_width)
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::try_from(media.metadata.frame_height).unwrap_or(usize::MAX))
        .saturating_mul(4)
        .max(1);
    media
        .rgba
        .chunks(frame_bytes)
        .map(|frame| *blake3::hash(frame).as_bytes())
        .collect()
}

fn check_concept_frames(
    provenance: &MediaProvenance,
    media: &LoadedUnitMedia,
    concept_frames: &BTreeSet<[u8; 32]>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    if concept_frames.is_empty() {
        return;
    }
    let frames = frame_hashes(media);
    for (slot, slice) in media.metadata.slices() {
        if provenance.slice(slot).is_none() {
            continue;
        }
        let start = usize::try_from(slice.start_frame).unwrap_or(usize::MAX);
        let count = usize::try_from(slice.frame_count).unwrap_or(0);
        if frames
            .iter()
            .skip(start)
            .take(count)
            .any(|hash| concept_frames.contains(hash))
        {
            reasons.push(UnverifiedReason::ConceptFrames { slot });
        }
    }
}

/// The state's clip: a plain file name, and either its well-formed `media` reference (whose
/// contents `verify-media` checks) or its bytes in `videos_dir`, which must hash as recorded.
/// `repository_declared` says whether a media repository is declared.
fn check_clip(
    slot: SliceKey,
    record: &StateProvenance,
    (videos_dir, repository_declared): (&Path, bool),
    reasons: &mut Vec<UnverifiedReason>,
) {
    let mut components = Path::new(&record.clip).components();
    let plain = matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    );
    if !plain {
        reasons.push(UnverifiedReason::ClipNameInvalid {
            slot,
            clip: record.clip.clone(),
        });
        return;
    }
    if record.media.is_some() {
        if let Some(message) = reference_problem(record, repository_declared) {
            reasons.push(UnverifiedReason::MediaReferenceInvalid {
                state: slot.label(),
                message,
            });
        }
        return;
    }
    match file_sha256(&videos_dir.join(&record.clip)) {
        Err(error) => reasons.push(UnverifiedReason::ClipUnreadable {
            slot,
            clip: record.clip.clone(),
            message: error.to_string(),
        }),
        Ok(actual) if actual != record.clip_sha256 => {
            reasons.push(UnverifiedReason::ClipHashMismatch {
                slot,
                clip: record.clip.clone(),
                recorded: record.clip_sha256.clone(),
                actual,
            });
        }
        Ok(_) => {}
    }
}

/// The alpha route rule (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-6): the state's
/// matte must be the one the route of its clip's style generation asks for (`Opaque`: no
/// matte or an `Opaque` one; `Keyed`: `Keyed`; `Plates`: `Plates`), and a plated state's clip
/// must name a generation whose route is `Plates`. A clip that names no generation, or one
/// without a route, is not checked otherwise: such records predate the routes.
fn check_route(
    slot: SliceKey,
    record: &StateProvenance,
    routes: &BTreeMap<String, crate::plates::AlphaRoute>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    use crate::plates::AlphaRoute;
    let generation = record.origin.style_version();
    let route = generation.and_then(|id| routes.get(id).map(|route| (id, *route)));
    let plated = matches!(record.matte, Some(StateMatte::Plates { .. }));
    let message = match route {
        None if plated => Some(format!(
            "baked from plates, but its clip names {} with no plates route",
            generation.map_or_else(
                || "no style generation".to_string(),
                |id| format!("style generation '{id}'")
            )
        )),
        None => None,
        Some((id, route)) => {
            let agrees = match route {
                AlphaRoute::Opaque => {
                    matches!(record.matte, None | Some(StateMatte::Opaque { .. }))
                }
                AlphaRoute::Keyed => matches!(
                    record.matte,
                    Some(StateMatte::Keyed { .. } | StateMatte::LegacyV2(_))
                ),
                AlphaRoute::Plates => plated,
            };
            (!agrees).then(|| {
                format!(
                    "style generation '{id}' has the route {route:?}, but the state was baked {}",
                    matte_kind(record.matte.as_ref())
                )
            })
        }
    };
    if let Some(message) = message {
        reasons.push(UnverifiedReason::RouteMismatch { slot, message });
    }
}

/// How a state was matted, in words, for [`check_route`]'s messages.
fn matte_kind(matte: Option<&StateMatte>) -> &'static str {
    match matte {
        None => "without a matte (opaque)",
        Some(StateMatte::Opaque { .. }) => "opaque",
        Some(StateMatte::Keyed { .. }) => "keyed",
        Some(StateMatte::LegacyV2(_)) => "keyed (a format-2 record)",
        Some(StateMatte::Plates { .. }) => "from plates",
    }
}

/// P-8 (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-4): a plated state's tool and alpha
/// source must be accepted by the `plates` spec, and its parameters must be today's.
fn check_plates(
    slot: SliceKey,
    record: &StateProvenance,
    spec: Option<&crate::plates::PlatesSpec>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    let Some(StateMatte::Plates {
        tool,
        alpha_source,
        params_sha256,
        ..
    }) = &record.matte
    else {
        return;
    };
    let Some(spec) = spec else {
        reasons.push(UnverifiedReason::PlatesNotAccepted {
            slot,
            message: "no plates spec was supplied to check the tool against".into(),
        });
        return;
    };
    if !spec.accepts(tool, alpha_source) {
        reasons.push(UnverifiedReason::PlatesNotAccepted {
            slot,
            message: format!(
                "tool {} {} with alpha source {} is not in plates.accepted_tools",
                tool.id, tool.version, alpha_source.id
            ),
        });
    }
    let now = spec.params_sha256();
    if *params_sha256 != now {
        reasons.push(UnverifiedReason::PlatesNotAccepted {
            slot,
            message: format!("baked with plates parameters {params_sha256}, today's are {now}"),
        });
    }
}

fn check_origin(
    slug: &str,
    slot: SliceKey,
    record: &StateProvenance,
    ledger: Option<&[NumberedRecord]>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    match &record.origin {
        ClipOrigin::LegacyVeo { commit } => {
            let full_hash = commit.len() == 40
                && commit
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !full_hash {
                reasons.push(UnverifiedReason::InvalidLegacyCommit {
                    slot,
                    commit: commit.clone(),
                });
            }
        }
        ClipOrigin::ExternalVeo { ledger_line, .. } => {
            check_external_origin(slug, slot, record, *ledger_line, ledger, reasons);
        }
        ClipOrigin::ExternalClip {
            prompt_sha256,
            ledger_line,
            ..
        } => match (ledger_line, prompt_sha256) {
            (Some(line), Some(_)) => {
                check_external_origin(slug, slot, record, *line, ledger, reasons);
            }
            (None, _) => reasons.push(UnverifiedReason::ExternalClipUnverified {
                slot,
                message: "no ledger line records the hand-in".to_string(),
            }),
            (Some(_), None) => reasons.push(UnverifiedReason::ExternalClipUnverified {
                slot,
                message: "the prompt was not recorded".to_string(),
            }),
        },
        ClipOrigin::Veo {
            operation,
            last_frame_sha256,
            ledger_line,
            ..
        } => {
            let Some(ledger) = ledger else {
                reasons.push(UnverifiedReason::LedgerNotSupplied { slot });
                return;
            };
            let mismatch = |message: &str| UnverifiedReason::LedgerLineMismatch {
                slot,
                line: *ledger_line,
                message: message.to_string(),
            };
            match ledger.iter().find(|numbered| numbered.line == *ledger_line) {
                None => reasons.push(mismatch("no such line")),
                Some(numbered) => {
                    let problem = match slot {
                        SliceKey::Action(state) => {
                            downloaded_problem(&numbered.record, slug, state, operation, record)
                        }
                        // A `downloaded` line names a state, never a damaged variant or a
                        // morph, so it cannot record this slice's clip.
                        SliceKey::Damaged(_) | SliceKey::Morph(_) => {
                            Some("it recorded another clip")
                        }
                    };
                    if let Some(problem) = problem {
                        reasons.push(mismatch(problem));
                    }
                }
            }
            let requested = match started_request(ledger, operation) {
                Some(LedgerEvent::RequestStarted {
                    last_frame_sha256, ..
                }) => last_frame_sha256.clone(),
                _ => None,
            };
            if requested != *last_frame_sha256 {
                reasons.push(UnverifiedReason::LastFrameMismatch {
                    slot,
                    recorded: last_frame_sha256.clone(),
                    requested,
                });
            }
            if slot_rejection_stands(ledger, slug, slot, &record.clip_sha256) {
                reasons.push(UnverifiedReason::RejectedInReview { slot });
            }
        }
    }
}

/// [`rejection_stands`] for a slice: the ledger's review lines name a state, so only an
/// action's clip can have a standing rejection there; a damaged variant's cannot yet.
fn slot_rejection_stands(
    ledger: &[NumberedRecord],
    slug: &str,
    slot: SliceKey,
    sha256: &str,
) -> bool {
    match slot {
        SliceKey::Action(state) => rejection_stands(ledger, slug, state, sha256),
        SliceKey::Damaged(_) | SliceKey::Morph(_) => false,
    }
}

/// Whether the ledger's last review word on the clip bytes `sha256` of `slug`'s `state` is a
/// rejection: a `rejected_in_review` line with no later `rejection_withdrawn` line for the same
/// bytes (the unit counterpart of [`mode_clip_rejection_stands`]).
#[must_use]
pub fn rejection_stands(
    ledger: &[NumberedRecord],
    slug: &str,
    state: AnimState,
    sha256: &str,
) -> bool {
    let mut stands = false;
    for numbered in ledger {
        match &numbered.record.event {
            LedgerEvent::RejectedInReview {
                slug: s,
                state: st,
                sha256: h,
                ..
            } if s == slug && *st == state && h == sha256 => stands = true,
            LedgerEvent::RejectionWithdrawn {
                slug: s,
                state: st,
                sha256: h,
                ..
            } if s == slug && *st == state && h == sha256 => stands = false,
            _ => {}
        }
    }
    stands
}

/// The checks of an [`ClipOrigin::ExternalVeo`] origin, and of an [`ClipOrigin::ExternalClip`]
/// origin that cites a line (hand-in v2): the cited line must be the `external_downloaded`
/// record of exactly these clip bytes for `slug`'s `state`, the origin must say what that line
/// says ([`external_origin`], which also tells the two generators apart), and no reviewer may
/// have rejected the bytes.
fn check_external_origin(
    slug: &str,
    slot: SliceKey,
    record: &StateProvenance,
    ledger_line: usize,
    ledger: Option<&[NumberedRecord]>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    let Some(ledger) = ledger else {
        reasons.push(UnverifiedReason::LedgerNotSupplied { slot });
        return;
    };
    let mismatch = |message: &str| UnverifiedReason::LedgerLineMismatch {
        slot,
        line: ledger_line,
        message: message.to_string(),
    };
    let problem = match ledger.iter().find(|numbered| numbered.line == ledger_line) {
        None => Some("no such line"),
        Some(numbered) => match &numbered.record.event {
            LedgerEvent::ExternalDownloaded {
                slug: s,
                slot: st,
                sha256,
                ..
            } => {
                // The line names a slice: a state's or a damaged variant's clip.
                if s != slug || *st != slot {
                    Some("it recorded another clip")
                } else if *sha256 != record.clip_sha256 {
                    Some("it recorded other bytes")
                } else if external_origin(&numbered.record.event, ledger_line).as_ref()
                    != Some(&record.origin)
                {
                    Some("the origin differs from the line's model, prompt, pictures or generator")
                } else {
                    None
                }
            }
            _ => Some("not an external_downloaded record"),
        },
    };
    if let Some(problem) = problem {
        reasons.push(mismatch(problem));
    }
    if slot_rejection_stands(ledger, slug, slot, &record.clip_sha256) {
        reasons.push(UnverifiedReason::RejectedInReview { slot });
    }
}

/// Whether the ledger's last review word on the mode clip bytes `sha256` of `slug`'s `slot` in
/// mode `stance` is a rejection: a `mode_clip_rejected` line with no later
/// `mode_clip_rejection_withdrawn` line for the same bytes.
#[must_use]
pub fn mode_clip_rejection_stands(
    ledger: &[NumberedRecord],
    slug: &str,
    stance: &str,
    slot: SliceKey,
    sha256: &str,
) -> bool {
    let mut stands = false;
    for numbered in ledger {
        match &numbered.record.event {
            LedgerEvent::ModeClipRejected {
                slug: s,
                stance: m,
                slot: k,
                sha256: h,
                ..
            } if s == slug && m == stance && *k == slot && h == sha256 => stands = true,
            LedgerEvent::ModeClipRejectionWithdrawn {
                slug: s,
                stance: m,
                slot: k,
                sha256: h,
                ..
            } if s == slug && m == stance && *k == slot && h == sha256 => stands = false,
            _ => {}
        }
    }
    stands
}

/// What [`verify_mode_provenance`] checks a mode atlas against.
#[derive(Debug, Clone, Copy)]
pub struct ModeVerifyContext<'a> {
    /// The bundle's `textures` directory.
    pub textures_dir: &'a Path,
    /// The bundle's `videos` directory.
    pub videos_dir: &'a Path,
    /// The ledger, if supplied.
    pub ledger: Option<&'a [NumberedRecord]>,
    /// The registered style generations, as [`VerifyContext::styles`].
    pub styles: Option<&'a StyleGenerations>,
    /// The declared media repository, as [`VerifyContext::media_repository`].
    pub media_repository: Option<&'a MediaRepository>,
    /// The `routes` of `media_style.ron`, as [`VerifyContext::routes`]: each slice's matte must
    /// agree with the route of the generation its clip was asked on (a g3 mode slice is
    /// plated; plan `2026-12-17-mode-handin-v2.md`, D-3). Without them no slice is checked for
    /// its route.
    pub routes: Option<&'a BTreeMap<String, crate::plates::AlphaRoute>>,
    /// Whether the atlas is a retained interim placeholder (`mode_atlases` of
    /// `media/interim_placeholders.ron`; owner decision of 2026-12-16): its clips left the
    /// bundle with `assets/videos/`, so a slice without a `media` reference is not hashed
    /// against `videos_dir`. Its caller reports those clips as unchecked
    /// ([`retained_clips`]); every other check still runs.
    pub clips_retained: bool,
}

/// The clips of `record` that a retained mode atlas's audit cannot check: every slice without a
/// `media` reference, as `<slot> '<clip>' (sha256 <hash>)`, in slice order.
#[must_use]
pub fn retained_clips(record: &MediaProvenance) -> Vec<String> {
    record
        .slices()
        .filter(|(_, slice)| slice.media.is_none())
        .map(|(slot, slice)| format!("{slot} '{}' (sha256 {})", slice.clip, slice.clip_sha256))
        .collect()
}

/// Every reason why the mode atlas of `slug` in mode `stance` (`<slug>-<mode>`, plan
/// `2026-11-09-effect-visualization.md` WP13) is not verified; empty when it is. The record
/// must be the atlas's own and match its atlas and manifest bytes. Every slice, state or morph,
/// must match its installed clip (unless [`ModeVerifyContext::clips_retained`]) or name a
/// well-formed media reference, and cite the clip's ledger line: a `Veo` origin its
/// `mode_clip_downloaded` line, an `ExternalClip` origin its `external_mode_clip_downloaded`
/// line ([`external_mode_origin`]); the ledger must not hold a standing rejection of the clip
/// ([`mode_clip_rejection_stands`]), and with [`ModeVerifyContext::routes`] each slice's matte
/// must agree with its generation's alpha route.
#[must_use]
pub fn verify_mode_provenance(
    slug: &str,
    stance: &str,
    context: &ModeVerifyContext<'_>,
) -> Vec<UnverifiedReason> {
    let atlas = crate::mode_media::ModeAtlasId { slug, stance }.atlas_name();
    let loaded = provenance_path(context.textures_dir, &atlas)
        .map_err(|error| error.to_string())
        .and_then(|path| MediaProvenance::load(&path).map_err(|error| error.to_string()));
    let provenance = match loaded {
        Ok(provenance) => provenance,
        Err(message) => return vec![UnverifiedReason::ProvenanceUnreadable { message }],
    };
    let mut reasons = Vec::new();
    check_identity(&atlas, &provenance, &mut reasons);
    check_files(&atlas, &provenance, context.textures_dir, &mut reasons);
    for (slot, record) in provenance.slices() {
        check_mode_slice(slug, stance, slot, record, context, &mut reasons);
    }
    reasons
}

/// The checks of one slice of a mode atlas ([`verify_mode_provenance`]).
fn check_mode_slice(
    slug: &str,
    stance: &str,
    slot: SliceKey,
    record: &StateProvenance,
    context: &ModeVerifyContext<'_>,
    reasons: &mut Vec<UnverifiedReason>,
) {
    let mismatch = |message: String| UnverifiedReason::ModeClipMismatch { slot, message };
    if record.media.is_some() {
        if let Some(message) = reference_problem(record, context.media_repository.is_some()) {
            reasons.push(UnverifiedReason::MediaReferenceInvalid {
                state: slot.to_string(),
                message,
            });
        }
    } else if !context.clips_retained {
        match file_sha256(&context.videos_dir.join(&record.clip)) {
            Ok(actual) if actual == record.clip_sha256 => {}
            Ok(_) => reasons.push(mismatch(format!(
                "clip '{}' differs from the record",
                record.clip
            ))),
            Err(error) => reasons.push(mismatch(error.to_string())),
        }
    }
    let Some(ledger) = context.ledger else {
        reasons.push(mismatch("no ledger was supplied (--ledger)".into()));
        return;
    };
    if let Some(message) = mode_origin_problem(ledger, (slug, stance, slot), record) {
        reasons.push(mismatch(message));
        if !matches!(
            record.origin,
            ClipOrigin::Veo { .. }
                | ClipOrigin::ExternalClip {
                    ledger_line: Some(_),
                    ..
                }
        ) {
            return;
        }
    }
    if let Some(routes) = context.routes {
        check_route(slot, record, routes, reasons);
    }
    if mode_clip_rejection_stands(ledger, slug, stance, slot, &record.clip_sha256) {
        reasons.push(UnverifiedReason::ModeClipRejected { slot });
    }
    if let Some((style_version, message)) =
        style_problem(ledger, (slot, &record.origin), context.styles)
    {
        reasons.push(UnverifiedReason::StyleGenerationMismatch {
            slice: slot.to_string(),
            style_version,
            message,
        });
    }
}

/// Why a mode slice's origin does not cite its clip's ledger line, or `None` when it does: a
/// [`ClipOrigin::Veo`] origin must cite the slot's `mode_clip_downloaded` line of the clip's
/// bytes; an [`ClipOrigin::ExternalClip`] origin must cite the slot's
/// `external_mode_clip_downloaded` line of those bytes and say what that line says
/// ([`external_mode_origin`]). Any other origin, and an `ExternalClip` that cites no line (a
/// scratch bake), cannot ship.
fn mode_origin_problem(
    ledger: &[NumberedRecord],
    (slug, stance, slot): (&str, &str, SliceKey),
    record: &StateProvenance,
) -> Option<String> {
    let line_of = |wanted: usize| ledger.iter().find(|numbered| numbered.line == wanted);
    let same_clip = |s: &String, m: &String, k: SliceKey, sha256: &String| {
        s == slug && m == stance && k == slot && *sha256 == record.clip_sha256
    };
    match &record.origin {
        ClipOrigin::Veo { ledger_line, .. } => {
            let downloaded = line_of(*ledger_line).is_some_and(|numbered| {
                matches!(&numbered.record.event, LedgerEvent::ModeClipDownloaded {
                    slug: s, stance: m, slot: k, sha256, ..
                } if same_clip(s, m, *k, sha256))
            });
            (!downloaded).then(|| {
                format!("ledger line {ledger_line} is not this clip's mode_clip_downloaded line")
            })
        }
        ClipOrigin::ExternalClip {
            ledger_line: Some(ledger_line),
            ..
        } => {
            let Some(numbered) = line_of(*ledger_line).filter(|numbered| {
                matches!(&numbered.record.event, LedgerEvent::ExternalModeClipDownloaded {
                    slug: s, stance: m, slot: k, sha256, ..
                } if same_clip(s, m, *k, sha256))
            }) else {
                return Some(format!(
                    "ledger line {ledger_line} is not this clip's external_mode_clip_downloaded line"
                ));
            };
            (external_mode_origin(&numbered.record.event, *ledger_line).as_ref()
                != Some(&record.origin))
            .then(|| {
                format!(
                    "the origin differs from ledger line {ledger_line}'s model, prompt, pictures or generator"
                )
            })
        }
        ClipOrigin::ExternalClip {
            ledger_line: None, ..
        } => Some("a handed-in mode clip must cite its external_mode_clip_downloaded line".into()),
        ClipOrigin::ExternalVeo { .. } | ClipOrigin::LegacyVeo { .. } => Some(
            "a mode clip must have a Veo origin or cite its external_mode_clip_downloaded line"
                .into(),
        ),
    }
}

/// Why `record` is not the `downloaded` line of this clip, or `None` if it is.
fn downloaded_problem(
    record: &LedgerRecord,
    slug: &str,
    state: AnimState,
    operation: &str,
    provenance: &StateProvenance,
) -> Option<&'static str> {
    let LedgerEvent::Downloaded {
        slug: s,
        state: st,
        operation: op,
        sha256,
        ..
    } = &record.event
    else {
        return Some("not a downloaded record");
    };
    if s != slug || *st != state {
        Some("it downloaded another clip")
    } else if op != operation {
        Some("it names another operation")
    } else if *sha256 != provenance.clip_sha256 {
        Some("it downloaded other bytes")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_round_trips_through_ron() -> Result<(), Box<dyn std::error::Error>> {
        let record = MediaProvenance {
            format_version: PROVENANCE_FORMAT_VERSION,
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            placeholder: None,
            name: "probe".into(),
            atlas_sha256: "a".repeat(64),
            manifest_sha256: "b".repeat(64),
            master: None,
            bake: BakeParameters {
                frame_size: 8,
                fps: 15,
                max_frames_per_state: 2,
                ffmpeg_version: "ffmpeg version probe".into(),
                framing: BakeFraming::Letterbox {
                    feather_permille: 30,
                },
                reframe: None,
            },
            states: BTreeMap::from([(
                AnimState::Idle,
                StateProvenance {
                    clip: "probe_idle.mp4".into(),
                    clip_sha256: "c".repeat(64),
                    start_frame: 0,
                    frame_count: 2,
                    origin: ClipOrigin::Veo {
                        model: "m".into(),
                        operation: "o".into(),
                        prompt_sha256: "d".repeat(64),
                        keyframe_sha256: Some("e".repeat(64)),
                        last_frame_sha256: Some("e".repeat(64)),
                        ledger_line: 3,
                        style_version: Some("g2".into()),
                    },
                    bar_rgb: Some([44, 48, 74]),
                    seam: Some(SeamRecord {
                        sampling: FrameSampling::Loop,
                        scale_permille: 61,
                        scale_lock: None,
                        crossfade_frames: 2,
                    }),
                    decode: None,
                    matte: Some(StateMatte::Keyed {
                        spec_sha256: "f".repeat(64),
                        key_oklab_milli: [660, 271, -49],
                        noise_milli: 9,
                        coverage_permille: 320,
                    }),
                    media: None,
                },
            )]),
        };
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("probe.provenance.ron");
        record.save(&path)?;
        assert_eq!(MediaProvenance::load(&path)?, record);
        let unpinned = std::fs::read_to_string(&path)?;
        assert!(!unpinned.contains("master"), "{unpinned}");

        // A master citation (plan `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6)
        // round-trips, and the identity check refuses a malformed one.
        let mut pinned = record;
        pinned.master = Some(MasterReference {
            commit: "0".repeat(40),
            path: "masters/textures/probe.png".into(),
        });
        pinned.save(&path)?;
        assert_eq!(MediaProvenance::load(&path)?, pinned);
        let mut reasons = Vec::new();
        check_identity("probe", &pinned, &mut reasons);
        assert!(reasons.is_empty(), "{reasons:?}");
        pinned.master = Some(MasterReference {
            commit: "0".repeat(40),
            path: "masters/textures/other.png".into(),
        });
        check_identity("probe", &pinned, &mut reasons);
        assert!(
            matches!(
                &reasons[..],
                [UnverifiedReason::MasterCitationInvalid { .. }]
            ),
            "{reasons:?}"
        );
        Ok(())
    }

    /// A state of a clip asked on `generation` (none for a legacy clip), with `matte`.
    fn routed_state(generation: Option<&str>, matte: Option<StateMatte>) -> StateProvenance {
        StateProvenance {
            clip: "probe_idle.mp4".into(),
            clip_sha256: String::new(),
            start_frame: 0,
            frame_count: 1,
            origin: match generation {
                Some(id) => ClipOrigin::ExternalClip {
                    generator: "g".into(),
                    model: "m".into(),
                    prompt_sha256: None,
                    prompt_variant: None,
                    keyframe_sha256: None,
                    last_frame_sha256: None,
                    style_version: Some(id.into()),
                    ledger_line: None,
                },
                None => ClipOrigin::LegacyVeo {
                    commit: String::new(),
                },
            },
            bar_rgb: None,
            seam: None,
            matte,
            decode: None,
            media: None,
        }
    }

    /// A plated matte of plate set `id`, every figure zero.
    fn plated(id: &str) -> StateMatte {
        StateMatte::Plates {
            plates_sha256: format!("{id}{}", "0".repeat(48)),
            plate_set_id: id.into(),
            tool: Box::new(crate::plates::record::PlateTool {
                id: "tool".into(),
                version: "1".into(),
                tree_sha256: "a".repeat(64),
                lock_sha256: None,
            }),
            alpha_source: Box::new(crate::plates::record::AlphaSourceRecord {
                id: "source".into(),
                models: Vec::new(),
                seed_mask_sha256: None,
            }),
            params_sha256: "b".repeat(64),
            backdrop_srgb8: [128, 128, 128],
            checks: crate::plates::checks::PlatesChecks {
                backdrop_delta_srgb8: 0,
                noise_milli: 0,
                cut_subject_ppm: 0,
                cut_subject_region: None,
                stray_veil_ppm: 0,
                stray_veil_region: None,
                far_transparent_ppm: 0,
                kept_backdrop_ppm: 0,
                coverage_min_permille: 0,
                coverage_max_permille: 0,
                core_hole: None,
            },
            model_input_sha256: None,
            algorithm_version: None,
        }
    }

    /// A plated state of `probe_idle.mp4` on generation `g3`, with a well-formed reference.
    fn referenced_state() -> StateProvenance {
        let mut state = routed_state(Some("g3"), Some(plated("0123456789abcdef")));
        state.media = Some(MediaReference {
            commit: "c".repeat(40),
            clip: "raw/videos_g3/probe_idle.mp4".into(),
            plates: Some("plates/g3/probe_idle/0123456789abcdef".into()),
            plates_record_sha256: Some("d".repeat(64)),
        });
        state
    }

    /// A change to a reference in a test.
    type Change = fn(&mut MediaReference);

    #[test]
    fn a_well_formed_reference_passes_and_each_malformed_field_is_named() {
        let good = referenced_state();
        assert_eq!(reference_problem(&good, true), None);
        assert!(reference_problem(&good, false)
            .is_some_and(|message| message.contains("media_repository.ron")));
        let mut no_media = good.clone();
        no_media.media = None;
        assert_eq!(reference_problem(&no_media, false), None);
        let broken: [(&str, Change); 7] = [
            ("commit", |m| m.commit = "C".repeat(40)),
            ("clip", |m| m.clip = "raw/videos_g3/other_idle.mp4".into()),
            ("clip", |m| m.clip = "../probe_idle.mp4".into()),
            ("plates", |m| {
                m.plates = Some("plates/g2/probe_idle/0123456789abcdef".into());
            }),
            ("none are named", |m| m.plates = None),
            ("plates_record_sha256", |m| m.plates_record_sha256 = None),
            ("plates_record_sha256", |m| {
                m.plates_record_sha256 = Some("D".repeat(64));
            }),
        ];
        for (named, change) in broken {
            let mut state = good.clone();
            if let Some(media) = state.media.as_mut() {
                change(media);
            }
            let problem = reference_problem(&state, true);
            assert!(
                problem.as_deref().is_some_and(|text| text.contains(named)),
                "{named}: {problem:?}"
            );
        }
        let mut opaque = good.clone();
        opaque.matte = None;
        assert!(reference_problem(&opaque, true).is_some());
        let mut legacy = good;
        legacy.origin = ClipOrigin::LegacyVeo {
            commit: "e".repeat(40),
        };
        assert!(reference_problem(&legacy, true)
            .is_some_and(|message| message.contains("style generation")));
    }

    #[test]
    fn check_clip_judges_a_referenced_state_by_its_reference_not_the_videos_directory() {
        let good = referenced_state();
        let mut reasons = Vec::new();
        check_clip(
            SliceKey::Action(AnimState::Idle),
            &good,
            (Path::new("/nonexistent"), true),
            &mut reasons,
        );
        assert_eq!(reasons, Vec::new());
        check_clip(
            SliceKey::Action(AnimState::Idle),
            &good,
            (Path::new("/nonexistent"), false),
            &mut reasons,
        );
        assert!(matches!(
            reasons.as_slice(),
            [UnverifiedReason::MediaReferenceInvalid { .. }]
        ));
    }

    #[test]
    fn the_new_plates_fields_and_media_are_written_only_when_present() -> Result<(), ron::Error> {
        let mut state = referenced_state();
        let pretty = || PrettyConfig::default().new_line("\n".to_string());
        let text = ron::ser::to_string_pretty(&state, pretty())?;
        assert!(text.contains("media: Some("), "{text}");
        assert!(!text.contains("model_input_sha256"), "{text}");
        assert!(!text.contains("algorithm_version"), "{text}");
        assert_eq!(
            ron::from_str::<StateProvenance>(&text).ok(),
            Some(state.clone())
        );
        if let Some(StateMatte::Plates {
            model_input_sha256,
            algorithm_version,
            ..
        }) = state.matte.as_mut()
        {
            *model_input_sha256 = Some("f".repeat(64));
            *algorithm_version = Some(crate::plates::PLATES_ALGORITHM_VERSION);
        }
        state.media = None;
        let text = ron::ser::to_string_pretty(&state, pretty())?;
        assert!(!text.contains("media:"), "{text}");
        assert!(text.contains("model_input_sha256: Some("), "{text}");
        assert!(text.contains("algorithm_version: Some("), "{text}");
        assert_eq!(ron::from_str::<StateProvenance>(&text).ok(), Some(state));
        Ok(())
    }

    #[test]
    fn a_states_matte_must_agree_with_its_generations_route() {
        use crate::plates::AlphaRoute;
        let routes = BTreeMap::from([
            ("o".to_string(), AlphaRoute::Opaque),
            ("k".to_string(), AlphaRoute::Keyed),
        ]);
        let keyed = StateMatte::Keyed {
            spec_sha256: String::new(),
            key_oklab_milli: [0, 0, 0],
            noise_milli: 0,
            coverage_permille: 0,
        };
        let opaque = StateMatte::Opaque {
            reason: OpaqueReason::PerClipOpaque,
        };
        let reasons = |state: &StateProvenance| {
            let mut reasons = Vec::new();
            check_route(
                SliceKey::Action(AnimState::Idle),
                state,
                &routes,
                &mut reasons,
            );
            reasons
        };
        for agreeing in [
            routed_state(Some("o"), None),
            routed_state(Some("o"), Some(opaque.clone())),
            routed_state(Some("k"), Some(keyed.clone())),
            // A generation without a route, and a clip that names none, predate the routes.
            routed_state(Some("x"), Some(keyed.clone())),
            routed_state(None, None),
        ] {
            assert_eq!(reasons(&agreeing), Vec::new(), "{agreeing:?}");
        }
        for disagreeing in [
            routed_state(Some("o"), Some(keyed)),
            routed_state(Some("k"), Some(opaque)),
            routed_state(Some("k"), None),
        ] {
            assert!(
                matches!(
                    reasons(&disagreeing).as_slice(),
                    [UnverifiedReason::RouteMismatch { .. }]
                ),
                "{disagreeing:?}"
            );
        }
    }

    #[test]
    fn a_clip_name_with_a_directory_is_refused() {
        let record = StateProvenance {
            clip: "../escape.mp4".into(),
            clip_sha256: String::new(),
            start_frame: 0,
            frame_count: 1,
            origin: ClipOrigin::LegacyVeo {
                commit: String::new(),
            },
            bar_rgb: None,
            seam: None,
            matte: None,
            decode: None,
            media: None,
        };
        let mut reasons = Vec::new();
        check_clip(
            SliceKey::Action(AnimState::Idle),
            &record,
            (Path::new("."), true),
            &mut reasons,
        );
        assert!(matches!(
            reasons.as_slice(),
            [UnverifiedReason::ClipNameInvalid { .. }]
        ));
    }

    #[test]
    fn touching_ranges_are_not_shared_but_overlapping_ones_are() {
        let slice = |start_frame, frame_count| crate::ActionSlice {
            start_frame,
            frame_count,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        };
        let meta = |walk| FlipbookAtlasMeta {
            name: "probe".into(),
            frame_width: 1,
            frame_height: 1,
            fps: 1,
            total_frames: 4,
            layout: crate::FlipbookLayout::VerticalStrip,
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            actions: BTreeMap::from([(AnimState::Idle, slice(0, 2)), (AnimState::Walk, walk)]),
            alpha: crate::manifest::AtlasAlpha::Opaque,
        };
        let provenance = MediaProvenance {
            format_version: PROVENANCE_FORMAT_VERSION,
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            placeholder: None,
            name: "probe".into(),
            atlas_sha256: String::new(),
            manifest_sha256: String::new(),
            master: None,
            bake: BakeParameters {
                frame_size: 1,
                fps: 1,
                max_frames_per_state: 2,
                ffmpeg_version: String::new(),
                framing: BakeFraming::CenterCrop,
                reframe: None,
            },
            states: BTreeMap::new(),
        };
        let shared = |walk| {
            let mut reasons = Vec::new();
            check_actions(&provenance, &meta(walk), &[], &mut reasons);
            reasons
                .iter()
                .any(|r| matches!(r, UnverifiedReason::SharedFrameRange { .. }))
        };
        assert!(!shared(slice(2, 2)));
        assert!(shared(slice(1, 2)));
    }

    /// A ledger whose line 1 hands in the enter morph of `u-m` with clip bytes `"c" * 64`, and
    /// line 2 downloads the same slot by a paid request.
    fn mode_handin_ledger() -> Vec<NumberedRecord> {
        let record = |event| LedgerRecord {
            time_utc: "2026-12-17T00:00:00Z".into(),
            unix_seconds: 0,
            run_id: "r".into(),
            event,
        };
        let handin = LedgerEvent::ExternalModeClipDownloaded {
            slug: "u".into(),
            stance: "m".into(),
            slot: SliceKey::Morph(Morph::Enter),
            model: "Omni".into(),
            generator_environment: "Flow".into(),
            generator_agent: "pipeline".into(),
            generated_utc: "unrecorded".into(),
            prompt: "p".into(),
            prompt_sha256: "d".repeat(64),
            style_version: "g3".into(),
            keyframe_sha256: "e".repeat(64),
            last_frame_sha256: Some("f".repeat(64)),
            cost_usd_cents: 0,
            bytes: 1,
            sha256: "c".repeat(64),
            duration_seconds: 4.0,
            frames: 96,
            width: 1280,
            height: 720,
            path: "raw/videos_g3/u-m_enter.mp4".into(),
            media: crate::ledger::MediaHandin {
                clip: "raw/videos_g3/u-m_enter.mp4".into(),
                keyframe: Some("raw/keyframes_g3/u_idle.png".into()),
                keyframe_size: Some((2720, 1530)),
                prompts: "prompts/clips_g3.json".into(),
                prompts_sha256: "a".repeat(64),
                log_entry: "u-m_enter.mp4 | Omni (Flow) | u_idle.png start, u-m.png end".into(),
                end_keyframe: Some("raw/keyframes_g3/u-m.png".into()),
            },
        };
        vec![NumberedRecord {
            line: 1,
            record: record(handin),
        }]
    }

    fn enter_slice(origin: ClipOrigin, clip_sha256: &str) -> StateProvenance {
        StateProvenance {
            clip: "u-m_enter.mp4".into(),
            clip_sha256: clip_sha256.into(),
            start_frame: 0,
            frame_count: 1,
            origin,
            bar_rgb: None,
            seam: None,
            decode: None,
            matte: None,
            media: None,
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn a_handed_in_mode_clip_is_found_by_slot_and_bytes_and_its_line_verifies_it() {
        let ledger = mode_handin_ledger();
        let enter = SliceKey::Morph(Morph::Enter);
        let sha = "c".repeat(64);
        let origin =
            external_origin_of_mode_clip(&ledger, "u", "m", enter, &sha).expect("found by bytes");
        assert!(matches!(
            &origin,
            ClipOrigin::ExternalClip {
                ledger_line: Some(1),
                style_version: Some(generation),
                ..
            } if generation == "g3"
        ));
        assert_eq!(origin.style_version(), Some("g3"));
        for (slug, stance, slot, bytes) in [
            ("v", "m", enter, sha.as_str()),
            ("u", "n", enter, sha.as_str()),
            ("u", "m", SliceKey::Morph(Morph::Leave), sha.as_str()),
            ("u", "m", enter, "0"),
        ] {
            assert_eq!(
                external_origin_of_mode_clip(&ledger, slug, stance, slot, bytes),
                None
            );
        }
        let at = ("u", "m", enter);
        assert_eq!(
            mode_origin_problem(&ledger, at, &enter_slice(origin.clone(), &sha)),
            None
        );
        // Other bytes, another slot, an edited origin, a line it does not cite, no line at all,
        // and a hand-in origin of a unit clip are refused.
        assert!(mode_origin_problem(&ledger, at, &enter_slice(origin.clone(), "0")).is_some());
        assert!(mode_origin_problem(
            &ledger,
            ("u", "m", SliceKey::Morph(Morph::Leave)),
            &enter_slice(origin.clone(), &sha)
        )
        .is_some());
        let edited = |edit: &dyn Fn(&mut ClipOrigin)| {
            let mut changed = origin.clone();
            edit(&mut changed);
            mode_origin_problem(&ledger, at, &enter_slice(changed, &sha))
        };
        let set_model = |o: &mut ClipOrigin| {
            if let ClipOrigin::ExternalClip { model, .. } = o {
                *model = "another".into();
            }
        };
        let set_line = |line: Option<usize>| {
            move |o: &mut ClipOrigin| {
                if let ClipOrigin::ExternalClip { ledger_line, .. } = o {
                    *ledger_line = line;
                }
            }
        };
        assert!(edited(&set_model).is_some());
        assert!(edited(&set_line(Some(2))).is_some());
        assert!(edited(&set_line(None)).is_some());
        let unit = ClipOrigin::ExternalVeo {
            model: "m".into(),
            operation: None,
            prompt_sha256: "d".repeat(64),
            prompt_variant: None,
            keyframe_sha256: None,
            last_frame_sha256: None,
            generator: "g".into(),
            ledger_line: 1,
            style_version: None,
        };
        assert!(mode_origin_problem(&ledger, at, &enter_slice(unit, &sha)).is_some());
        // The texts the style check reads are the hand-in line's own.
        assert_eq!(sent_texts(&ledger, &origin), Some((Some("g3"), "p", None)));
    }
}
