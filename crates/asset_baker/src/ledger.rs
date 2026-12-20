//! The append-only ledger of every paid Veo request (plan `2026-11-04-phase-8-5-veo-media.md`,
//! decision D-3), every paid image-model request for effect textures (plan
//! `2026-11-09-effect-visualization.md` §6.6, `image_*` events) and every paid Veo request for
//! an effect element (`effect_clip_*` events, keyed by texture set and element instead of a
//! unit and its animation state), and every paid Veo request for a unit's mode or morph clip
//! (`mode_clip_*` events, keyed by unit, catalog mode and slice; plan
//! `2026-11-09-effect-visualization.md` WP13). It also records the clips and start pictures an
//! outside generator made with its own tokens and handed in (`external_downloaded` and
//! `external_pin_downloaded`, written by `import-handin`, module `handin`; and
//! `external_downloaded` or `external_mode_clip_downloaded` for clips read from the media
//! repository, module `handin_media`); those cost this project nothing and are never counted
//! against the budget. A paid generation that a tool outside `asset_baker` started on this
//! project's billing is recorded afterwards from that tool's own spend log
//! (`external_paid_start`, written by `record-external-spend`, module `external_spend`); it is
//! a paid start and counts against the budget at its model's price. Reviewers' verdicts are free
//! lines too: a rejection (`rejected_in_review`, `mode_clip_rejected`) and its withdrawal
//! (`rejection_withdrawn`, `mode_clip_rejection_withdrawn`), the later line for the same clip
//! bytes deciding.
//!
//! # Responsibility
//! Records each event of a generation run as one JSON object per line, and reads a ledger back
//! into a [`LedgerHistory`]: what each clip's last request achieved, which operations can be
//! resumed, which downloads await review, which failure kinds were seen, and which model each
//! paid start used.
//!
//! # How it fits
//! `generate-veo` writes `request_started` before it starts a paid request, so a crash cannot
//! hide a spend. The plan (`veo_plan`) reads the history to decide which clips to reuse, resume,
//! leave for review or generate; the budget check (`budget`) prices its paid starts; `install-clip`
//! accepts only a clip the ledger says was downloaded. The plan commits the ledger to the
//! repository (`docs/evidence/veo/ledger.jsonl`): operation names are not secrets.
//!
//! # Invariants
//! - The writer takes typed [`LedgerEvent`]s, never free text from a request, so a key, a
//!   header or a curl command line has no field to travel in. Text that came from the network
//!   is redacted by the client before it becomes an event.
//! - Lines are only ever appended, each with one `write` and a `sync_data`, and never rewritten.
//! - An outside generation is never a start: it adds no paid start, so the budget's spent total
//!   is the same before and after it is recorded.
//! - An outside paid start (`external_paid_start`) is a paid start of its model, keyed by the
//!   service's own request id, and touches no clip's history: it neither offers a clip for
//!   review nor leaves an operation to resume.
//! - A line that cannot be parsed stops the reader with its line number: a ledger that cannot
//!   be read cannot prove what was spent, so no run may start on it.

use crate::manifest::{slice_name, SliceKey};
use crate::veo_client::VeoParameters;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sim_types::enums::AnimState;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Seconds in one day, for UTC date formatting.
pub const SECONDS_PER_DAY: u64 = 86_400;

/// Failures to read or write the ledger.
#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    /// The ledger file or its directory could not be read or written.
    #[error("ledger I/O error at '{path}': {source}")]
    Io {
        /// The ledger path.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A line is not a ledger record.
    #[error("ledger '{path}' line {line} is not a valid record: {source}. No run may start on a ledger that cannot be read")]
    Malformed {
        /// The ledger path.
        path: PathBuf,
        /// One-based line number.
        line: usize,
        /// Parser error.
        #[source]
        source: serde_json::Error,
    },
    /// An event could not be encoded as JSON.
    #[error("cannot encode a ledger event: {0}")]
    Encode(#[source] serde_json::Error),
}

/// Which Veo API a request went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiMode {
    /// The Gemini API (`generativelanguage.googleapis.com`).
    GeminiApi,
    /// Vertex AI in express mode (`us-central1-aiplatform.googleapis.com`).
    VertexExpress,
    /// Vertex AI with an OAuth access token (plan `2026-11-04-phase-8-5-veo-media.md`,
    /// Amendment 3, D-A4). Recorded as `vertex_oauth`.
    #[serde(rename = "vertex_oauth")]
    VertexOAuth,
}

impl ApiMode {
    /// A human-readable name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::GeminiApi => "Gemini API",
            Self::VertexExpress => "Vertex AI Express",
            Self::VertexOAuth => "Vertex AI (OAuth)",
        }
    }
}

/// What a finished operation returned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OperationOutcome {
    /// The video bytes were in the response.
    VideoInline,
    /// The video is downloadable from an HTTPS URI (recorded without its query string).
    VideoUri {
        /// Download URI without query or fragment.
        uri: String,
    },
    /// The video was written to Cloud Storage, which this pipeline cannot download.
    GcsUri {
        /// The `gs://` URI.
        uri: String,
    },
    /// The service filtered the result and returned no video.
    Filtered {
        /// The reasons the service gave.
        reason: String,
    },
    /// The operation failed.
    Failed {
        /// The error code the service gave, if any.
        code: Option<i64>,
        /// The error message, with the key redacted.
        message: String,
    },
}

impl OperationOutcome {
    /// The failure kind used by the "stop on a new kind of failure" rule, or `None` if this
    /// outcome is not a failure.
    #[must_use]
    pub fn failure_kind(&self) -> Option<String> {
        match self {
            Self::Failed { code, .. } => Some(match code {
                Some(code) => format!("failed:{code}"),
                None => "failed:none".to_string(),
            }),
            _ => None,
        }
    }

    /// Whether the outcome carries a video this pipeline can download.
    #[must_use]
    pub fn has_video(&self) -> bool {
        matches!(self, Self::VideoInline | Self::VideoUri { .. })
    }
}

/// Serializes an [`AnimState`] as its lowercase file-name stem (`idle`, `walk`, ...).
pub mod state_name {
    use serde::{Deserialize, Deserializer, Serializer};
    use sim_types::enums::AnimState;

    /// Writes the state's stem.
    ///
    /// # Errors
    /// Only the serializer's own errors.
    pub fn serialize<S: Serializer>(state: &AnimState, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(crate::veo_plan::state_slug(*state))
    }

    /// Reads a state's stem.
    ///
    /// # Errors
    /// A string that names no state.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AnimState, D::Error> {
        let text = String::deserialize(deserializer)?;
        crate::veo_plan::parse_state(&text).map_err(serde::de::Error::custom)
    }
}

