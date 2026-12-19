//! Import of clips and start pictures that an outside generator made with its own tokens and
//! handed in under `docs/media/veo-handin/` (request documents `docs/media/veo-video-requests.md`
//! §4 and §6, and `veo-video-requests-batch-2.md` §7 and §9; guide `docs/media/README.md`).
//!
//! # Responsibility
//! - **Format.** [`Handin`] is one folder's `handin.json`: who generated, at what cost to this
//!   project (always 0), and every attempt, rejected ones included. A clip folder
//!   (`<slug>/<state>/`) holds [`ClipAttempt`]s, a pin folder (`<slug>/pin/`) [`PinAttempt`]s.
//! - **Checking.** [`import_handin`] checks one attempt before anything is recorded: the file is
//!   present and its SHA-256 is the recorded one; it has the request's format (H.264,
//!   1280×720, 24 fps, the requested duration, a sound track; a pin is a 1280×720 PNG); its
//!   prompt is the one the catalog would send for that identity and state, unless the hand-in
//!   documents a deliberate variant (`prompt_variant`); and a clip's start and end pictures are
//!   the identity's installed pin. Pins are checked in `handin_pin`.
//! - **Recording.** A clip that passes becomes one `external_downloaded` ledger line, a pin one
//!   `external_pin_downloaded` line. Both are free: neither is a start request, so the budget of
//!   `media/veo_budget.ron` does not count them.
//!
//! # How it fits
//! `asset_baker import-handin <dir>` runs [`import_handin`]. After it, the existing commands treat
//! a handed-in clip as they treat a pipeline download: `review` shows it (and its prompt variant,
//! [`external_note`]), `install-clip` installs it, `bake-unit-videos` records its origin as
//! `ClipOrigin::ExternalVeo` and `audit-media --strict` verifies that origin against the line.
//! `install-pin` copies a recorded pin into `assets/ai_keyframes/` (`handin_pin::install_pin`).
//!
//! # Invariants
//! - Nothing is recorded for a file that is not present, whose bytes differ from the hand-in's
//!   hash, or whose format, prompt or pictures do not match the request; each refusal is a typed
//!   [`HandinError`].
//! - A refusal writes nothing; an accepted attempt writes exactly one line.
//! - The same bytes are never recorded twice for the same identity and state.
//! - File names come only from ids made of `[A-Za-z0-9_-]`, so a hand-in cannot name a file
//!   outside its folder.

use crate::error::BakerError;
use crate::ffmpeg_importer::{probe_video, VideoProbe};
use crate::ledger::{
    sha256_hex, ClipGenerator, Ledger, LedgerError, LedgerEvent, LedgerHistory, LedgerRecord,
};
use crate::manifest::SliceKey;
use crate::prompts::{build_action_prompt_on, KeyframeSource, MediaStyle};
use crate::style_generations::StyleRef;
use crate::veo_client::VeoRequestSettings;
use crate::veo_plan::{parse_state, published_states, resolve_keyframe, state_slug};
use serde::Deserialize;
use sim_core::UnitCatalog;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The record file of every hand-in folder.
pub const HANDIN_FILE: &str = "handin.json";

/// The `format_version` of `handin.json` this module reads.
pub const HANDIN_FORMAT_VERSION: u32 = 1;

/// The folder name, in place of a state, of an identity's start picture (pin).
pub const PIN_FOLDER: &str = "pin";

/// Frame size of every requested clip and pin, in pixels: Veo 3.1 at 720p, 16:9.
pub const HANDIN_FRAME_SIZE: (u32, u32) = (1280, 720);

/// Frame rate of every requested clip, frames per second (what the service returns).
pub const HANDIN_CLIP_FPS: &str = "24/1";

/// Video codec of every requested clip, as ffprobe names it.
pub const HANDIN_CLIP_CODEC: &str = "h264";

/// Largest difference, in seconds, between a clip's measured duration and the requested one.
/// Veo returns 4.0 to 4.05 s for a 4 s request.
pub const DURATION_TOLERANCE_SECONDS: f64 = 0.25;

