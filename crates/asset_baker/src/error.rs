//! Strongly-typed error domain for the asset baker pipeline.
//!
//! This module defines [`BakerError`], the exhaustive error enumeration representing
//! all failure modes encountered during video extraction, image processing,
//! procedural synthesis, atlas packing, and metadata serialization.

use std::path::PathBuf;
use thiserror::Error;

/// Exhaustive error enumeration for the asset baking pipeline.
#[derive(Debug, Error)]
pub enum BakerError {
    /// The retired batch command cannot truthfully identify unit-specific source media.
    #[error("explicit unit-specific sources are required; generate-defaults no longer copies one concept movie or substitutes procedural art. Use bake-unit-videos with authentic clips for one explicitly named unit, and audit-media to inspect the installed bundle")]
    ExplicitSourcesRequired,
    /// An I/O error occurred while interacting with the filesystem.
    #[error("I/O error while accessing '{path}': {source}")]
    Io {
        /// Filesystem path involved in the error.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The external FFmpeg binary was not found at the configured location.
    #[error("FFmpeg executable not found at '{path}'. Ensure ffmpeg is installed.")]
    FfmpegNotFound {
        /// Expected path to the FFmpeg executable.
        path: PathBuf,
    },

    /// FFmpeg process terminated with a non-zero exit code or stderr output.
    #[error("FFmpeg execution failed (exit code: {code:?}): {stderr}")]
    FfmpegExecutionFailed {
        /// Process exit status code, if available.
        code: Option<i32>,
        /// Captured standard error output from FFmpeg.
        stderr: String,
    },

    /// An error occurred during image decoding, encoding, or pixel manipulation.
    #[error("Image processing error for '{path}': {source}")]
    ImageProcessing {
        /// Filesystem path of the image being processed.
        path: PathBuf,
        /// Underlying image library error.
        #[source]
        source: image::ImageError,
    },

    /// An error occurred while serializing RON metadata.
    #[error("Metadata serialization error: {0}")]
    RonSerError(#[from] ron::Error),

    /// An error occurred while deserializing RON metadata.
    #[error("Metadata deserialization error: {0}")]
    RonDeError(#[from] ron::error::SpannedError),

    /// Atlas metadata or procedural frame validation invariants were violated.
    #[error("Validation failed for atlas '{name}': {reason}")]
    ValidationFailed {
        /// Name of the atlas that failed validation.
        name: String,
        /// Human-readable explanation of the validation failure.
        reason: String,
    },

    /// An empty frame sequence was encountered for a specified animation state.
    #[error("Empty frame sequence received for action '{action:?}'")]
    EmptyFrames {
        /// Animation state that lacked frames.
        action: sim_types::enums::AnimState,
    },

    /// An unrecognized archetype name was supplied to the procedural generator.
    #[error("Unknown archetype '{name}'. Valid archetypes: {valid:?}")]
    UnknownArchetype {
        /// Supplied archetype name.
        name: String,
        /// List of recognized archetype names.
        valid: Vec<String>,
    },

    /// An AI keyframe source image was missing or could not be located.
    #[error("Missing AI keyframe for archetype '{archetype}' at '{path}'")]
    MissingKeyframe {
        /// Archetype name.
        archetype: String,
        /// Expected keyframe file path.
        path: PathBuf,
    },

    /// Gemini or Vertex API key could not be resolved from environment or configuration.
    #[error(
        "Gemini API key not found in GEMINI_API_KEY, GOOGLE_API_KEY, .env, or tmp/api-key.txt"
    )]
    ApiKeyMissing,

    /// Procedural output was aimed at a runtime asset bundle, which only real media may enter.
    #[error("refusing to write procedural output to '{path}': it is inside the runtime asset bundle '{bundle}'. Procedural atlases are test fixtures only")]
    RuntimePathRefused {
        /// The refused output directory.
        path: PathBuf,
        /// Root of the runtime bundle that contains it.
        bundle: PathBuf,
    },

    /// A Vertex AI key needs a Google Cloud project, and none was configured.
    #[error("a Vertex AI API key requires GOOGLE_CLOUD_PROJECT to be set, in the environment or in .env")]
    ProjectIdMissing,

    /// The API key contains control characters and cannot be sent as an HTTP header value.
    #[error("the configured API key contains control characters and was not used")]
    InvalidApiKey,

    /// `GOOGLE_AUTH_MODE` has a value other than `oauth` or `api_key`
    /// (plan `docs/plans/2026-11-04-phase-8-5-veo-media.md`, Amendment 3, D-A1).
    #[error("GOOGLE_AUTH_MODE='{value}' is neither 'oauth' nor 'api_key'")]
    UnknownAuthMode {
        /// The value found.
        value: String,
    },

    /// OAuth mode bills a Google Cloud project, and none was configured.
    #[error("GOOGLE_AUTH_MODE=oauth requires GOOGLE_CLOUD_PROJECT to be set, in the environment or in .env")]
    OAuthProjectMissing,

    /// The Google Cloud project id contains control characters and cannot be sent as an HTTP
    /// header value.
    #[error("the configured GOOGLE_CLOUD_PROJECT contains control characters and was not used")]
    InvalidProjectId,

    /// The OAuth token command could not be started (gcloud not installed, or `GCLOUD` names
    /// no program).
    #[error("cannot run the OAuth token command '{command}': {source}. Install gcloud or set GCLOUD to its path")]
    TokenCommandSpawn {
        /// The command line.
        command: String,
        /// The error from starting it.
        #[source]
        source: std::io::Error,
    },

    /// The OAuth token command failed, for example because gcloud is not logged in.
    #[error("the OAuth token command '{command}' failed (exit code {code:?}): {stderr}")]
    TokenCommandFailed {
        /// The command line.
        command: String,
        /// Its exit code, `None` if a signal ended it.
        code: Option<i32>,
        /// The start of its standard error.
        stderr: String,
    },

    /// The OAuth token command succeeded but printed nothing.
    #[error("the OAuth token command '{command}' printed no access token")]
    TokenCommandEmpty {
        /// The command line.
        command: String,
    },

    /// The OAuth token command printed text with blanks or control characters, which cannot
    /// be an access token and is not sent.
    #[error("the OAuth token command '{command}' printed text that is not an access token; it was not used")]
    InvalidAccessToken {
        /// The command line.
        command: String,
    },

    /// A URL named a host that may not receive requests from this client.
    #[error("refusing to contact untrusted URL '{url}': {reason}")]
    UntrustedHost {
        /// The refused URL, without any query string.
        url: String,
        /// Why the URL was refused.
        reason: String,
    },

    /// A download redirect violated the redirect policy.
    #[error("refusing download redirect to '{url}': {reason}")]
    RedirectRefused {
        /// The refused redirect target, without any query string.
        url: String,
        /// Why the redirect was refused.
        reason: String,
    },

    /// An HTTP request finished with a non-success status.
    #[error("Veo request failed with HTTP {status}: {body}")]
    VeoHttpStatus {
        /// HTTP status code.
        status: u16,
        /// Start of the response body, with the API key removed.
        body: String,
    },

    /// Polling stopped after repeated transient faults. The operation itself may still finish.
    #[error("gave up polling Veo operation '{operation}' after {attempts} failed attempts: {last_error}. The operation may still be running, and a rerun resumes it")]
    VeoTransientExhausted {
        /// Resource name of the operation.
        operation: String,
        /// Number of consecutive failed attempts.
        attempts: u32,
        /// Description of the final fault.
        last_error: String,
    },

    /// The API reported that an operation ended without a usable result.
    #[error("Veo operation '{operation}' failed: {message}")]
    VeoOperationFailed {
        /// Resource name of the operation.
        operation: String,
        /// Failure reported by the API.
        message: String,
    },

    /// A paid operation was started, but its name could not be written to the ledger.
    #[error("Veo operation '{operation}' was started but could not be recorded in the ledger '{path}': {source}. Record the name by hand, because rerunning would pay for a new generation")]
    OperationNotRecorded {
        /// Resource name of the operation.
        operation: String,
        /// Path of the record that could not be written.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// A file is not a complete, playable video.
    #[error("'{path}' is not a valid video: {reason}")]
    VideoValidationFailed {
        /// Path of the rejected file.
        path: PathBuf,
        /// Why the file was rejected.
        reason: String,
    },

    /// A file in the video cache is not a valid video.
    #[error("cached video '{path}' is invalid: {reason}. It was not reused and no new generation was paid for. Delete the file to regenerate it")]
    CachedVideoInvalid {
        /// Path of the rejected cache entry.
        path: PathBuf,
        /// Why the file was rejected.
        reason: String,
    },

    /// Google Veo or Vertex AI API returned an error response.
    #[error("Veo API error: {message}")]
    VeoApiError {
        /// Descriptive error message returned by the API.
        message: String,
    },

    /// A long-running prediction operation exceeded the maximum polling timeout.
    #[error("Veo long-running operation timed out: {operation}")]
    VeoTimeout {
        /// Identifier or resource name of the timed-out operation.
        operation: String,
    },

    /// An external curl process invocation failed.
    #[error("Curl execution failed (exit code: {code:?}): {stderr}")]
    CurlExecutionFailed {
        /// Process exit status code, if available.
        code: Option<i32>,
        /// Captured standard error output from curl.
        stderr: String,
    },

    /// An error occurred during JSON serialization or deserialization.
    #[error("JSON error: {0}")]
    JsonError(#[from] serde_json::Error),

    /// A directory given as the asset bundle does not hold the rule catalogs.
    #[error("'{path}' is not an asset bundle: it has no '{marker}'")]
    NotAnAssetBundle {
        /// The directory that was given or searched.
        path: PathBuf,
        /// The file every asset bundle contains, relative to its root.
        marker: &'static str,
    },

    /// No asset bundle was found by the automatic search and none was given.
    #[error("no asset bundle found; pass --assets <dir> or set SPACE_SCUFFLE_ASSETS. Searched {searched:?}")]
    AssetBundleNotFound {
        /// Every candidate directory inspected, in search order.
        searched: Vec<PathBuf>,
    },

    /// The current directory, where the automatic search starts, could not be determined.
    #[error("cannot determine the current directory to search for the asset bundle: {source}")]
    CurrentDirectory {
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The rule catalogs in the asset bundle could not be loaded.
    #[error(transparent)]
    Catalog(#[from] sim_core::catalog::CatalogLoadError),

    /// A data file of the asset bundle (media style, budget) is not valid.
    #[error("invalid data file '{path}': {reason}")]
    DataFile {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },

    /// The framing policy of `media_style.ron` overrides an identity the catalog does not
    /// hold exactly.
    #[error("invalid data file '{path}': the framing override '{slug}' is not a catalog identity")]
    UnknownFramingOverride {
        /// The media style file.
        path: PathBuf,
        /// The unknown slug.
        slug: String,
    },

    /// The loop policy of `media_style.ron` overrides an identity the catalog does not hold
    /// exactly.
    #[error("invalid data file '{path}': the loop override '{slug}' is not a catalog identity")]
    UnknownLoopOverride {
        /// The media style file.
        path: PathBuf,
        /// The unknown slug.
        slug: String,
    },

    /// The action policy of `media_style.ron` overrides an identity the catalog does not hold
    /// exactly (plan `2026-11-04-veo-structure-action-text.md`, D-1).
    #[error("invalid data file '{path}': the action override '{slug}' is not a catalog identity")]
    UnknownActionOverride {
        /// The media style file.
        path: PathBuf,
        /// The unknown slug.
        slug: String,
    },

    /// An identity publishes a state for which the action policy has no text: neither its
    /// drawing kind nor an override of it (plan `2026-11-04-veo-structure-action-text.md`,
    /// D-1).
    #[error("invalid data file '{path}': actions.{kind} has no {state} text, which '{slug}' publishes (add it to actions.{kind}.texts or to actions.overrides)")]
    MissingActionText {
        /// The media style file.
        path: PathBuf,
        /// The drawing kind's field name (`unit_sphere`, `building_dome`).
        kind: String,
        /// The state, as the data file spells it (`Idle`).
        state: String,
        /// The first identity, in catalog order, that needs the text.
        slug: String,
    },

    /// A run asked for a `seed` with a Gemini API key. The seed is checked only for Vertex AI
    /// (plan `2026-11-04-veo-structure-action-text.md`, §2.3), so nothing was sent.
    #[error("--seed needs Vertex AI (a key starting with `AQ.`); the key selects the Gemini API, where the seed is unchecked, so nothing was sent")]
    SeedNeedsVertex,

    /// A start request would send an end frame (`lastFrame`) without a start frame (`image`).
    /// The service documents the end frame only together with a start frame, so nothing is
    /// sent.
    #[error(
        "a request with an end frame (lastFrame) needs a start frame (image); nothing was sent"
    )]
    LastFrameWithoutStart,

    /// A run would send an end frame (`lastFrame`) with a key that selects the Gemini API, where
    /// the `-001` models do not exist and the inline form is undocumented. Nothing was sent.
    #[error("pinning a clip's last frame (lastFrame) needs Vertex AI (a key starting with `AQ.`); the key selects the Gemini API, so nothing was sent. Pinned clips: {clips:?}")]
    LastFrameNeedsVertex {
        /// `<slug> <state>` of each clip that would send `lastFrame`; empty when one request
        /// was refused on its own.
        clips: Vec<String>,
    },

    /// An image to send is neither PNG nor JPEG by its contents, the only formats the service
    /// accepts. Nothing was sent.
    #[error("'{path}' is neither PNG nor JPEG by its contents; nothing was sent")]
    UnsupportedImageFormat {
        /// The image.
        path: PathBuf,
    },

    /// A state was requested that the identity can never publish, so media for it is useless.
    #[error("'{slug}' does not publish the {state} action; it publishes {published:?}")]
    StateNotPublished {
        /// Catalog slug.
        slug: String,
        /// The requested state.
        state: String,
        /// The states it publishes.
        published: Vec<String>,
    },

    /// Prompts or keyframes of clips a run would pay for are not acceptable.
    #[error("prompt validation failed; nothing was spent:{}", crate::prompts::render_problems(.problems))]
    PromptsInvalid {
        /// Every problem found.
        problems: Vec<crate::prompts::PromptProblem>,
    },

    /// The total-spend budget refused the run.
    #[error(transparent)]
    Budget(#[from] crate::budget::BudgetError),

    /// The ledger could not be read or written.
    #[error(transparent)]
    Ledger(#[from] crate::ledger::LedgerError),

    /// The service refused a start request for quota: Google's limit, not this project's
    /// budget. Nothing was spent; the run ended.
    #[error("Veo refused the request for quota (HTTP {http_status}, status {status:?}, reason {reason:?}). This is Google's limit, not the project budget; the run stopped and nothing more was started. Rerun once Google's quota allows; the next run resumes")]
    VeoQuotaExhausted {
        /// HTTP status of the refusal.
        http_status: u16,
        /// The error's `status` field.
        status: Option<String>,
        /// The error's reason or message.
        reason: Option<String>,
    },

    /// The run met a result that needs a person's attention and stopped after recording it.
    #[error("the Veo run stopped: {reason}")]
    VeoRunStopped {
        /// What happened.
        reason: String,
    },

    /// The run finished, but some clips failed or were skipped.
    #[error(
        "the Veo run finished with {failed} failed and {skipped} skipped clip(s); see the ledger"
    )]
    VeoRunIncomplete {
        /// Clips whose operation failed with an already-known failure kind.
        failed: u32,
        /// Clips skipped because their Idle clip was not available to chain from.
        skipped: u32,
    },

    /// The run would regenerate clips without the explicit flag.
    #[error("the run would regenerate {clips:?}, whose earlier attempts produced no usable clip; record the reason (review --reject, or the failure in the ledger) and pass --allow-regeneration")]
    RegenerationNotAllowed {
        /// `<slug> <state>` of each regeneration.
        clips: Vec<String>,
    },

    /// A clip offered for installation is not one the ledger recorded as downloaded.
    #[error("'{path}' has no `downloaded` line for {slug} {state} in the ledger; only a clip the pipeline downloaded or imported can be installed")]
    ClipNotInLedger {
        /// The clip.
        path: PathBuf,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        state: String,
    },

    /// A clip offered for installation was rejected in review.
    #[error("'{path}' was rejected in review and cannot be installed")]
    ClipRejected {
        /// The clip.
        path: PathBuf,
    },

    /// An installed clip would be replaced without `--replace`.
    #[error("'{path}' is already installed; pass --replace to replace it")]
    ClipAlreadyInstalled {
        /// The installed clip.
        path: PathBuf,
    },

    /// An imported clip names an operation the ledger never recorded for that clip.
    #[error("the ledger names no operation '{operation}' for {slug} {state}; an imported clip must come from a recorded operation")]
    OperationNotInLedger {
        /// The operation given.
        operation: String,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        state: String,
    },

    /// `--import` was given without the operation that produced the clip.
    #[error("--import needs --operation <name>: the recorded operation that produced the clip")]
    ImportNeedsOperation,

    /// A review action found no clip.
    #[error("{slug} {state} has no clip awaiting review")]
    NothingToReview {
        /// Catalog slug.
        slug: String,
        /// Animation state.
        state: String,
    },

    /// A rejection to withdraw does not stand: the ledger records no rejection of these clip
    /// bytes for the unit's state, or a later line already withdrew it.
    #[error("'{path}' has no standing rejection for {slug} {state} in the ledger")]
    NoStandingRejection {
        /// The clip.
        path: PathBuf,
        /// Catalog slug.
        slug: String,
        /// Animation state.
        state: String,
    },

    /// A command-line value is not acceptable.
    #[error("invalid argument: {reason}")]
    InvalidArgument {
        /// What is wrong.
        reason: String,
    },

    /// The Gemini Omni client was given a model id that is not a Gemini Omni model. Nothing
    /// was sent.
    #[error(
        "'{model}' is not a Gemini Omni model (ids start with `gemini-omni-`); nothing was sent"
    )]
    NotAnOmniModel {
        /// The model id given.
        model: String,
    },

    /// The Gemini Omni client is built only for Vertex AI (Veo plan, Amendment 2): the key
    /// selects the Gemini API. Nothing was sent.
    #[error("the Gemini Omni trial client calls Vertex AI only (a key starting with `AQ.`); the key selects the Gemini API, so nothing was sent")]
    OmniNeedsVertex,

    /// A recorded operation belongs to a model the run's client does not serve (a Veo operation
    /// on a Gemini Omni run, or the reverse), so it cannot be polled here. Nothing was sent.
    #[error("the recorded operation '{operation}' ran on '{model}', which this run's client ('{client_model}') cannot poll; rerun with --model {model} to resume it. Nothing was sent")]
    ResumeOnOtherService {
        /// The recorded operation or interaction.
        operation: String,
        /// The model it ran on.
        model: String,
        /// The model of the run's client.
        client_model: String,
    },

    /// An interaction id from the service holds characters that cannot go into a URL path
    /// unchanged. Nothing was sent.
    #[error("the interaction id '{id}' is not a plain resource name; nothing was sent")]
    UnsafeInteractionId {
        /// The id, redacted.
        id: String,
    },

    /// The seam repair's scale lock does not explain a looping clip's motion as a steady camera
    /// zoom (plan `docs/plans/2026-11-04-veo-seamless-loops.md`, D-5), so the clip cannot be
    /// repaired and review must reject it.
    #[error("seam repair refused for {clip}: {reason} (fitted growth {growth_percent:.2} %, largest departure from the fitted line {residual_percent:.2} %); reject the clip in review")]
    SeamRepairRefused {
        /// The clip, as the bake names it (identity and state).
        clip: String,
        /// Fitted change of scale from the first kept frame to the last, in percent.
        growth_percent: f64,
        /// Largest difference between a frame's measured scale and the fitted line, in percent.
        residual_percent: f64,
        /// Which limit the clip broke.
        reason: String,
    },

    /// The canonical decode refused or failed a clip (plan
    /// `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1). Boxed, because its
    /// drift variant carries two hashes and two decoder versions.
    #[error(transparent)]
    Decode(Box<crate::canonical_decode::DecodeError>),

    /// Matte v2 refused a clip or its spec (plan
    /// `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-9): the video is
    /// re-created, never patched.
    #[error(transparent)]
    Matte(Box<crate::matte::MatteError>),

    /// A pre-matted plate set was refused, or the `plates` spec is invalid (plan
    /// `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-4): the clip is re-matted or
    /// re-created, never patched.
    #[error(transparent)]
    Plates(Box<crate::plates::PlatesError>),
}

impl From<crate::canonical_decode::DecodeError> for BakerError {
    fn from(error: crate::canonical_decode::DecodeError) -> Self {
        Self::Decode(Box::new(error))
    }
}

impl From<crate::matte::MatteError> for BakerError {
    fn from(error: crate::matte::MatteError) -> Self {
        Self::Matte(Box::new(error))
    }
}