/// One ledger event. See the module docs for when each is written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum LedgerEvent {
    /// A paid start request is about to be sent.
    RequestStarted {
        /// `<run id>/<sequence>`, linking the events of one request.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// Model identifier.
        model: String,
        /// API the request goes to.
        mode: ApiMode,
        /// SHA-256 of the prompt text, lowercase hex.
        prompt_sha256: String,
        /// The prompt text.
        prompt: String,
        /// SHA-256 of the keyframe image sent, if any.
        keyframe_sha256: Option<String>,
        /// SHA-256 of the end frame sent as `lastFrame`, if any. A pinned loop sends its start
        /// picture again, so this equals `keyframe_sha256`. Absent from lines written before
        /// end frames existed, and not written when no end frame was sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_frame_sha256: Option<String>,
        /// The style generation (`media_style.ron` `style.versions`) the prompt was composed
        /// on (plan `2026-12-03-swarm-media` A1.3). Absent from lines written before
        /// generations existed, and then not written, so those lines keep their bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
        /// The generation parameters sent.
        parameters: VeoParameters,
    },
    /// The service named the operation of a started request.
    OperationNamed {
        /// The request this operation belongs to.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// Model the operation runs on, which polling needs.
        model: String,
        /// Operation resource name.
        operation: String,
    },
    /// An operation finished.
    OperationDone {
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// Operation resource name.
        operation: String,
        /// What it returned.
        outcome: OperationOutcome,
    },
    /// A clip was downloaded (or imported) and validated.
    Downloaded {
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// Operation that produced the clip.
        operation: String,
        /// File size in bytes.
        bytes: u64,
        /// SHA-256 of the file, lowercase hex.
        sha256: String,
        /// Container duration measured by ffprobe, in seconds.
        duration_seconds: f64,
        /// Video packets read by ffprobe.
        frames: u64,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
        /// Where the clip was stored.
        path: String,
    },
    /// A start request was refused for quota. It cost nothing.
    QuotaRefused {
        /// The refused request.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// HTTP status of the refusal.
        http_status: u16,
        /// The error's `status` field, such as `RESOURCE_EXHAUSTED`.
        status: Option<String>,
        /// The error's reason or message.
        reason: Option<String>,
    },
    /// A start request failed in a way that may have started paid work.
    StartFailed {
        /// The failed request.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// The error, with the key redacted.
        error: String,
    },
    /// A paid image-model request is about to be sent: an effect texture (plan
    /// `2026-11-09-effect-visualization.md` §6.6) or a unit's start picture (`generate-pin`,
    /// plan `2026-12-03-swarm-media` A1.4, kind [`ImageRequestKind::UnitPin`]). Counted at its
    /// model's price like a Veo start.
    ImageRequestStarted {
        /// `<run id>/<sequence>`, linking the events of one request.
        request_id: String,
        /// Effect texture set the image is for; [`UNIT_PIN_SET`] for a unit's start picture.
        set: String,
        /// Element of the set; the catalog slug for a unit's start picture.
        element: String,
        /// Model identifier.
        model: String,
        /// API the request goes to.
        mode: ApiMode,
        /// What the request asks for.
        kind: ImageRequestKind,
        /// SHA-256 of the prompt text, lowercase hex.
        prompt_sha256: String,
        /// The prompt text.
        prompt: String,
        /// SHA-256 of the image sent with an edit request (the element on black), if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_sha256: Option<String>,
        /// The sample seed sent (`generationConfig.seed`), if any. Absent from lines written
        /// before seeds were sent, and then not written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<u32>,
        /// The style generation (`media_style.ron` `style.versions`) a unit pin's prompt was
        /// composed on (plan `2026-12-03-swarm-media` A1.3). Absent from lines written before
        /// generations existed, and then not written, so those lines keep their bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
        /// The request's `generationConfig` as sent, for a request whose settings go beyond
        /// the model, the prompt and the seed (a transparent still, plan
        /// `2026-12-16-neutral-images-with-alpha` Amendment 1). Absent from older lines, and
        /// then not written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        generation_config: Option<serde_json::Value>,
    },
    /// An image request returned an image, which was written and validated.
    ImageDownloaded {
        /// The request that produced it.
        request_id: String,
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// Model identifier.
        model: String,
        /// File size in bytes.
        bytes: u64,
        /// SHA-256 of the file, lowercase hex.
        sha256: String,
        /// Image width in pixels.
        width: u32,
        /// Image height in pixels.
        height: u32,
        /// MIME type of the stored bytes (`image/png` or `image/jpeg`).
        mime_type: String,
        /// Where the image was stored.
        path: String,
    },
    /// An image request was refused for quota. It cost nothing.
    ImageQuotaRefused {
        /// The refused request.
        request_id: String,
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// HTTP status of the refusal.
        http_status: u16,
        /// The error's `status` field.
        status: Option<String>,
        /// The error's reason or message.
        reason: Option<String>,
    },
    /// An image request failed after it may have been billed (or returned no image). It is
    /// counted as paid.
    ImageRequestFailed {
        /// The failed request.
        request_id: String,
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// The error, with the key redacted.
        error: String,
    },
    /// A paid Veo start request for an effect element (plan
    /// `2026-11-09-effect-visualization.md` §6.2 item 2, `asset_baker effect-veo`) is about to
    /// be sent. Counted at its model's price like a unit clip's start.
    EffectClipRequestStarted {
        /// `<run id>/<sequence>`, linking the events of one request.
        request_id: String,
        /// Effect texture set the clip is for.
        set: String,
        /// Element of the set.
        element: String,
        /// Model identifier.
        model: String,
        /// API the request goes to.
        mode: ApiMode,
        /// SHA-256 of the prompt text, lowercase hex.
        prompt_sha256: String,
        /// The prompt text.
        prompt: String,
        /// SHA-256 of the keyframe image sent (image to video), if any.
        keyframe_sha256: Option<String>,
        /// The generation parameters sent.
        parameters: VeoParameters,
    },
    /// The service named the operation of a started effect-clip request.
    EffectClipOperationNamed {
        /// The request this operation belongs to.
        request_id: String,
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// Model the operation runs on, which polling needs.
        model: String,
        /// Operation resource name.
        operation: String,
    },
    /// An effect-clip operation finished.
    EffectClipOperationDone {
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// Operation resource name.
        operation: String,
        /// What it returned.
        outcome: OperationOutcome,
    },
    /// An effect clip was downloaded and validated.
    EffectClipDownloaded {
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// Operation that produced the clip.
        operation: String,
        /// File size in bytes.
        bytes: u64,
        /// SHA-256 of the file, lowercase hex.
        sha256: String,
        /// Container duration measured by ffprobe, in seconds.
        duration_seconds: f64,
        /// Video packets read by ffprobe.
        frames: u64,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
        /// Where the clip was stored.
        path: String,
    },
    /// An effect-clip start request was refused for quota. It cost nothing.
    EffectClipQuotaRefused {
        /// The refused request.
        request_id: String,
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// HTTP status of the refusal.
        http_status: u16,
        /// The error's `status` field, such as `RESOURCE_EXHAUSTED`.
        status: Option<String>,
        /// The error's reason or message.
        reason: Option<String>,
    },
    /// An effect-clip start request failed in a way that may have started paid work.
    EffectClipStartFailed {
        /// The failed request.
        request_id: String,
        /// Effect texture set.
        set: String,
        /// Element of the set.
        element: String,
        /// The error, with the key redacted.
        error: String,
    },
    /// A paid Veo start request for a unit's mode or morph clip (plan
    /// `2026-11-09-effect-visualization.md` WP13, `asset_baker mode-veo`) is about to be sent.
    /// Counted at its model's price like a unit clip's start.
    ModeClipRequestStarted {
        /// `<run id>/<sequence>`, linking the events of one request.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// The catalog mode the clip belongs to (`mode_name`).
        stance: String,
        /// The slice of the mode atlas: an animation state in the mode, or a morph.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// Model identifier.
        model: String,
        /// API the request goes to.
        mode: ApiMode,
        /// SHA-256 of the prompt text, lowercase hex.
        prompt_sha256: String,
        /// The prompt text.
        prompt: String,
        /// SHA-256 of the start picture sent, if any.
        keyframe_sha256: Option<String>,
        /// SHA-256 of the end frame sent as `lastFrame`, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_frame_sha256: Option<String>,
        /// The style generation (`media_style.ron` `style.versions`) the prompt was composed
        /// on (plan `2026-12-03-swarm-media` A1.3). Absent from lines written before
        /// generations existed, and then not written, so those lines keep their bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
        /// The generation parameters sent.
        parameters: VeoParameters,
    },
    /// The service named the operation of a started mode-clip request.
    ModeClipOperationNamed {
        /// The request this operation belongs to.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// Model the operation runs on, which polling needs.
        model: String,
        /// Operation resource name.
        operation: String,
    },
    /// A mode-clip operation finished.
    ModeClipOperationDone {
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// Operation resource name.
        operation: String,
        /// What it returned.
        outcome: OperationOutcome,
    },
    /// A mode clip was downloaded and validated.
    ModeClipDownloaded {
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// Operation that produced the clip.
        operation: String,
        /// File size in bytes.
        bytes: u64,
        /// SHA-256 of the file, lowercase hex.
        sha256: String,
        /// Container duration measured by ffprobe, in seconds.
        duration_seconds: f64,
        /// Video packets read by ffprobe.
        frames: u64,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
        /// Where the clip was stored.
        path: String,
    },
    /// A mode-clip start request was refused for quota. It cost nothing.
    ModeClipQuotaRefused {
        /// The refused request.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// HTTP status of the refusal.
        http_status: u16,
        /// The error's `status` field, such as `RESOURCE_EXHAUSTED`.
        status: Option<String>,
        /// The error's reason or message.
        reason: Option<String>,
    },
    /// A mode-clip start request failed in a way that may have started paid work.
    ModeClipStartFailed {
        /// The failed request.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// The error, with the key redacted.
        error: String,
    },
    /// A reviewer rejected a downloaded mode clip.
    ModeClipRejected {
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// SHA-256 of the rejected clip.
        sha256: String,
        /// Why it was rejected.
        reason: String,
    },
    /// A reviewer withdrew an earlier [`Self::ModeClipRejected`] of the same clip bytes: the
    /// clip counts as accepted again (it may be installed, and a shipped copy verifies). It is
    /// not a request and costs nothing. A later rejection of the same bytes applies again.
    ModeClipRejectionWithdrawn {
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// SHA-256 of the clip whose rejection is withdrawn.
        sha256: String,
        /// Why the rejection is withdrawn.
        reason: String,
    },
    /// A clip generated outside this pipeline (by an outside agent, with its own tokens), after
    /// `import-handin` checked its bytes, its format and its prompt. It is the outside
    /// counterpart of [`Self::Downloaded`] and comes in two forms:
    /// - **hand-in v1** (module `handin`): a Veo clip handed in under
    ///   `docs/media/veo-handin/<slug>/<state>/`; review and `install-clip` accept it as they
    ///   accept a download, and a bake cites it as a `ClipOrigin::ExternalVeo`;
    /// - **hand-in v2** (module `handin_media`, plan `2026-12-09-grey-backdrop-ml-matting`
    ///   WP-H1): a clip of another generator ([`ClipGenerator::Other`], for example Google Flow),
    ///   read from a checkout of the media repository, where it stays (field `media`); a bake
    ///   cites it as a `ClipOrigin::ExternalClip`.
    ///
    /// It is not a start request, so it costs nothing against the total budget;
    /// `cost_usd_cents` is always 0.
    ExternalDownloaded {
        /// Catalog slug.
        slug: String,
        /// The slice the clip shows: a state (`idle`, ...) or a state's damaged variant
        /// (`damaged`, `damaged_walk`, ...; plan `2026-12-16-damaged-media-state.md` §5.3),
        /// written under the key `state` as its stem, so a state's line keeps its bytes.
        #[serde(rename = "state", with = "slice_name")]
        slot: SliceKey,
        /// Model identifier the outside generator used.
        model: String,
        /// The exact prompt text sent.
        prompt: String,
        /// SHA-256 of `prompt`, lowercase hex.
        prompt_sha256: String,
        /// The exact negative prompt sent, if any.
        negative_prompt: Option<String>,
        /// Why the prompt or negative prompt differs from the catalog's, when the hand-in
        /// documents a deliberate variant; `None` when the catalog's texts were sent.
        prompt_variant: Option<String>,
        /// The sample seed sent, if the service took one.
        seed: Option<u32>,
        /// The service's operation resource name, if it gave one.
        operation: Option<String>,
        /// The hand-in's id of the attempt (`operation_stem`), the file name of the clip.
        attempt_id: String,
        /// The outside generator's environment (for example `Vertex AI`).
        generator_environment: String,
        /// The outside generator's short description of who ran it.
        generator_agent: String,
        /// When the outside generator made the attempt, as the hand-in records it (UTC).
        generated_utc: String,
        /// The request's ID in the request documents (`C-001`, ...), if the hand-in names it.
        request_id: Option<String>,
        /// SHA-256 of the start picture sent, if any.
        keyframe_sha256: Option<String>,
        /// SHA-256 of the end picture sent as `lastFrame`, if any.
        last_frame_sha256: Option<String>,
        /// The style generation whose composed texts the hand-in matched (A1.3), or the one it
        /// names; `None` for a documented prompt variant that names none and for lines written
        /// before generations existed, and then not written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
        /// The `handin.json` the attempt was read from.
        handin: String,
        /// SHA-256 of that `handin.json`, so that a later edit of the record shows.
        handin_sha256: String,
        /// Cost charged to this project's budget, in US cents: always 0.
        cost_usd_cents: u64,
        /// File size in bytes.
        bytes: u64,
        /// SHA-256 of the file, lowercase hex.
        sha256: String,
        /// Container duration measured by ffprobe, in seconds.
        duration_seconds: f64,
        /// Video packets read by ffprobe.
        frames: u64,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
        /// Where the clip is: the hand-in file (v1), or the clip's path relative to the media
        /// checkout (v2).
        path: String,
        /// Which kind of generator made the clip: Veo (every v1 line, and the default of lines
        /// written before the field existed, which then keep their bytes) or another one (v2).
        #[serde(default, skip_serializing_if = "ClipGenerator::is_veo")]
        generator: ClipGenerator,
        /// Where a v2 clip, its keyframe, its prompt and its generation-log entry are in the
        /// media checkout; `None` for v1 lines, and then not written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media: Option<MediaHandin>,
    },
    /// A neutral map object's still with real transparency, made by an outside generator
    /// (Google Flow) in the media repository and checked by `import-handin --still` (plan
    /// `2026-12-16-neutral-images-with-alpha`, D-4). Free: the generation was paid by the
    /// owner's Flow plan.
    ExternalStillDownloaded {
        /// The `map_entity_visuals.ron` entry the still is a candidate for.
        catalog_entry: String,
        /// The generator as the generation log names it (e.g. `Nano Banana 3 (Flow, 2K, x1,
        /// thinking medium)`).
        model: String,
        /// The exact prompt sent, from the media repository's request list.
        prompt: String,
        /// SHA-256 of `prompt`, lowercase hex.
        prompt_sha256: String,
        /// The style generation whose still text ends the prompt.
        style_version: Option<String>,
        /// SHA-256 of the still's file, lowercase hex.
        sha256: String,
        /// The still's width in pixels.
        width: u32,
        /// The still's height in pixels.
        height: u32,
        /// The media repository commit that holds the still, 40 lowercase hex digits.
        media_commit: String,
        /// The still's path relative to the checkout's root.
        media_path: String,
        /// The request list the prompt was read from, relative to the root.
        prompts: String,
        /// SHA-256 of that request list as read.
        prompts_sha256: String,
        /// The still's entry in the generation log, verbatim.
        log_entry: String,
        /// Who ran the generator.
        generator_agent: String,
        /// Cost charged to this project's budget, in US cents: always 0.
        cost_usd_cents: u64,
    },
    /// A mode or morph clip generated outside this pipeline (another generator than Veo's API,
    /// for example Google Flow) and handed in from a checkout of the media repository, where it
    /// stays (plan `2026-12-17-mode-handin-v2.md`, D-2): the mode counterpart of a hand-in v2
    /// [`Self::ExternalDownloaded`] line, keyed like the paid `mode_clip_*` family by unit,
    /// catalog mode and slice, so that `mode-reject` and `mode-withdraw-rejection` apply to it.
    /// A bake cites it as a `ClipOrigin::ExternalClip`. It is not a start request:
    /// `cost_usd_cents` is always 0.
    ExternalModeClipDownloaded {
        /// Catalog slug.
        slug: String,
        /// Catalog mode.
        stance: String,
        /// Slice of the mode atlas.
        #[serde(with = "slice_name")]
        slot: SliceKey,
        /// Model identifier the outside generator used.
        model: String,
        /// The outside generator and its settings (the generation log's parenthesis).
        generator_environment: String,
        /// Who ran the outside generator.
        generator_agent: String,
        /// When the clip was generated; the generation log keeps no time, so always
        /// `unrecorded` (`handin_media::GENERATED_UNRECORDED`).
        generated_utc: String,
        /// The exact prompt text sent, as the media repository's request list holds it.
        prompt: String,
        /// SHA-256 of `prompt`, lowercase hex.
        prompt_sha256: String,
        /// The style generation the clip was asked on (for example `g3`).
        style_version: String,
        /// SHA-256 of the keyframe file the start picture was made from.
        keyframe_sha256: String,
        /// SHA-256 of the keyframe file the end picture was made from, when the clip was sent
        /// one (the start keyframe's for a pinned loop, the other picture's for a morph).
        last_frame_sha256: Option<String>,
        /// Cost charged to this project's budget, in US cents: always 0.
        cost_usd_cents: u64,
        /// File size in bytes.
        bytes: u64,
        /// SHA-256 of the file, lowercase hex.
        sha256: String,
        /// Container duration measured by ffprobe, in seconds.
        duration_seconds: f64,
        /// Video packets read by ffprobe.
        frames: u64,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
        /// The clip's path relative to the media checkout (`raw/videos_<g>/<stem>.mp4`).
        path: String,
        /// Where the clip, its keyframes, its prompt and its generation-log entry are in the
        /// media checkout.
        media: MediaHandin,
    },
    /// A start picture (pin) generated outside this pipeline and handed in under
    /// `docs/media/veo-handin/<slug>/pin/`, after `import-handin` checked its bytes, its format,
    /// its prompt and its derivation from the generator's original. `install-pin` installs only
    /// a picture this event records. Costs nothing; `cost_usd_cents` is always 0.
    ExternalPinDownloaded {
        /// Catalog slug.
        slug: String,
        /// How the picture was made.
        method: PinMethod,
        /// Model identifier (an image model, or the Veo model of a seed clip).
        model: String,
        /// The exact prompt text sent.
        prompt: String,
        /// SHA-256 of `prompt`, lowercase hex.
        prompt_sha256: String,
        /// The exact negative prompt sent, if any.
        negative_prompt: Option<String>,
        /// Why the prompt differs from the requested one, when the hand-in documents a
        /// deliberate variant; `None` when the requested text was sent.
        prompt_variant: Option<String>,
        /// The sample seed sent, if the service took one.
        seed: Option<u32>,
        /// The Veo operation of a seed clip, if the service gave one.
        operation: Option<String>,
        /// The hand-in's id of the attempt.
        attempt_id: String,
        /// The outside generator's environment.
        generator_environment: String,
        /// The outside generator's short description of who ran it.
        generator_agent: String,
        /// When the outside generator made the attempt, as the hand-in records it (UTC).
        generated_utc: String,
        /// The request's ID in the request documents (`P-01`, ...), if the hand-in names it.
        request_id: Option<String>,
        /// The style generation of a Veo-seed pin whose Idle texts the hand-in matched (A1.3),
        /// or the one it names; `None` for an image-model pin, a documented prompt variant that
        /// names none and lines written before generations existed, and then not written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
        /// The `handin.json` the attempt was read from.
        handin: String,
        /// SHA-256 of that `handin.json`.
        handin_sha256: String,
        /// Cost charged to this project's budget, in US cents: always 0.
        cost_usd_cents: u64,
        /// SHA-256 of the file the service returned (the image, or the seed `.mp4`).
        original_sha256: String,
        /// Where that file is, when it is not the picture itself.
        original_path: Option<String>,
        /// Width of the service's file in pixels.
        original_width: u32,
        /// Height of the service's file in pixels.
        original_height: u32,
        /// The scale-and-crop or frame-extraction command, as the hand-in records it; `None`
        /// when the picture is the service's file untouched.
        transform: Option<String>,
        /// File size of the picture in bytes.
        bytes: u64,
        /// SHA-256 of the picture, lowercase hex.
        sha256: String,
        /// Picture width in pixels.
        width: u32,
        /// Picture height in pixels.
        height: u32,
        /// Where the picture is (the hand-in file).
        path: String,
    },
    /// A start picture that `generate-pin` downloaded was installed as the identity's pin by
    /// `install-pin --from-ledger` (plan `2026-12-03-swarm-media` A1.4). The pin is the image
    /// untouched, or its uniform scale to cover 1280×720 and centre crop, the only edit
    /// permitted. Not a request; it costs nothing.
    PinInstalled {
        /// The `image_request_started` request that produced the image.
        request_id: String,
        /// Catalog slug.
        slug: String,
        /// The style generation the image's prompt was composed on, as its request recorded it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style_version: Option<String>,
        /// SHA-256 of the image the service returned, as its `image_downloaded` line recorded it.
        original_sha256: String,
        /// Where the original is kept as evidence (`docs/evidence/veo/pins/...`).
        original_path: String,
        /// Width of the original in pixels.
        original_width: u32,
        /// Height of the original in pixels.
        original_height: u32,
        /// What was done to the original: `None` when the pin is its bytes untouched, else a
        /// description of the scale-to-cover and centre crop (and the PNG encoding).
        transform: Option<String>,
        /// SHA-256 of the installed pin, lowercase hex.
        sha256: String,
        /// File size of the pin in bytes.
        bytes: u64,
        /// Where the pin was installed (`assets/ai_keyframes/<slug>_idle.png`).
        path: String,
    },
    /// A paid generation that a tool outside `asset_baker` started on this project's billing
    /// (for example the media repository's `flow/omni_api.py` driver of the Vertex AI
    /// Interactions API), recorded afterwards from that tool's spend log by
    /// `record-external-spend` (module `external_spend`). `asset_baker` made no request; the
    /// line exists so that the total budget counts the spend. It is a paid start of `model`,
    /// priced by `veo_budget.ron` like any start, and touches no clip's history: the clip it
    /// asked for is handed in separately, if at all.
    ExternalPaidStart {
        /// The service's identifier of the request (for the Interactions API, the interaction
        /// id), unique per start.
        service_request_id: String,
        /// The clip stem the request was for, as the spend log names it (for example
        /// `razor_mantis-burrowed_idle`).
        stem: String,
        /// Model identifier, as priced in `veo_budget.ron`.
        model: String,
        /// When the outside tool sent the request (UTC, `YYYY-MM-DDThh:mm:ssZ`), as its spend
        /// log records it.
        started_utc: String,
        /// The cost the spend log charged for the start, in US cents; equal to the model's
        /// price in `veo_budget.ron` when the line was written.
        cost_usd_cents: u64,
        /// The last outcome the spend log records for the request (`started` when it records
        /// none, else for example `completed, downloaded (96 frames)`).
        outcome: String,
        /// The outside tool that sent the request, as the operator names it.
        driver: String,
        /// Who ran the outside tool.
        agent: String,
        /// The spend log, relative to the root of the checkout it was read from.
        spend_log: String,
        /// SHA-256 of the spend log as read.
        spend_log_sha256: String,
        /// One-based line of the spend log that records the start.
        spend_log_line: usize,
    },
    /// A reviewer rejected a downloaded clip.
    RejectedInReview {
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// SHA-256 of the rejected clip.
        sha256: String,
        /// Why it was rejected.
        reason: String,
    },
    /// A reviewer withdrew an earlier [`Self::RejectedInReview`] of the same clip bytes of the
    /// unit's state: the clip counts as accepted again (it may be installed, and a shipped copy
    /// verifies). It is not a request and costs nothing. A later rejection of the same bytes
    /// applies again. The unit counterpart of [`Self::ModeClipRejectionWithdrawn`] (plan
    /// `2026-12-03-swarm-media.md`, Amendment 2, A2.2).
    RejectionWithdrawn {
        /// Catalog slug.
        slug: String,
        /// Animation state.
        #[serde(with = "state_name")]
        state: AnimState,
        /// SHA-256 of the clip whose rejection is withdrawn.
        sha256: String,
        /// Why the rejection is withdrawn.
        reason: String,
    },
}