/// Failures to read, check or record a hand-in. Each refusal names what to fix.
#[derive(Debug, thiserror::Error)]
pub enum HandinError {
    /// A file could not be read.
    #[error("hand-in I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// `handin.json` (or a request list) is not valid JSON of the documented shape.
    #[error("'{path}' is not a valid hand-in record: {source}")]
    Malformed {
        /// The file.
        path: PathBuf,
        /// Parser error.
        #[source]
        source: serde_json::Error,
    },
    /// `handin.json` has a format version this module does not read.
    #[error("'{path}' has format_version {version}; only {HANDIN_FORMAT_VERSION} is read")]
    UnsupportedFormatVersion {
        /// The file.
        path: PathBuf,
        /// The recorded version.
        version: u32,
    },
    /// The folder is not `<slug>/<state>` (or `<slug>/pin`) of the identity `handin.json` names.
    #[error("'{dir}' is not the hand-in folder of {slug} {state} (expected .../{slug}/{state}/)")]
    WrongFolder {
        /// The folder.
        dir: PathBuf,
        /// The slug the record names.
        slug: String,
        /// The state (or `pin`) the record names.
        state: String,
    },
    /// The hand-in says the generation cost this project money, which would need the budget.
    #[error("'{path}' records a cost of {cost} USD to this project; hand-ins must be free (0)")]
    NotFree {
        /// The record.
        path: PathBuf,
        /// The recorded cost.
        cost: f64,
    },
    /// The record's `state` names no animation state (nor `pin`).
    #[error(transparent)]
    UnknownState(#[from] crate::veo_plan::UnknownState),
    /// A catalog, media style, ffprobe or FFmpeg failure.
    #[error(transparent)]
    Baker(Box<BakerError>),
    /// The ledger could not be read or written.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    /// No attempt was named and the record does not have exactly one to import.
    #[error("'{path}': {reason}; name the attempt with --attempt")]
    NoAttemptChosen {
        /// The record.
        path: PathBuf,
        /// Why none could be chosen.
        reason: String,
    },
    /// The chosen attempt cannot be imported.
    #[error("attempt '{attempt}' cannot be imported: {reason}")]
    AttemptNotImportable {
        /// The attempt's id.
        attempt: String,
        /// Why not.
        reason: String,
    },
    /// An attempt id that could name a file outside its folder.
    #[error("attempt id '{attempt}' must be non-empty and use only [A-Za-z0-9_-]")]
    InvalidAttemptId {
        /// The id.
        attempt: String,
    },
    /// A file the attempt names is not in the hand-in folder.
    #[error("'{path}' is missing; nothing is recorded for a file that is not present")]
    FileMissing {
        /// The expected file.
        path: PathBuf,
    },
    /// A file's bytes differ from the hash the hand-in records.
    #[error("'{path}' has SHA-256 {actual}, but the hand-in records {recorded:?}")]
    HashMismatch {
        /// The file.
        path: PathBuf,
        /// The recorded hash.
        recorded: Option<String>,
        /// The file's hash.
        actual: String,
    },
    /// A file does not have the requested format.
    #[error("'{path}' does not have the requested format: {reason}")]
    FormatMismatch {
        /// The file.
        path: PathBuf,
        /// Every difference found.
        reason: String,
    },
    /// The recorded `prompt_sha256` is not the SHA-256 of the recorded prompt text.
    #[error("attempt '{attempt}': prompt_sha256 {recorded} is not the SHA-256 of its prompt text ({actual})")]
    PromptShaInconsistent {
        /// The attempt.
        attempt: String,
        /// The recorded hash.
        recorded: String,
        /// The hash of the recorded text.
        actual: String,
    },
    /// The hand-in names a style generation `media_style.ron` does not register.
    #[error("attempt '{attempt}' names style generation '{style_version}', which media_style.ron does not register")]
    UnknownStyleVersion {
        /// The attempt.
        attempt: String,
        /// The generation it names.
        style_version: String,
    },
    /// The text sent differs from the requested one and the hand-in documents no variant.
    #[error("attempt '{attempt}': the {what} sent (SHA-256 {recorded}) is not the requested one ({expected}); a deliberate variant must say why in prompt_variant")]
    PromptMismatch {
        /// The attempt.
        attempt: String,
        /// `prompt` or `negative prompt`.
        what: &'static str,
        /// SHA-256 of the requested text, `none` for no text.
        expected: String,
        /// SHA-256 of the text sent, `none` for no text.
        recorded: String,
    },
    /// The hand-in declares a prompt variant, but both texts are the requested ones.
    #[error(
        "attempt '{attempt}' declares a prompt_variant but sent the requested texts; remove it"
    )]
    NeedlessVariant {
        /// The attempt.
        attempt: String,
    },
    /// The start or end picture sent is not the identity's installed pin.
    #[error(
        "attempt '{attempt}': the {what} sent was {recorded:?}, but the request's is {expected:?}"
    )]
    PictureMismatch {
        /// The attempt.
        attempt: String,
        /// `start picture` or `end picture`.
        what: &'static str,
        /// SHA-256 of the requested picture, `None` for text to video.
        expected: Option<String>,
        /// SHA-256 the hand-in records.
        recorded: Option<String>,
    },
    /// The identity's state would start on a frame of its Idle clip, which cannot be checked
    /// before that pin is installed.
    #[error("{slug} {state} has no installed pin to compare the start picture with; install the pin (install-pin) first")]
    NoPinInstalled {
        /// Catalog slug.
        slug: String,
        /// The state.
        state: String,
    },
    /// The ledger already records these bytes for this identity and state.
    #[error("'{path}' (SHA-256 {sha256}) is already recorded in the ledger")]
    AlreadyRecorded {
        /// The file.
        path: PathBuf,
        /// Its hash.
        sha256: String,
    },
    /// An image-model pin's prompt cannot be checked without the request list.
    #[error("{slug}: an image-model pin's prompt is checked against the request list; pass --requests <veo-video-requests-*.json>")]
    PinPromptUnverifiable {
        /// Catalog slug.
        slug: String,
    },
    /// The request list names no pin for the identity, or names one inconsistently.
    #[error("request list '{path}': {reason}")]
    RequestListInvalid {
        /// The request list.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// A pin is not the scale and crop of the image model's original, or not frame 0 of its
    /// seed clip: it was edited, drawn or composited.
    #[error("'{path}' is not derived from the generator's file as recorded: {reason}")]
    PinNotDerived {
        /// The pin.
        path: PathBuf,
        /// What differs.
        reason: String,
    },
    /// `install-pin` was given a picture the ledger does not record for the identity.
    #[error("'{path}' has no external_pin_downloaded line for {slug} in the ledger; import its hand-in first")]
    PinNotRecorded {
        /// The picture.
        path: PathBuf,
        /// Catalog slug.
        slug: String,
    },
    /// An authored JPEG pin would be used before the installed PNG.
    #[error("'{path}' exists and the baker reads it before the PNG pin; remove it first")]
    PinShadowed {
        /// The JPEG.
        path: PathBuf,
    },
    /// Hand-in v2: the clip's file stem is not `<catalog slug>_<state word>` of a state the
    /// identity publishes (module `handin_media`).
    #[error("media clip '{clip}': {reason}")]
    MediaClipName {
        /// The clip's file stem.
        clip: String,
        /// What is wrong.
        reason: String,
    },
    /// Hand-in v2: the generation log has no single, well-formed entry for the clip.
    #[error("generation log '{log}', clip '{clip}': {reason}")]
    MediaLogEntry {
        /// The log.
        log: PathBuf,
        /// The clip's file name.
        clip: String,
        /// What is wrong.
        reason: String,
    },
    /// Hand-in v2: the request list has no prompt for the clip.
    #[error("request list '{prompts}' has no prompt for clip '{clip}'")]
    MediaPromptMissing {
        /// The request list.
        prompts: PathBuf,
        /// The clip's file stem.
        clip: String,
    },
    /// Hand-in v2: the clip's prompt does not carry the style generation's sentence, so the
    /// clip was not asked on that generation.
    #[error(
        "clip '{clip}': its prompt does not carry style generation '{style_version}': {message}"
    )]
    MediaPromptStyle {
        /// The clip's file stem.
        clip: String,
        /// The generation.
        style_version: String,
        /// What is missing.
        message: String,
    },
    /// Hand-in v2: the log names a start picture made from a keyframe of another identity, or
    /// of another state than the clip's own or Idle.
    #[error("clip '{clip}': the generation log names the start picture '{picture}', which is not a keyframe of the clip's own state or Idle of its identity")]
    MediaPictureForeign {
        /// The clip's file stem.
        clip: String,
        /// The picture the log names.
        picture: String,
    },
    /// Hand-in v2: no one is named as the agent who ran the generator.
    #[error("hand-in v2 needs a non-blank --agent: who ran the generator")]
    MediaAgentBlank,
    /// Hand-in v2 of a mode clip (`<slug>-<mode>_<slice>`, plan `2026-12-17-mode-handin-v2.md`
    /// D-1): the slug has no such catalog mode, the mode never shows the slice, the slice is a
    /// damaged variant (a mode atlas has none), or `media_style.ron` has no `modes` entry for
    /// the mode.
    #[error("mode clip '{clip}': {reason}")]
    MediaModeClip {
        /// The clip's file stem.
        clip: String,
        /// What is wrong.
        reason: String,
    },
    /// Hand-in v2 of a mode clip: a picture the generation log names breaks the slice's picture
    /// rule (plan `2026-12-17-mode-handin-v2.md` D-5), or a keyframe the rule needs is missing
    /// from the checkout.
    #[error("mode clip '{clip}' ({slot}), picture '{file}': {reason}")]
    MediaPicture {
        /// The clip's file stem.
        clip: String,
        /// The slice, as its stem (`enter`, `idle`, ...).
        slot: String,
        /// The keyframe file concerned, relative to the checkout, or the log's picture column.
        file: String,
        /// What is wrong.
        reason: String,
    },
}