/// Which kind of generator made a handed-in clip (`external_downloaded`, plan
/// `2026-12-09-grey-backdrop-ml-matting` D-9 and WP-H1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipGenerator {
    /// Google's Veo, as this pipeline would have asked it (hand-in v1); the clip's provenance
    /// origin is `ExternalVeo`. Lines written before the field existed are Veo lines.
    #[default]
    Veo,
    /// Any other generator (for example Google Flow with Omni), handed in from a media checkout
    /// (hand-in v2); the clip's provenance origin is `ExternalClip`.
    Other,
}

impl ClipGenerator {
    /// Whether this is [`Self::Veo`], the value a line omits.
    #[must_use]
    pub fn is_veo(&self) -> bool {
        *self == Self::Veo
    }
}

/// Where a clip handed in by hand-in v2 and its inputs are in a checkout of the media
/// repository (plan `2026-12-09-grey-backdrop-ml-matting` A7.3). Paths are relative to the
/// checkout's root and use `/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaHandin {
    /// The clip (`raw/videos_<generation>/<stem>.mp4`).
    pub clip: String,
    /// The keyframe file the start picture was made from, if the clip had one
    /// (`raw/keyframes_<generation>/<frame>.png`). The line's `keyframe_sha256` (and
    /// `last_frame_sha256`, when the log says the picture was also the end picture) hash this
    /// file; the generation log entry says how the picture sent was made from it.
    pub keyframe: Option<String>,
    /// The keyframe's width and height in pixels, when there is one.
    pub keyframe_size: Option<(u32, u32)>,
    /// The request list the prompt was read from (`prompts/clips_<generation>.json`).
    pub prompts: String,
    /// SHA-256 of that request list as read.
    pub prompts_sha256: String,
    /// The clip's entry in the generation log (`raw/videos_<generation>/log.md`), verbatim.
    pub log_entry: String,
    /// The keyframe file the end picture was made from, when it is another file than
    /// [`Self::keyframe`] (a mode's morph, which starts and ends on different pictures; plan
    /// `2026-12-17-mode-handin-v2.md`, D-4). `None` otherwise, and then not written, so every
    /// line written before the field existed keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_keyframe: Option<String>,
}

/// How an outside generator made a start picture (batch 2 of the Veo requests, §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinMethod {
    /// The untouched output of an image model, or its scale and centre crop to 1280×720.
    ImageModel,
    /// Frame 0 of a text-to-video Veo seed clip, extracted untouched.
    VeoSeed,
}

/// What an image-model request asks for (plan `2026-11-09-effect-visualization.md` §6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRequestKind {
    /// The element generated from text, on pure black.
    OnBlack,
    /// An edit of the element on black: the same element on pure white, the second picture of
    /// a difference-matte pair.
    OnWhiteEdit,
    /// A unit's 16:9 start picture on the key backdrop (`generate-pin`, plan
    /// `2026-12-03-swarm-media` A1.4). Its `set` is [`UNIT_PIN_SET`] and its `element` the slug.
    UnitPin,
    /// A neutral map object's still with real transparency (`generate-still`, plan
    /// `2026-12-16-neutral-images-with-alpha` Amendment 1). Its `set` is [`NEUTRAL_STILL_SET`]
    /// and its `element` the `map_entity_visuals.ron` entry.
    NeutralStill,
}

/// The `set` of the image-model lines of a neutral map object's still
/// ([`ImageRequestKind::NeutralStill`]): their `element` is the visual catalog's entry.
pub const NEUTRAL_STILL_SET: &str = "neutral_still";