impl From<BakerError> for HandinError {
    fn from(error: BakerError) -> Self {
        Self::Baker(Box::new(error))
    }
}

// --- The format of handin.json ---------------------------------------------------------------

/// Who generated the attempts of a hand-in.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    /// The service used (`Gemini API`, `Vertex AI`, ...).
    pub environment: String,
    /// Who ran it, without account details.
    pub agent: String,
    /// What it cost this project, in US dollars. Must be 0.
    pub cost_to_this_project_usd: f64,
}

/// The outside generator's verdict on one attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The attempt it ranks best.
    Proposed,
    /// A committed alternative.
    RunnerUp,
    /// Rejected against the acceptance criteria; its file is not committed.
    Rejected,
    /// The best of attempts that all missed a criterion, with notes.
    BestEffort,
    /// The service refused or filtered the request; there is no file.
    Failed,
}

impl Verdict {
    /// Whether an attempt with this verdict has a committed file that may be imported.
    #[must_use]
    pub fn importable(self) -> bool {
        matches!(self, Self::Proposed | Self::RunnerUp | Self::BestEffort)
    }
}

/// One clip attempt of a clip folder's `handin.json` (batch 1 §4.3).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipAttempt {
    /// The attempt's id and the clip's file stem (`<operation_stem>.mp4`).
    pub operation_stem: String,
    /// The service's operation resource name, if it gave one.
    pub operation: Option<String>,
    /// When the attempt was made (UTC).
    pub date_utc: String,
    /// Model identifier.
    pub model: String,
    /// The exact prompt text sent.
    pub prompt: String,
    /// SHA-256 of the UTF-8 prompt, lowercase hex.
    pub prompt_sha256: String,
    /// The exact negative prompt sent, if any.
    pub negative_prompt: Option<String>,
    /// SHA-256 of the start picture sent, if any.
    pub start_image_sha256: Option<String>,
    /// SHA-256 of the end picture sent as `lastFrame`, if any.
    pub last_frame_sha256: Option<String>,
    /// The generation parameters sent, as the service names them.
    pub parameters: BTreeMap<String, serde_json::Value>,
    /// SHA-256 of the returned file, `None` when the service returned none.
    pub file_sha256: Option<String>,
    /// Whether the file is committed in the folder.
    pub file_committed: bool,
    /// The generator's verdict.
    pub verdict: Verdict,
    /// One line against the acceptance criteria.
    pub reason: String,
    /// Why the prompt or negative prompt deliberately differs from the requested one; absent
    /// when the requested texts were sent.
    #[serde(default)]
    pub prompt_variant: Option<String>,
    /// The style generation (`media_style.ron` `style.versions`) the texts were composed on;
    /// absent when the hand-in does not say, and then the registered generations are tried
    /// ([`HandinContext::match_generation`]).
    #[serde(default)]
    pub style_version: Option<String>,
}