/// The `set` of the image-model lines of a unit's start picture ([`ImageRequestKind::UnitPin`]):
/// their `element` is the catalog slug. Effect texture sets are named after effects
/// (`fx_...`), so the name cannot meet one.
pub const UNIT_PIN_SET: &str = "unit_pin";

impl LedgerEvent {
    /// The unit's Veo clip this event concerns, or `None` for an image-model or effect-clip
    /// event, which names an effect set and element instead.
    #[must_use]
    pub fn clip(&self) -> Option<(&str, AnimState)> {
        match self {
            Self::RequestStarted { slug, state, .. }
            | Self::OperationNamed { slug, state, .. }
            | Self::OperationDone { slug, state, .. }
            | Self::Downloaded { slug, state, .. }
            | Self::QuotaRefused { slug, state, .. }
            | Self::StartFailed { slug, state, .. }
            | Self::RejectedInReview { slug, state, .. }
            | Self::RejectionWithdrawn { slug, state, .. } => Some((slug, *state)),
            Self::ExternalDownloaded { slug, slot, .. } => match slot {
                SliceKey::Action(state) => Some((slug, *state)),
                SliceKey::Damaged(_) | SliceKey::Morph(_) => None,
            },
            Self::ImageRequestStarted { .. }
            | Self::ImageDownloaded { .. }
            | Self::ImageQuotaRefused { .. }
            | Self::ImageRequestFailed { .. }
            | Self::EffectClipRequestStarted { .. }
            | Self::EffectClipOperationNamed { .. }
            | Self::EffectClipOperationDone { .. }
            | Self::EffectClipDownloaded { .. }
            | Self::EffectClipQuotaRefused { .. }
            | Self::EffectClipStartFailed { .. }
            | Self::ModeClipRequestStarted { .. }
            | Self::ModeClipOperationNamed { .. }
            | Self::ModeClipOperationDone { .. }
            | Self::ModeClipDownloaded { .. }
            | Self::ModeClipQuotaRefused { .. }
            | Self::ModeClipStartFailed { .. }
            | Self::ModeClipRejected { .. }
            | Self::ModeClipRejectionWithdrawn { .. }
            | Self::ExternalModeClipDownloaded { .. }
            | Self::ExternalPinDownloaded { .. }
            | Self::ExternalPaidStart { .. }
            | Self::ExternalStillDownloaded { .. }
            | Self::PinInstalled { .. } => None,
        }
    }

    /// The effect element (`set`, `element`) of an effect-clip event, or `None` for any other
    /// event.
    #[must_use]
    pub fn effect_clip(&self) -> Option<(&str, &str)> {
        match self {
            Self::EffectClipRequestStarted { set, element, .. }
            | Self::EffectClipOperationNamed { set, element, .. }
            | Self::EffectClipOperationDone { set, element, .. }
            | Self::EffectClipDownloaded { set, element, .. }
            | Self::EffectClipQuotaRefused { set, element, .. }
            | Self::EffectClipStartFailed { set, element, .. } => Some((set, element)),
            _ => None,
        }
    }

    /// The damaged clip (`slug`, base state) of a handed-in damaged variant's
    /// `external_downloaded` line (plan `2026-12-16-damaged-media-state.md` §5.3), or `None` for
    /// any other event. Such a line is not a [`Self::clip`]: it records another clip than the
    /// state's.
    #[must_use]
    pub fn damaged_clip(&self) -> Option<(&str, AnimState)> {
        match self {
            Self::ExternalDownloaded {
                slug,
                slot: SliceKey::Damaged(state),
                ..
            } => Some((slug, *state)),
            _ => None,
        }
    }

    /// The mode clip (`slug`, `stance`, `slot`) of a mode-clip event, or `None` for any other
    /// event.
    #[must_use]
    pub fn mode_clip(&self) -> Option<(&str, &str, SliceKey)> {
        match self {
            Self::ModeClipRequestStarted {
                slug, stance, slot, ..
            }
            | Self::ModeClipOperationNamed {
                slug, stance, slot, ..
            }
            | Self::ModeClipOperationDone {
                slug, stance, slot, ..
            }
            | Self::ModeClipDownloaded {
                slug, stance, slot, ..
            }
            | Self::ModeClipQuotaRefused {
                slug, stance, slot, ..
            }
            | Self::ModeClipStartFailed {
                slug, stance, slot, ..
            }
            | Self::ModeClipRejected {
                slug, stance, slot, ..
            }
            | Self::ModeClipRejectionWithdrawn {
                slug, stance, slot, ..
            }
            | Self::ExternalModeClipDownloaded {
                slug, stance, slot, ..
            } => Some((slug, stance, *slot)),
            _ => None,
        }
    }

    /// What this event does to the history of the clip it concerns, or `None` for an event
    /// that names no clip (an image-model event, or a step the history ignores).
    fn clip_step(&self) -> Option<ClipStep<'_>> {
        Some(match self {
            Self::RequestStarted {
                request_id, model, ..
            }
            | Self::EffectClipRequestStarted {
                request_id, model, ..
            }
            | Self::ModeClipRequestStarted {
                request_id, model, ..
            } => ClipStep::Started { request_id, model },
            Self::OperationNamed {
                operation, model, ..
            }
            | Self::EffectClipOperationNamed {
                operation, model, ..
            }
            | Self::ModeClipOperationNamed {
                operation, model, ..
            } => ClipStep::Named { operation, model },
            Self::OperationDone { outcome, .. }
            | Self::EffectClipOperationDone { outcome, .. }
            | Self::ModeClipOperationDone { outcome, .. } => ClipStep::Done { outcome },
            Self::Downloaded {
                sha256,
                path,
                operation,
                ..
            }
            | Self::EffectClipDownloaded {
                sha256,
                path,
                operation,
                ..
            }
            | Self::ModeClipDownloaded {
                sha256,
                path,
                operation,
                ..
            } => ClipStep::Downloaded {
                sha256,
                path,
                operation,
            },
            Self::ExternalDownloaded {
                sha256,
                path,
                operation,
                attempt_id,
                ..
            } => ClipStep::Downloaded {
                sha256,
                path,
                operation: operation.as_deref().unwrap_or(attempt_id),
            },
            // A mode hand-in has no operation; its clip's path in the checkout names it.
            Self::ExternalModeClipDownloaded { sha256, path, .. } => ClipStep::Downloaded {
                sha256,
                path,
                operation: path,
            },
            Self::QuotaRefused { request_id, .. }
            | Self::EffectClipQuotaRefused { request_id, .. }
            | Self::ModeClipQuotaRefused { request_id, .. } => {
                ClipStep::QuotaRefused { request_id }
            }
            Self::StartFailed { .. }
            | Self::EffectClipStartFailed { .. }
            | Self::ModeClipStartFailed { .. } => ClipStep::StartFailed,
            Self::RejectedInReview { sha256, .. } | Self::ModeClipRejected { sha256, .. } => {
                ClipStep::Rejected { sha256 }
            }
            Self::RejectionWithdrawn { sha256, .. }
            | Self::ModeClipRejectionWithdrawn { sha256, .. } => {
                ClipStep::RejectionWithdrawn { sha256 }
            }
            Self::ImageRequestStarted { .. }
            | Self::ImageDownloaded { .. }
            | Self::ImageQuotaRefused { .. }
            | Self::ImageRequestFailed { .. }
            | Self::ExternalPinDownloaded { .. }
            | Self::ExternalPaidStart { .. }
            | Self::ExternalStillDownloaded { .. }
            | Self::PinInstalled { .. } => return None,
        })
    }
}