/// One start-picture attempt of a pin folder's `handin.json` (batch 2 §7).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinAttempt {
    /// The attempt's id.
    pub attempt_id: String,
    /// How the picture was made.
    pub method: crate::ledger::PinMethod,
    /// When the attempt was made (UTC).
    pub date_utc: String,
    /// Model identifier.
    pub model: String,
    /// The exact prompt text sent.
    pub prompt: String,
    /// SHA-256 of the UTF-8 prompt, lowercase hex.
    pub prompt_sha256: String,
    /// The exact negative prompt sent, if any.
    pub negative_prompt: Option<String>,
    /// The generation parameters sent.
    pub parameters: BTreeMap<String, serde_json::Value>,
    /// The Veo operation of a seed, if any.
    pub operation: Option<String>,
    /// The file stem of a seed clip (`<stem>.mp4`); defaults to the operation's last segment,
    /// else the attempt id.
    #[serde(default)]
    pub operation_stem: Option<String>,
    /// SHA-256 of the file the service returned (the `.mp4` of a seed).
    pub original_file_sha256: Option<String>,
    /// Size of that file's picture, `<width>x<height>`.
    pub original_size: Option<String>,
    /// The scale-and-crop or frame-extraction command; `None` for an untouched picture.
    pub transform: Option<String>,
    /// SHA-256 of `<slug>_idle.png`, `None` when the attempt gave no pin.
    pub pin_sha256: Option<String>,
    /// Whether the pin is committed in the folder.
    pub file_committed: bool,
    /// The generator's verdict.
    pub verdict: Verdict,
    /// One line against the acceptance criteria.
    pub reason: String,
    /// Why the prompt deliberately differs from the requested one; absent otherwise.
    #[serde(default)]
    pub prompt_variant: Option<String>,
    /// The style generation a Veo seed's texts were composed on; absent when the hand-in does
    /// not say, and then the registered generations are tried
    /// ([`HandinContext::match_generation`]). An image-model pin's prompt is the request
    /// list's, so it names none.
    #[serde(default)]
    pub style_version: Option<String>,
}

/// One hand-in folder's `handin.json`, with attempts of type `A`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handin<A> {
    /// Must be [`HANDIN_FORMAT_VERSION`].
    pub format_version: u32,
    /// Catalog slug.
    pub slug: String,
    /// The state's file stem (`idle`, `walk`, ...), or [`PIN_FOLDER`].
    pub state: String,
    /// The request's ID in the request documents, if given.
    #[serde(default)]
    pub request_id: Option<String>,
    /// Who generated.
    pub generator: Generator,
    /// Every attempt, in the order made.
    pub attempts: Vec<A>,
    /// Anything the reviewer should know.
    #[serde(default)]
    pub notes: Option<String>,
}

/// A `handin.json` read from disk, with its path and the SHA-256 of its bytes.
#[derive(Debug, Clone)]
pub struct HandinSource {
    /// The hand-in folder.
    pub dir: PathBuf,
    /// The record's path.
    pub path: PathBuf,
    /// The record's bytes.
    pub bytes: Vec<u8>,
    /// SHA-256 of the bytes.
    pub sha256: String,
}

impl HandinSource {
    /// Reads `dir/handin.json`.
    ///
    /// # Errors
    /// [`HandinError::FileMissing`] without one, [`HandinError::Io`] if it cannot be read.
    pub fn read(dir: &Path) -> Result<Self, HandinError> {
        let path = dir.join(HANDIN_FILE);
        let bytes = read_present(&path)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            sha256: sha256_hex(&bytes),
            path,
            bytes,
        })
    }

    /// The record parsed with attempts of type `A`, after its version, its folder and its cost
    /// are checked.
    ///
    /// # Errors
    /// [`HandinError::Malformed`], [`HandinError::UnsupportedFormatVersion`],
    /// [`HandinError::WrongFolder`] or [`HandinError::NotFree`].
    pub fn parse<A: serde::de::DeserializeOwned>(&self) -> Result<Handin<A>, HandinError> {
        let handin: Handin<A> =
            serde_json::from_slice(&self.bytes).map_err(|source| HandinError::Malformed {
                path: self.path.clone(),
                source,
            })?;
        if handin.format_version != HANDIN_FORMAT_VERSION {
            return Err(HandinError::UnsupportedFormatVersion {
                path: self.path.clone(),
                version: handin.format_version,
            });
        }
        let name = |path: Option<&Path>| {
            path.and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
        };
        let folder_state = name(Some(&self.dir));
        let folder_slug = name(self.dir.parent());
        if folder_state.as_deref() != Some(handin.state.as_str())
            || folder_slug.as_deref() != Some(handin.slug.as_str())
        {
            return Err(HandinError::WrongFolder {
                dir: self.dir.clone(),
                slug: handin.slug,
                state: handin.state,
            });
        }
        if handin.generator.cost_to_this_project_usd != 0.0 {
            return Err(HandinError::NotFree {
                path: self.path.clone(),
                cost: handin.generator.cost_to_this_project_usd,
            });
        }
        Ok(handin)
    }

    /// The `state` field alone, which says whether the folder holds a clip or a pin.
    ///
    /// # Errors
    /// [`HandinError::Malformed`] if the record has no string `state`.
    pub fn state(&self) -> Result<String, HandinError> {
        #[derive(Deserialize)]
        struct StateOnly {
            state: String,
        }
        serde_json::from_slice::<StateOnly>(&self.bytes)
            .map(|only| only.state)
            .map_err(|source| HandinError::Malformed {
                path: self.path.clone(),
                source,
            })
    }
}

/// Reads a file the hand-in names, distinguishing a missing file from an unreadable one.
pub(crate) fn read_present(path: &Path) -> Result<Vec<u8>, HandinError> {
    std::fs::read(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            HandinError::FileMissing {
                path: path.to_path_buf(),
            }
        } else {
            HandinError::Io {
                path: path.to_path_buf(),
                source,
            }
        }
    })
}

// --- What the checks compare against ---------------------------------------------------------

/// What [`import_handin`] checks a hand-in against: the run-time catalog and media data, the
/// installed pins, and the tools.
#[derive(Debug, Clone, Copy)]
pub struct HandinContext<'a> {
    /// The unit catalog loaded at run time.
    pub catalog: &'a UnitCatalog,
    /// `catalog/media_style.ron`, checked against the catalog.
    pub style: &'a MediaStyle,
    /// `media/veo_request.ron`: the duration and the global negative prompt.
    pub request: &'a VeoRequestSettings,
    /// The installed pins (`assets/ai_keyframes`).
    pub keyframes_dir: &'a Path,
    /// The ffprobe executable.
    pub ffprobe: &'a Path,
    /// The FFmpeg executable (frame 0 of a seed clip).
    pub ffmpeg: &'a Path,
    /// The requested image prompts of pins, from a request list (`--requests`), if given.
    pub pin_requests: Option<&'a crate::handin_pin::PinRequests>,
}