/// One step of a clip's history, common to unit, effect and mode clips.
enum ClipStep<'a> {
    /// A paid start request.
    Started { request_id: &'a str, model: &'a str },
    /// The service named the operation.
    Named { operation: &'a str, model: &'a str },
    /// The operation finished.
    Done { outcome: &'a OperationOutcome },
    /// The clip was downloaded and validated.
    Downloaded {
        sha256: &'a str,
        path: &'a str,
        operation: &'a str,
    },
    /// The start was refused for quota and cost nothing.
    QuotaRefused { request_id: &'a str },
    /// The start failed ambiguously.
    StartFailed,
    /// A reviewer rejected a download.
    Rejected { sha256: &'a str },
    /// A reviewer withdrew the rejection of a download.
    RejectionWithdrawn { sha256: &'a str },
}

/// One line of the ledger: when and in which run an event happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerRecord {
    /// UTC time, `YYYY-MM-DDThh:mm:ssZ`.
    pub time_utc: String,
    /// The same time in seconds since the Unix epoch.
    pub unix_seconds: u64,
    /// Identifier of the run that wrote the line.
    pub run_id: String,
    /// The event.
    #[serde(flatten)]
    pub event: LedgerEvent,
}

/// An open ledger that appends records for one run.
#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    run_id: String,
    file: std::fs::File,
    requests: u32,
}

impl Ledger {
    /// Opens `path` for appending, creating it and its directory if missing.
    ///
    /// # Errors
    /// [`LedgerError::Io`] if the file or directory cannot be created or opened.
    pub fn open(path: &Path, run_id: String) -> Result<Self, LedgerError> {
        let io = |source| LedgerError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(io)?;
        Ok(Self {
            path: path.to_path_buf(),
            run_id,
            file,
            requests: 0,
        })
    }

    /// The ledger file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The identifier written on every line of this run.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// A fresh request identifier, `<run id>/<n>`, counting from 1 within the run.
    pub fn next_request_id(&mut self) -> String {
        self.requests += 1;
        format!("{}/{}", self.run_id, self.requests)
    }

    /// Appends `event`, stamped with the current time, as one line, and syncs it to disk.
    ///
    /// # Errors
    /// [`LedgerError::Encode`] or [`LedgerError::Io`].
    pub fn append(&mut self, event: LedgerEvent) -> Result<LedgerRecord, LedgerError> {
        let unix_seconds = now_unix_seconds();
        let record = LedgerRecord {
            time_utc: format_utc(unix_seconds),
            unix_seconds,
            run_id: self.run_id.clone(),
            event,
        };
        let mut line = serde_json::to_string(&record).map_err(LedgerError::Encode)?;
        line.push('\n');
        let io = |source| LedgerError::Io {
            path: self.path.clone(),
            source,
        };
        self.file.write_all(line.as_bytes()).map_err(io)?;
        self.file.sync_data().map_err(io)?;
        Ok(record)
    }
}

/// One ledger record with the one-based line number it was read from.
///
/// Provenance files cite the `downloaded` line of a clip by this number (plan D-6).
#[derive(Debug, Clone, PartialEq)]
pub struct NumberedRecord {
    /// One-based line number in the ledger file.
    pub line: usize,
    /// The record on that line.
    pub record: LedgerRecord,
}

/// Reads every record of the ledger at `path`; a missing file is an empty ledger.
///
/// # Errors
/// [`LedgerError::Io`] if the file exists but cannot be read, or [`LedgerError::Malformed`]
/// naming the first line that is not a record. Blank lines are skipped.
pub fn read_ledger(path: &Path) -> Result<Vec<LedgerRecord>, LedgerError> {
    Ok(read_ledger_numbered(path)?
        .into_iter()
        .map(|numbered| numbered.record)
        .collect())
}

/// Reads every record of the ledger at `path` with its line number, as [`read_ledger`].
///
/// # Errors
/// As [`read_ledger`].
pub fn read_ledger_numbered(path: &Path) -> Result<Vec<NumberedRecord>, LedgerError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(LedgerError::Io {
                path: path.to_path_buf(),
                source,
            })
        }
    };
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            serde_json::from_str(line)
                .map(|record| NumberedRecord {
                    line: index + 1,
                    record,
                })
                .map_err(|source| LedgerError::Malformed {
                    path: path.to_path_buf(),
                    line: index + 1,
                    source,
                })
        })
        .collect()
}

/// An operation that was named and has not reached a terminal result or a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOperation {
    /// Operation resource name.
    pub operation: String,
    /// Model it runs on.
    pub model: String,
}

/// A downloaded clip that has not been rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedClip {
    /// Where it was stored.
    pub path: PathBuf,
    /// Its SHA-256.
    pub sha256: String,
    /// The operation that produced it.
    pub operation: String,
}

/// Everything the ledger says about one clip (`slug`, `state`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipHistory {
    /// Start requests that may have cost a generation.
    pub paid_attempts: u32,
    /// Attempts that ended without a usable clip: failed, filtered, Cloud Storage only, an
    /// ambiguous start failure, or rejected in review.
    pub unusable_results: u32,
    /// The operation to resume, if one is outstanding.
    pub pending: Option<PendingOperation>,
    /// The latest download that was not rejected.
    pub downloaded: Option<DownloadedClip>,
    /// Every operation ever named for this clip.
    pub named_operations: BTreeSet<String>,
    /// SHA-256 of every clip downloaded for this clip.
    pub downloaded_sha256: BTreeSet<String>,
    /// SHA-256 of every clip rejected in review and not withdrawn since.
    pub rejected_sha256: BTreeSet<String>,
}

/// What a ledger says, folded per clip. See the module docs.
#[derive(Debug, Clone, Default)]
pub struct LedgerHistory {
    clips: BTreeMap<(String, AnimState), ClipHistory>,
    /// Effect clips by (`set`, `element`).
    effect_clips: BTreeMap<(String, String), ClipHistory>,
    /// Mode clips by (`slug`, `stance`, `slot`).
    mode_clips: BTreeMap<(String, String, SliceKey), ClipHistory>,
    /// Handed-in damaged clips by (`slug`, base state).
    damaged_clips: BTreeMap<(String, AnimState), ClipHistory>,
    failure_kinds: BTreeSet<String>,
    /// `(request id, model)` of every start request, in ledger order.
    starts: Vec<(String, String)>,
    quota_refused: BTreeSet<String>,
}

impl LedgerHistory {
    /// Folds `records` in order.
    #[must_use]
    pub fn from_records(records: &[LedgerRecord]) -> Self {
        let mut history = Self::default();
        for record in records {
            history.apply(record);
        }
        history
    }

    /// Reads and folds the ledger at `path`.
    ///
    /// # Errors
    /// As [`read_ledger`].
    pub fn load(path: &Path) -> Result<Self, LedgerError> {
        Ok(Self::from_records(&read_ledger(path)?))
    }

    fn apply(&mut self, record: &LedgerRecord) {
        let event = &record.event;
        let Some(step) = event.clip_step() else {
            self.apply_unkeyed(event);
            return;
        };
        let clip = if let Some((set, element)) = event.effect_clip() {
            self.effect_clips
                .entry((set.to_string(), element.to_string()))
                .or_default()
        } else if let Some((slug, stance, slot)) = event.mode_clip() {
            self.mode_clips
                .entry((slug.to_string(), stance.to_string(), slot))
                .or_default()
        } else if let Some((slug, state)) = event.clip() {
            self.clips.entry((slug.to_string(), state)).or_default()
        } else if let Some((slug, state)) = event.damaged_clip() {
            self.damaged_clips
                .entry((slug.to_string(), state))
                .or_default()
        } else {
            return;
        };
        match step {
            ClipStep::Started { request_id, model } => {
                clip.paid_attempts += 1;
                self.starts
                    .push((request_id.to_string(), model.to_string()));
            }
            ClipStep::Named { operation, model } => {
                clip.named_operations.insert(operation.to_string());
                clip.pending = Some(PendingOperation {
                    operation: operation.to_string(),
                    model: model.to_string(),
                });
            }
            ClipStep::Done { outcome } => {
                if !outcome.has_video() {
                    clip.pending = None;
                    clip.unusable_results += 1;
                }
                if let Some(kind) = outcome.failure_kind() {
                    self.failure_kinds.insert(kind);
                }
            }
            ClipStep::Downloaded {
                sha256,
                path,
                operation,
            } => {
                clip.pending = None;
                clip.downloaded_sha256.insert(sha256.to_string());
                if !clip.rejected_sha256.contains(sha256) {
                    clip.downloaded = Some(DownloadedClip {
                        path: PathBuf::from(path),
                        sha256: sha256.to_string(),
                        operation: operation.to_string(),
                    });
                }
            }
            ClipStep::QuotaRefused { request_id } => {
                clip.paid_attempts = clip.paid_attempts.saturating_sub(1);
                self.quota_refused.insert(request_id.to_string());
            }
            ClipStep::StartFailed => clip.unusable_results += 1,
            ClipStep::Rejected { sha256 } => {
                clip.rejected_sha256.insert(sha256.to_string());
                clip.unusable_results += 1;
                if clip.downloaded.as_ref().is_some_and(|d| d.sha256 == sha256) {
                    clip.downloaded = None;
                }
            }
            ClipStep::RejectionWithdrawn { sha256 } => {
                // Undoes exactly one rejection's effect on the counts; the clip does not
                // become the slice's download awaiting review again (it was reviewed).
                if clip.rejected_sha256.remove(sha256) {
                    clip.unusable_results = clip.unusable_results.saturating_sub(1);
                }
            }
        }
    }

    /// Folds an event that names no clip: an image-model start is a paid start at its model's
    /// price unless the service refused it for quota, and an outside paid start is a paid start
    /// keyed by [`external_start_key`] of its service request id.
    fn apply_unkeyed(&mut self, event: &LedgerEvent) {
        match event {
            LedgerEvent::ImageRequestStarted {
                request_id, model, ..
            } => self.starts.push((request_id.clone(), model.clone())),
            LedgerEvent::ExternalPaidStart {
                service_request_id,
                model,
                ..
            } => self
                .starts
                .push((external_start_key(service_request_id), model.clone())),
            LedgerEvent::ImageQuotaRefused { request_id, .. } => {
                self.quota_refused.insert(request_id.clone());
            }
            _ => {}
        }
    }

    /// The history of one clip, if the ledger mentions it.
    #[must_use]
    pub fn clip(&self, slug: &str, state: AnimState) -> Option<&ClipHistory> {
        self.clips.get(&(slug.to_string(), state))
    }

    /// The history of one slice's clips of `slug`'s default atlas, if the ledger mentions it: a
    /// state's ([`Self::clip`]) or a damaged variant's (its hand-ins); `None` for a morph, whose
    /// clips belong to a mode atlas ([`Self::mode_clip`]).
    #[must_use]
    pub fn slice_clip(&self, slug: &str, slot: SliceKey) -> Option<&ClipHistory> {
        match slot {
            SliceKey::Action(state) => self.clip(slug, state),
            SliceKey::Damaged(state) => self.damaged_clips.get(&(slug.to_string(), state)),
            SliceKey::Morph(_) => None,
        }
    }

    /// The history of one effect element's clips, if the ledger mentions it.
    #[must_use]
    pub fn effect_clip(&self, set: &str, element: &str) -> Option<&ClipHistory> {
        self.effect_clips
            .get(&(set.to_string(), element.to_string()))
    }

    /// The history of one mode clip (`slug`'s `slot` in catalog mode `stance`), if the ledger
    /// mentions it.
    #[must_use]
    pub fn mode_clip(&self, slug: &str, stance: &str, slot: SliceKey) -> Option<&ClipHistory> {
        self.mode_clips
            .get(&(slug.to_string(), stance.to_string(), slot))
    }

    /// Whether a failure of `kind` (see [`OperationOutcome::failure_kind`]) was recorded.
    #[must_use]
    pub fn knows_failure(&self, kind: &str) -> bool {
        self.failure_kinds.contains(kind)
    }

    /// The model of every start that may have cost a generation, in ledger order: every
    /// `request_started`, `image_request_started`, `effect_clip_request_started`,
    /// `mode_clip_request_started` and `external_paid_start` line except
    /// those the service refused for quota (those cost nothing).
    /// A start that failed ambiguously counts, because it may have started paid work.
    pub fn paid_start_models(&self) -> impl Iterator<Item = &str> {
        self.starts
            .iter()
            .filter(|(id, _)| !self.quota_refused.contains(id))
            .map(|(_, model)| model.as_str())
    }
}

/// The key under which an `external_paid_start` line's start is held among the paid starts:
/// `external:<service request id>`. The prefix keeps it apart from this pipeline's own request
/// ids (`<run id>/<n>`), so no quota refusal of ours can cancel it.
#[must_use]
pub fn external_start_key(service_request_id: &str) -> String {
    format!("external:{service_request_id}")
}

/// Seconds since the Unix epoch now, or 0 if the clock is before it.
#[must_use]
pub fn now_unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Formats Unix seconds as `YYYY-MM-DDThh:mm:ssZ` in UTC (proleptic Gregorian calendar).
#[must_use]
pub fn format_utc(unix_seconds: u64) -> String {
    let days = unix_seconds / SECONDS_PER_DAY;
    let rem = unix_seconds % SECONDS_PER_DAY;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Converts days since 1970-01-01 to a (year, month, day) civil date.
///
/// Howard Hinnant's `civil_from_days`, restricted to dates on or after the epoch so that all
/// arithmetic is unsigned. Eras are 400-year cycles of 146,097 days.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// A run identifier: the UTC start time and the process id, `YYYYMMDDThhmmssZ-<pid>`.
#[must_use]
pub fn new_run_id() -> String {
    let stamp: String = format_utc(now_unix_seconds())
        .chars()
        .filter(|c| !matches!(c, '-' | ':'))
        .collect();
    format!("{stamp}-{}", std::process::id())
}

/// SHA-256 of `bytes` as lowercase hex.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            use std::fmt::Write as _;
            // Writing to a String cannot fail.
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// SHA-256 of the file at `path` as lowercase hex.
///
/// # Errors
/// [`LedgerError::Io`] if the file cannot be read.
pub fn sha256_file(path: &Path) -> Result<String, LedgerError> {
    let bytes = std::fs::read(path).map_err(|source| LedgerError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(sha256_hex(&bytes))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn utc_formatting_matches_known_instants() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(format_utc(1_793_750_400), "2026-11-04T00:00:00Z");
        assert_eq!(format_utc(4_102_444_800), "2100-01-01T00:00:00Z");
    }

    #[test]
    fn sha256_matches_the_fips_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn failure_kinds_distinguish_codes() {
        let failed = |code| OperationOutcome::Failed {
            code,
            message: String::new(),
        };
        assert_eq!(
            failed(Some(13)).failure_kind().as_deref(),
            Some("failed:13")
        );
        assert_eq!(failed(None).failure_kind().as_deref(), Some("failed:none"));
        assert_eq!(OperationOutcome::VideoInline.failure_kind(), None);
        assert!(!OperationOutcome::GcsUri { uri: String::new() }.has_video());
    }

    #[test]
    fn api_modes_round_trip_and_existing_names_keep_parsing() {
        for (mode, name) in [
            (ApiMode::GeminiApi, "\"gemini_api\""),
            (ApiMode::VertexExpress, "\"vertex_express\""),
            (ApiMode::VertexOAuth, "\"vertex_oauth\""),
        ] {
            let encoded = serde_json::to_string(&mode).expect("encode");
            assert_eq!(encoded, name);
            let decoded: ApiMode = serde_json::from_str(name).expect("decode");
            assert_eq!(decoded, mode);
        }
        assert_eq!(ApiMode::VertexOAuth.label(), "Vertex AI (OAuth)");
    }
}