/// The texts the catalog would send for one clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedTexts {
    /// The composed prompt.
    pub prompt: String,
    /// The composed negative prompt, if any.
    pub negative_prompt: Option<String>,
}

impl HandinContext<'_> {
    /// The prompt and negative prompt `generate-veo` would send today for `slug`'s `state`,
    /// on the current style generation.
    ///
    /// # Errors
    /// Catalog and media-style errors, as [`crate::prompts::build_action_prompt`].
    pub fn requested_texts(
        &self,
        slug: &str,
        state: AnimState,
    ) -> Result<RequestedTexts, HandinError> {
        self.requested_texts_on(slug, state, self.style.style.current())
    }

    /// The prompt and negative prompt `generate-veo` sends for `slug`'s `state` on style
    /// generation `generation` (plan `2026-12-03-swarm-media` A1.3).
    ///
    /// # Errors
    /// Catalog and media-style errors, as [`crate::prompts::build_action_prompt`].
    pub fn requested_texts_on(
        &self,
        slug: &str,
        state: AnimState,
        generation: StyleRef<'_>,
    ) -> Result<RequestedTexts, HandinError> {
        let archetype = crate::veo_client::exact_catalog_archetype(slug, self.catalog)?;
        let action = self.style.actions.require(slug, &archetype.shape, state)?;
        Ok(RequestedTexts {
            prompt: build_action_prompt_on(self.catalog, self.style, slug, state, generation)?.text,
            negative_prompt: MediaStyle::clip_negative_prompt(
                self.request.negative_prompt.as_deref(),
                generation,
                action.clip_negative_terms().as_deref(),
            ),
        })
    }

    /// The requested texts an attempt is checked against, and the style generation the
    /// ledger records for it (A1.3):
    /// - an attempt that names a generation (`style_version`) is checked against that one,
    ///   which must be registered, and records it;
    /// - otherwise the registered generations are tried from newest to oldest, and the first
    ///   whose prompt and negative prompt are exactly the ones sent is taken and recorded;
    /// - when none matches, the current generation's texts are returned with no generation,
    ///   so [`check_texts`] refuses the attempt ([`HandinError::PromptMismatch`]) unless it
    ///   documents a prompt variant.
    ///
    /// # Errors
    /// [`HandinError::UnknownStyleVersion`], and catalog and media-style errors.
    pub fn match_generation(
        &self,
        (slug, state): (&str, AnimState),
        attempt: &str,
        (prompt, negative_prompt): (&str, Option<&str>),
        named: Option<&str>,
    ) -> Result<(RequestedTexts, Option<String>), HandinError> {
        if let Some(named) = named {
            let generation =
                self.style
                    .style
                    .get(named)
                    .ok_or_else(|| HandinError::UnknownStyleVersion {
                        attempt: attempt.to_string(),
                        style_version: named.to_string(),
                    })?;
            let texts = self.requested_texts_on(slug, state, generation)?;
            return Ok((texts, Some(generation.id.to_string())));
        }
        for generation in self.style.style.newest_first() {
            let texts = self.requested_texts_on(slug, state, generation)?;
            if texts.prompt == prompt && texts.negative_prompt.as_deref() == negative_prompt {
                return Ok((texts, Some(generation.id.to_string())));
            }
        }
        Ok((self.requested_texts(slug, state)?, None))
    }
}

/// `none`, or the SHA-256 of `text`, for refusal messages.
fn sha_or_none(text: Option<&str>) -> String {
    text.map_or_else(|| "none".to_string(), |text| sha256_hex(text.as_bytes()))
}

/// Checks the texts an attempt sent against the requested ones and returns the documented
/// variant, if any (trimmed and non-empty).
///
/// The recorded `prompt_sha256` must be the hash of the recorded text. A prompt or negative
/// prompt that differs from the request is accepted only with a `prompt_variant`, and a
/// `prompt_variant` is refused when nothing differs. `negative_optional` accepts an attempt
/// that sent no negative prompt at all (an image model may take none).
///
/// # Errors
/// [`HandinError::PromptShaInconsistent`], [`HandinError::PromptMismatch`] or
/// [`HandinError::NeedlessVariant`].
pub fn check_texts(
    attempt: &str,
    sent: (&str, &str, Option<&str>),
    requested: (&str, Option<&str>),
    variant: Option<&str>,
    negative_optional: bool,
) -> Result<Option<String>, HandinError> {
    let (prompt, prompt_sha256, negative) = sent;
    let (expected_prompt, expected_negative) = requested;
    let actual = sha256_hex(prompt.as_bytes());
    if actual != prompt_sha256 {
        return Err(HandinError::PromptShaInconsistent {
            attempt: attempt.to_string(),
            recorded: prompt_sha256.to_string(),
            actual,
        });
    }
    let variant = variant
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(str::to_string);
    let prompt_differs = actual != sha256_hex(expected_prompt.as_bytes());
    let negative_differs =
        negative != expected_negative && !(negative_optional && negative.is_none());
    if variant.is_some() {
        if !prompt_differs && !negative_differs {
            return Err(HandinError::NeedlessVariant {
                attempt: attempt.to_string(),
            });
        }
        return Ok(variant);
    }
    if prompt_differs {
        return Err(HandinError::PromptMismatch {
            attempt: attempt.to_string(),
            what: "prompt",
            expected: sha256_hex(expected_prompt.as_bytes()),
            recorded: actual,
        });
    }
    if negative_differs {
        return Err(HandinError::PromptMismatch {
            attempt: attempt.to_string(),
            what: "negative prompt",
            expected: sha_or_none(expected_negative),
            recorded: sha_or_none(negative),
        });
    }
    Ok(None)
}

/// Checks that `id` can name a file: non-empty, only `[A-Za-z0-9_-]`.
///
/// # Errors
/// [`HandinError::InvalidAttemptId`].
pub fn check_id(id: &str) -> Result<(), HandinError> {
    let valid = !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if valid {
        Ok(())
    } else {
        Err(HandinError::InvalidAttemptId {
            attempt: id.to_string(),
        })
    }
}

/// Reads `path` and checks its SHA-256 against `recorded`; returns the bytes' hash and length.
///
/// # Errors
/// [`HandinError::FileMissing`], [`HandinError::Io`] or [`HandinError::HashMismatch`].
pub fn check_hash(path: &Path, recorded: Option<&str>) -> Result<(String, u64), HandinError> {
    let bytes = read_present(path)?;
    let actual = sha256_hex(&bytes);
    if recorded != Some(actual.as_str()) {
        return Err(HandinError::HashMismatch {
            path: path.to_path_buf(),
            recorded: recorded.map(str::to_string),
            actual,
        });
    }
    Ok((actual, u64::try_from(bytes.len()).unwrap_or(u64::MAX)))
}

/// The streams of a clip as ffprobe reports them.
#[derive(Debug, Deserialize)]
struct StreamReport {
    #[serde(default)]
    streams: Vec<StreamEntry>,
}

/// One stream entry of [`StreamReport`].
#[derive(Debug, Deserialize)]
struct StreamEntry {
    codec_type: Option<String>,
    codec_name: Option<String>,
    r_frame_rate: Option<String>,
}

/// Checks that `path` is a complete clip of the request's format: H.264 video at
/// [`HANDIN_FRAME_SIZE`] and [`HANDIN_CLIP_FPS`], within [`DURATION_TOLERANCE_SECONDS`] of
/// `duration_seconds`, with a sound track. Returns the clip's probe.
///
/// # Errors
/// [`HandinError::FormatMismatch`] listing every difference, or a ffprobe failure.
pub fn check_clip_format(
    ffprobe: &Path,
    path: &Path,
    duration_seconds: u32,
) -> Result<VideoProbe, HandinError> {
    let mismatch = |reason: String| HandinError::FormatMismatch {
        path: path.to_path_buf(),
        reason,
    };
    let probe = probe_video(ffprobe, path).map_err(|error| match error {
        BakerError::VideoValidationFailed { reason, .. } => mismatch(reason),
        other => other.into(),
    })?;
    let output = Command::new(ffprobe)
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args(["-show_entries", "stream=codec_type,codec_name,r_frame_rate"])
        .args(["-of", "json", "-i"])
        .arg(path)
        .output()
        .map_err(|source| HandinError::Io {
            path: ffprobe.to_path_buf(),
            source,
        })?;
    let report: StreamReport = serde_json::from_slice(&output.stdout)
        .map_err(|error| mismatch(format!("ffprobe printed no stream list: {error}")))?;
    let video = report
        .streams
        .iter()
        .find(|stream| stream.codec_type.as_deref() == Some("video"));
    let mut problems = Vec::new();
    let codec = video.and_then(|stream| stream.codec_name.as_deref());
    if codec != Some(HANDIN_CLIP_CODEC) {
        problems.push(format!("video codec {codec:?}, not {HANDIN_CLIP_CODEC}"));
    }
    let rate = video.and_then(|stream| stream.r_frame_rate.as_deref());
    if rate != Some(HANDIN_CLIP_FPS) {
        problems.push(format!("frame rate {rate:?}, not {HANDIN_CLIP_FPS}"));
    }
    if (probe.width, probe.height) != HANDIN_FRAME_SIZE {
        let (width, height) = HANDIN_FRAME_SIZE;
        problems.push(format!(
            "{}x{}, not {width}x{height}",
            probe.width, probe.height
        ));
    }
    if (probe.duration_seconds - f64::from(duration_seconds)).abs() > DURATION_TOLERANCE_SECONDS {
        problems.push(format!(
            "{:.2} s, not about {duration_seconds} s",
            probe.duration_seconds
        ));
    }
    if !report
        .streams
        .iter()
        .any(|stream| stream.codec_type.as_deref() == Some("audio"))
    {
        problems.push("no sound track".to_string());
    }
    if problems.is_empty() {
        Ok(probe)
    } else {
        Err(mismatch(problems.join("; ")))
    }
}

/// The seed recorded in an attempt's parameters, if any (`seed` as a whole number).
#[must_use]
pub fn recorded_seed(parameters: &BTreeMap<String, serde_json::Value>) -> Option<u32> {
    parameters
        .get("seed")
        .and_then(serde_json::Value::as_u64)
        .and_then(|seed| u32::try_from(seed).ok())
}

/// The attempt to import: the one named, else the only `proposed` one, else the only
/// `best_effort` one. Returns its index.
///
/// # Errors
/// [`HandinError::NoAttemptChosen`], or [`HandinError::AttemptNotImportable`] for a named
/// attempt whose verdict has no committed file.
pub fn choose_attempt(
    record: &Path,
    attempts: &[(&str, Verdict)],
    named: Option<&str>,
) -> Result<usize, HandinError> {
    if let Some(named) = named {
        let index = attempts
            .iter()
            .position(|(id, _)| *id == named)
            .ok_or_else(|| HandinError::NoAttemptChosen {
                path: record.to_path_buf(),
                reason: format!("no attempt is named '{named}'"),
            })?;
        let verdict = attempts[index].1;
        if !verdict.importable() {
            return Err(HandinError::AttemptNotImportable {
                attempt: named.to_string(),
                reason: format!("its verdict is {verdict:?}"),
            });
        }
        return Ok(index);
    }
    for wanted in [Verdict::Proposed, Verdict::BestEffort] {
        let matching: Vec<usize> = attempts
            .iter()
            .enumerate()
            .filter(|(_, (_, verdict))| *verdict == wanted)
            .map(|(index, _)| index)
            .collect();
        match matching.as_slice() {
            [only] => return Ok(*only),
            [] => {}
            _ => {
                return Err(HandinError::NoAttemptChosen {
                    path: record.to_path_buf(),
                    reason: format!("{} attempts are {wanted:?}", matching.len()),
                })
            }
        }
    }
    Err(HandinError::NoAttemptChosen {
        path: record.to_path_buf(),
        reason: "no attempt is proposed or best_effort".to_string(),
    })
}

// --- Import ----------------------------------------------------------------------------------

/// What one hand-in folder is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandinKind {
    /// A clip of this state.
    Clip(AnimState),
    /// A clip of this state's damaged variant (hand-in v2 only; plan
    /// `2026-12-16-damaged-media-state.md` §5.4).
    Damaged(AnimState),
    /// The identity's start picture.
    Pin,
    /// A clip of this slice of one of the unit's mode atlases (hand-in v2 of a mode clip; the
    /// import's `attempt_id` is the clip's stem, which names the mode).
    ModeClip(crate::manifest::SliceKey),
}

/// What [`import_handin`] recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct HandinImport {
    /// Catalog slug.
    pub slug: String,
    /// A clip or a pin.
    pub kind: HandinKind,
    /// The attempt recorded.
    pub attempt_id: String,
    /// The recorded file.
    pub path: PathBuf,
    /// Its SHA-256.
    pub sha256: String,
    /// The documented prompt variant, if the attempt sent one.
    pub prompt_variant: Option<String>,
    /// The ledger line written.
    pub record: LedgerRecord,
}

/// Checks one attempt of the hand-in folder `dir` and records it in `ledger`. `records` is the
/// ledger as read before the import; `attempt` names the attempt, else the proposed one is
/// taken ([`choose_attempt`]).
///
/// # Errors
/// Any [`HandinError`]; on error nothing is written.
pub fn import_handin(
    context: &HandinContext<'_>,
    records: &[LedgerRecord],
    ledger: &mut Ledger,
    dir: &Path,
    attempt: Option<&str>,
) -> Result<HandinImport, HandinError> {
    let source = HandinSource::read(dir)?;
    if source.state()? == PIN_FOLDER {
        return crate::handin_pin::import_pin(context, records, ledger, &source, attempt);
    }
    import_clip(context, records, ledger, &source, attempt)
}

/// [`import_handin`] for a clip folder.
fn import_clip(
    context: &HandinContext<'_>,
    records: &[LedgerRecord],
    ledger: &mut Ledger,
    source: &HandinSource,
    attempt: Option<&str>,
) -> Result<HandinImport, HandinError> {
    let handin: Handin<ClipAttempt> = source.parse()?;
    let slug = handin.slug.as_str();
    let state = parse_state(&handin.state)?;
    published_states(context.catalog, slug, Some(&[state]))?;
    let ids: Vec<(&str, Verdict)> = handin
        .attempts
        .iter()
        .map(|a| (a.operation_stem.as_str(), a.verdict))
        .collect();
    let chosen = &handin.attempts[choose_attempt(&source.path, &ids, attempt)?];
    let id = chosen.operation_stem.as_str();
    check_id(id)?;
    let path = source.dir.join(format!("{id}.mp4"));
    if !chosen.file_committed {
        return Err(HandinError::AttemptNotImportable {
            attempt: id.to_string(),
            reason: "the hand-in says its file is not committed".to_string(),
        });
    }
    let (sha256, bytes) = check_hash(&path, chosen.file_sha256.as_deref())?;
    let probe = check_clip_format(context.ffprobe, &path, context.request.duration_seconds)?;
    let (requested, style_version) = context.match_generation(
        (slug, state),
        id,
        (&chosen.prompt, chosen.negative_prompt.as_deref()),
        chosen.style_version.as_deref(),
    )?;
    let prompt_variant = check_texts(
        id,
        (
            &chosen.prompt,
            &chosen.prompt_sha256,
            chosen.negative_prompt.as_deref(),
        ),
        (&requested.prompt, requested.negative_prompt.as_deref()),
        chosen.prompt_variant.as_deref(),
        false,
    )?;
    check_pictures(context, slug, state, chosen)?;
    let history = LedgerHistory::from_records(records);
    if history
        .clip(slug, state)
        .is_some_and(|clip| clip.downloaded_sha256.contains(&sha256))
    {
        return Err(HandinError::AlreadyRecorded { path, sha256 });
    }
    let record = ledger.append(LedgerEvent::ExternalDownloaded {
        slug: slug.to_string(),
        slot: SliceKey::Action(state),
        model: chosen.model.clone(),
        prompt: chosen.prompt.clone(),
        prompt_sha256: chosen.prompt_sha256.clone(),
        negative_prompt: chosen.negative_prompt.clone(),
        prompt_variant: prompt_variant.clone(),
        seed: recorded_seed(&chosen.parameters),
        operation: chosen.operation.clone(),
        attempt_id: id.to_string(),
        generator_environment: handin.generator.environment.clone(),
        generator_agent: handin.generator.agent.clone(),
        generated_utc: chosen.date_utc.clone(),
        request_id: handin.request_id.clone(),
        keyframe_sha256: chosen.start_image_sha256.clone(),
        last_frame_sha256: chosen.last_frame_sha256.clone(),
        style_version,
        handin: source.path.display().to_string(),
        handin_sha256: source.sha256.clone(),
        cost_usd_cents: 0,
        bytes,
        sha256: sha256.clone(),
        duration_seconds: probe.duration_seconds,
        frames: probe.packets,
        width: probe.width,
        height: probe.height,
        path: path.display().to_string(),
        generator: ClipGenerator::Veo,
        media: None,
    })?;
    Ok(HandinImport {
        slug: slug.to_string(),
        kind: HandinKind::Clip(state),
        attempt_id: id.to_string(),
        path,
        sha256,
        prompt_variant,
        record,
    })
}

/// Checks that a clip started on the picture the pipeline would send for `slug`'s `state` (the
/// identity's installed pin, or none for text to video), and that an end picture, if one was
/// sent, is that same pin.
fn check_pictures(
    context: &HandinContext<'_>,
    slug: &str,
    state: AnimState,
    attempt: &ClipAttempt,
) -> Result<(), HandinError> {
    let expected = match resolve_keyframe(context.keyframes_dir, slug, state) {
        KeyframeSource::None => None,
        KeyframeSource::File(path) | KeyframeSource::IdlePin(path) => {
            Some(sha256_hex(&read_present(&path)?))
        }
        KeyframeSource::ChainedFromIdle => {
            return Err(HandinError::NoPinInstalled {
                slug: slug.to_string(),
                state: state_slug(state).to_string(),
            })
        }
    };
    let mismatch = |what, recorded: &Option<String>| HandinError::PictureMismatch {
        attempt: attempt.operation_stem.clone(),
        what,
        expected: expected.clone(),
        recorded: recorded.clone(),
    };
    if attempt.start_image_sha256 != expected {
        return Err(mismatch("start picture", &attempt.start_image_sha256));
    }
    if attempt.last_frame_sha256.is_some() && attempt.last_frame_sha256 != expected {
        return Err(mismatch("end picture", &attempt.last_frame_sha256));
    }
    Ok(())
}

/// What `review` shows of a handed-in clip: who generated it, at no cost, and its documented
/// prompt variant with the text sent. `None` if the ledger's last record of the bytes
/// `sha256` for `slug`'s `state` is not an `external_downloaded` line.
#[must_use]
pub fn external_note(
    records: &[LedgerRecord],
    slug: &str,
    state: AnimState,
    sha256: &str,
) -> Option<String> {
    records.iter().rev().find_map(|record| match &record.event {
        LedgerEvent::ExternalDownloaded {
            slug: s,
            slot: st,
            sha256: h,
            model,
            attempt_id,
            generator_environment,
            generator_agent,
            prompt_variant,
            prompt,
            ..
        } if s == slug && *st == SliceKey::Action(state) && h == sha256 => {
            let variant = prompt_variant.as_ref().map_or_else(String::new, |reason| {
                format!("\n  PROMPT VARIANT: {reason}\n  prompt sent: {prompt}")
            });
            Some(format!(
                "handed in: outside generation by {generator_environment} ({generator_agent}), model {model}, attempt {attempt_id}, no cost to the budget{variant}"
            ))
        }
        _ => None,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn ids_that_could_leave_the_folder_are_refused() {
        for bad in ["", "../x", "a/b", "a.b", "name with space"] {
            assert!(matches!(
                check_id(bad),
                Err(HandinError::InvalidAttemptId { .. })
            ));
        }
        assert!(check_id("a1B2-c_3").is_ok());
    }

    #[test]
    fn the_proposed_attempt_is_chosen_and_a_tie_needs_a_name() {
        let record = Path::new("handin.json");
        let attempts = [
            ("a", Verdict::Rejected),
            ("b", Verdict::Proposed),
            ("c", Verdict::RunnerUp),
        ];
        assert_eq!(choose_attempt(record, &attempts, None).expect("chosen"), 1);
        assert_eq!(
            choose_attempt(record, &attempts, Some("c")).expect("named"),
            2
        );
        assert!(matches!(
            choose_attempt(record, &attempts, Some("a")),
            Err(HandinError::AttemptNotImportable { .. })
        ));
        let tie = [("a", Verdict::Proposed), ("b", Verdict::Proposed)];
        assert!(matches!(
            choose_attempt(record, &tie, None),
            Err(HandinError::NoAttemptChosen { .. })
        ));
        let best = [("a", Verdict::Failed), ("b", Verdict::BestEffort)];
        assert_eq!(choose_attempt(record, &best, None).expect("best effort"), 1);
    }

    #[test]
    fn texts_must_match_unless_a_variant_says_why() {
        let sha = |text: &str| sha256_hex(text.as_bytes());
        let ok = check_texts(
            "a",
            ("p", &sha("p"), Some("n")),
            ("p", Some("n")),
            None,
            false,
        );
        assert_eq!(ok.expect("matching"), None);
        assert!(matches!(
            check_texts(
                "a",
                ("p", &sha("q"), Some("n")),
                ("p", Some("n")),
                None,
                false
            ),
            Err(HandinError::PromptShaInconsistent { .. })
        ));
        assert!(matches!(
            check_texts(
                "a",
                ("q", &sha("q"), Some("n")),
                ("p", Some("n")),
                None,
                false
            ),
            Err(HandinError::PromptMismatch { what: "prompt", .. })
        ));
        assert!(matches!(
            check_texts("a", ("p", &sha("p"), None), ("p", Some("n")), None, false),
            Err(HandinError::PromptMismatch {
                what: "negative prompt",
                ..
            })
        ));
        assert_eq!(
            check_texts("a", ("p", &sha("p"), None), ("p", Some("n")), None, true)
                .expect("optional negative"),
            None
        );
        let variant = check_texts(
            "a",
            ("q", &sha("q"), Some("n")),
            ("p", Some("n")),
            Some(" shorter text "),
            false,
        );
        assert_eq!(variant.expect("variant").as_deref(), Some("shorter text"));
        assert!(matches!(
            check_texts(
                "a",
                ("p", &sha("p"), Some("n")),
                ("p", Some("n")),
                Some("why"),
                false
            ),
            Err(HandinError::NeedlessVariant { .. })
        ));
    }

    #[test]
    fn seeds_are_read_as_whole_numbers_only() {
        let mut parameters = BTreeMap::new();
        assert_eq!(recorded_seed(&parameters), None);
        parameters.insert("seed".to_string(), serde_json::json!(7));
        assert_eq!(recorded_seed(&parameters), Some(7));
        parameters.insert("seed".to_string(), serde_json::Value::Null);
        assert_eq!(recorded_seed(&parameters), None);
    }
}
