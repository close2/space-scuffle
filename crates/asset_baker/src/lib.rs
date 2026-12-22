//! Space Scuffle asset baking and flipbook atlas generation library.
//!
//! # Architectural Charter
//! In accordance with `AGENTS.md` and
//! `docs/06-factions-and-video-style-guide.md`,
//! `asset_baker` provides an offline build-time pipeline that transforms both raw video
//! files (`.mp4`, `.webm`) and AI-generated video sequences from Google Veo into deterministic,
//! GPU-ready vertical strip image atlases paired with strongly-typed `.flipbook.ron`
//! manifests.
//!
//! # Core Subsystems
//! - [`assets_root`]: Chooses the asset bundle and loads its rule catalogs at run time; no
//!   catalog is compiled into the baker, so adding a unit needs no rebuild (charter §3.3).
//! - [`error`]: Strongly-typed error domain via [`BakerError`].
//! - [`manifest`]: Structural layout and slice metadata via [`FlipbookAtlasMeta`].
//! - [`canonical_decode`]: FFmpeg only decodes; YUV→RGB, frame selection, crop and scale are
//!   integer arithmetic in Rust, bit-identical on every host, and the decode is hashed for
//!   provenance. It also holds the matte's host-independent colour arithmetic.
//! - [`ffmpeg_importer`]: Framing (centre crop or letterbox), frame budgets, seam repair and
//!   strip packing of clips decoded by [`canonical_decode`].
//! - [`loop_metrics`]: Loop continuity of looping states: SSIM, the camera zoom estimator, the
//!   line fit, and the seam repair (scale lock and cross-fade) the bake runs on them.
//! - [`framing`]: The framing policy per render shape (`media_style.ron`), the bar colour
//!   measured from each clip's border, the edge feather and the square composer.
//! - [`matte`]: Matte v2: the alpha of a unit clip keyed on a declared and measured backdrop
//!   colour (`media_style.ron` `matte`), with loud refusals of clips that cannot be keyed.
//! - [`matte_reference`]: the independent colour-difference reference matte (D-11) that the
//!   matte v2 tests and the contact sheet judge the production matte by; never used by a bake.
//! - [`matte_check`]: the measures of tests T-2 to T-8 of a keyed atlas state against the
//!   reference, and the survey that lists every state that is not keyed.
//! - [`matte_sheet`]: the `matte-sheet` contact sheet for the owner's review before a keyed
//!   atlas is committed.
//! - [`plates`]: Pre-matted alpha plates: the import of an outside matting tool's alpha, its
//!   checks P-1 to P-8, and the colour stage (known-backdrop unmixing in Rust).
//! - [`veo_client`]: Strongly-typed Google Gemini and Vertex AI Veo Video Generation client.
//! - [`omni_client`]: The Gemini Omni client on Vertex AI's Interactions API (the trial of the
//!   Veo plan's Amendment 2), on the Veo client's transport.
//! - [`video_service`]: The trait a paid run uses, implemented by both clients.
//! - [`prompts`]: Veo prompts composed from data (`media_style.ron`) and validated before spend.
//! - [`style_generations`]: The versioned house sentence of every prompt; each clip's ledger line
//!   and provenance name the generation it was asked with, and the audit checks it against it.
//! - [`key_check`]: `key-check`, the matte's own border measurement of a clip or a still against
//!   the declared key (R-1, R-2), printed with the limits from `media_style.ron`.
//! - [`unit_pin`]: In-house start pictures from the image model (`generate-pin`) and their
//!   installation from the ledger (`install-pin --from-ledger`).
//! - [`veo_plan`]: Which clips a Veo run reuses, resumes or pays for: exactly the actions the
//!   simulation publishes, Idle first.
//! - [`veo_run`]: Executes a plan under the spending rules, writing every event to the ledger.
//! - [`ledger`]: The append-only JSON-lines record of every paid request.
//! - [`budget`]: The total-spend budget and per-model prices from `media/veo_budget.ron`.
//! - [`external_spend`]: Records paid generations that a tool outside this pipeline started on
//!   the project's billing, read from that tool's spend log, so that the budget counts them.
//! - [`clip_review`]: Keyframes, contact sheets, review verdicts, installation and import.
//! - [`handin`] and [`handin_pin`]: Checks and records clips and start pictures that an outside
//!   generator made with its own tokens and handed in under `docs/media/veo-handin/`, so that
//!   review, installation, the bake and the strict audit treat them like the pipeline's own.
//! - [`handin_media`]: Hand-in v2: records clips of another generator (Google Flow) read from
//!   a checkout of the media repository, which the bake cites as `ExternalClip` origins.
//! - [`damaged_bake`]: Where `bake-unit-videos` puts damaged clips (packed after the states, or
//!   the companion atlas `<slug>.damaged`) and with how many frames.
//! - [`provenance`]: Provenance records written with each bake, the data-defined required set,
//!   and the checks behind the audit's `Verified` status.
//! - [`still`], [`still_handin`], [`neutral_still`], [`sprite_bake`]: neutral map-object stills
//!   with real transparency, their checks (P-S1 to P-S5), their ledger lines (Flow hand-in or
//!   image API) and their bake into billboard sprites with provenance (`bake-sprite`).
//! - [`published_actions`]: Which animation states the simulation can publish for each
//!   archetype, so the media contract asks only for clips a match can show.
//! - [`rebake`]: Re-bakes an atlas from its provenance record with the current matte spec,
//!   and says whether its inputs changed (`rebake --changed-only`).
//! - [`media_audit`]: The read-only audit of installed media; `--strict` over the required set.
//! - [`placeholders`]: Interim placeholder media (plan `2026-12-15-swarm-playable.md`): the
//!   list `media/interim_placeholders.ron` and the installer of byte copies of verified donors.
//! - [`media_verify`]: `verify-media`, which checks the clips and plate sets an atlas's record
//!   names in the media repository, and re-bakes the atlas from them.
//! - [`procedural_generator`]: Pure-Rust sprite synthesizers that produce test fixtures only.
//! - [`effects`]: The effect-texture pipeline: authored noise sheets, keying on black, channel
//!   packing, texture sets with provenance, contact sheets, and the image-model client
//!   (plan `2026-11-09-effect-visualization.md` §6).

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::doc_markdown)]

pub mod assets_root;
pub mod budget;
pub mod canonical_decode;
pub mod clip_review;
pub mod damaged_bake;
pub mod doodads;
pub mod effects;
pub mod error;
pub mod external_spend;
pub mod ffmpeg_importer;
pub mod frame_budget;
pub mod framing;
pub mod gpu_media;
pub mod gpu_texture;
pub mod handin;
pub mod handin_media;
pub mod handin_pin;
pub mod key_check;
pub mod ledger;
pub mod loop_metrics;
pub mod manifest;
pub mod masters;
pub mod matte;
pub mod matte_check;
pub mod matte_reference;
pub mod matte_sheet;
pub mod media;
pub mod media_audit;
pub mod media_verify;
pub mod mode_media;
pub mod neutral_still;
pub mod omni_client;
pub mod paid_clip;
pub mod placeholders;
pub mod plates;
pub mod procedural_generator;
pub mod prompts;
pub mod provenance;
pub mod published_actions;
pub mod rebake;
pub mod sprite_bake;
pub mod still;
pub mod still_handin;
pub mod style_generations;
pub mod terrain_lattice;
pub mod terrain_provenance;
pub mod terrain_texture;
pub mod terrain_theme;
pub mod unit_pin;
pub mod veo_client;
pub mod veo_plan;
pub mod veo_run;
pub mod vertex_auth;
pub mod video_service;

pub use assets_root::{load_catalogs, resolve_assets_root};
pub use error::BakerError;
pub use ffmpeg_importer::{
    bake_framed_action_videos, bake_multi_action_videos, bake_multi_action_videos_with_states,
    extract_and_pack_video, probe_video, FfmpegExtractConfig, FrameSpec, FramedBake, SliceBake,
    VideoProbe,
};
pub use framing::{BakeFraming, FramingPolicy};
pub use manifest::{ActionSlice, FlipbookAtlasMeta, FlipbookLayout, Morph, SliceKey};
pub use matte::{ClipMatte, KeySpec, MatteError, MatteSpec, StateMatte};
pub use omni_client::{is_omni_model, OmniClient, OmniPreflightReport, DEFAULT_OMNI_MODEL};
pub use procedural_generator::{
    ensure_outside_runtime_assets, generate_procedural_atlas, generate_procedural_dome_atlas,
    generate_procedural_unit_atlas, write_procedural_atlas, ProceduralAtlasOutput,
};
pub use prompts::{build_action_prompt, MediaStyle};
pub use published_actions::{can_ever_be_armed, can_ever_move, publishable_actions, ActionSet};
pub use terrain_lattice::{
    lattice_check, LatticeAxis, LatticeLine, LatticeReport, LATTICE_CELLS_RANGE,
    LATTICE_MIN_COVERAGE, LATTICE_PEAK_RATIO, LATTICE_TOLERANCE,
};
pub use terrain_texture::{
    albedo_with_height, bake_theme, derive_height, derive_normal, derive_orm,
    find_horizontal_min_cut, find_vertical_min_cut, linear_to_srgb, linear_to_srgb_byte,
    linear_to_srgb_image, load_and_resize, make_tileable, seam_score, smoothstep,
    srgb_bytes_to_linear, srgb_to_linear, tiled_preview, BakeReport, GrayF32Image, LayerBakeReport,
    MinCutBuffers, Rgba32FImage, Rgba8Image, AO_MAX_CLAMP, AO_MIN_CLAMP, AO_SCALE, LUMA_REC709_B,
    LUMA_REC709_G, LUMA_REC709_R, MAX_ASPECT_RATIO_DEVIATION, PYRAMID_LEVELS,
    SEAM_CORE_WIDTH_DIVISOR, SEAM_HALF_WIDTH_DIVISOR, SEAM_SCORE_DISCONTINUITY_SENTINEL,
    STDDEV_5X5_RADIUS,
};
pub use terrain_theme::{
    ArrayLayer, BakedLayerPaths, Lattice, SourceOrigin, TerrainTheme, TerrainThemeCatalog,
    TerrainThemeError, ThemeBackdrop, ThemeDetail, ThemeLayer, ThemeLayers, ThemeLighting,
    ThemeMacro, ThemeVariant, TilingMode, VariantRule, LAYER_INDEX_CLIFF, LAYER_INDEX_DIRT,
    LAYER_INDEX_GRASS, LAYER_INDEX_METAL_PLATE, MAX_THEME_TEXTURE_SIZE, MAX_THEME_VARIANTS,
    MIN_THEME_TEXTURE_SIZE, RIM_BAND_MAX_WIDTH_UNITS,
};
pub use veo_client::{
    resolve_credentials, resolve_credentials_from, validate_catalog_slug, VeoClient,
    VeoCredentials, VeoGenerateRequest, VeoGenerateVideoResponse, VeoImageInput, VeoInstance,
    VeoOperation, VeoParameters, VeoRequestSettings, VeoVideoOutput, DEFAULT_VEO_MODEL,
    VEO_REQUEST_FILE,
};
pub use veo_plan::{plan_run, RunPlan, VeoDirs};
pub use veo_run::{execute_plan, RunContext, RunSummary};
pub use vertex_auth::{
    AccessTokenProvider, AuthMode, Clock, GcloudTokenCommand, SystemClock, TokenSource, VeoAuth,
};
pub use video_service::VideoService;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Returns the slugs of every mobile unit archetype in `catalog`, in catalog order.
#[must_use]
pub fn default_unit_archetypes(catalog: &sim_core::UnitCatalog) -> Vec<String> {
    catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, sim_types::enums::ShapeKind::BuildingDome { .. }))
        .map(|a| a.slug.clone())
        .collect()
}

/// Returns the slugs of every building dome archetype in `catalog`, in catalog order.
#[must_use]
pub fn default_dome_archetypes(catalog: &sim_core::UnitCatalog) -> Vec<String> {
    catalog
        .archetypes()
        .filter(|a| matches!(a.shape, sim_types::enums::ShapeKind::BuildingDome { .. }))
        .map(|a| a.slug.clone())
        .collect()
}

/// Locates the AI keyframes directory across workspace execution contexts.
#[must_use]
pub fn find_keyframes_dir() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("SPACE_SCUFFLE_KEYFRAMES") {
        let p = PathBuf::from(env_path);
        if p.is_dir() {
            return Some(p);
        }
    }
    let candidates = [
        PathBuf::from("assets/ai_keyframes"),
        PathBuf::from("../assets/ai_keyframes"),
        PathBuf::from("../../assets/ai_keyframes"),
    ];
    candidates.into_iter().find(|candidate| candidate.is_dir())
}

/// Generates all default procedural unit bubbles and building domes as test fixtures and writes
/// their `.png` image strips and `.flipbook.ron` manifests into the target directory.
///
/// # Arguments
/// - `catalog`: The unit catalog whose archetypes are synthesised, loaded at run time.
/// - `output_dir`: Directory for the fixtures, which must be outside any runtime asset bundle.
///
/// # Errors
/// Returns [`BakerError::RuntimePathRefused`] if `output_dir` is inside a runtime asset bundle,
/// [`BakerError::Io`] if directory creation or file writing fails,
/// or [`BakerError::ValidationFailed`] if any atlas fails invariant checks.
pub fn generate_all_procedural_atlases(
    catalog: &sim_core::UnitCatalog,
    output_dir: &Path,
) -> Result<Vec<FlipbookAtlasMeta>, BakerError> {
    ensure_outside_runtime_assets(output_dir)?;

    let mut generated_metas = Vec::new();

    // 1. Generate Mobile Units (192x192, 15 FPS)
    for unit_name in default_unit_archetypes(catalog) {
        let output = generate_procedural_unit_atlas(catalog, &unit_name, 192, 15)?;
        write_procedural_atlas(&output, output_dir)?;
        generated_metas.push(output.meta);
    }

    // 2. Generate Building Domes (256x256, 15 FPS)
    for dome_name in default_dome_archetypes(catalog) {
        let output = generate_procedural_dome_atlas(catalog, &dome_name, 256, 15)?;
        write_procedural_atlas(&output, output_dir)?;
        generated_metas.push(output.meta);
    }

    Ok(generated_metas)
}

/// Rejects the retired operation that copied one concept video across an entire roster.
///
/// The signature remains available for embedding compatibility, but no input is read and
/// no output is written. Each unit requires an explicitly selected, unit-specific source.
///
/// # Errors
/// Always returns [`BakerError::ExplicitSourcesRequired`].
#[deprecated(note = "one concept movie cannot establish media for an entire roster")]
pub fn bake_starter_units_from_real_video(
    _video_path: &Path,
    _output_dir: &Path,
    _size: u32,
    _fps: u32,
) -> Result<Vec<FlipbookAtlasMeta>, BakerError> {
    Err(BakerError::ExplicitSourcesRequired)
}

/// Bakes the standard Space Scuffle concept video into a Texture2DArray vertical strip and RON manifest.
///
/// Uses default production settings: a centre crop ([`BakeFraming::CenterCrop`]) at 256x256
/// resolution, 24 FPS temporal downsampling,
/// and maps the entire video sequence to [`sim_types::enums::AnimState::Idle`], the only
/// action listed in the manifest.
///
/// # Errors
/// Returns [`BakerError::FfmpegNotFound`] if FFmpeg is not installed,
/// [`BakerError::Io`] on file access failure, or [`BakerError::FfmpegExecutionFailed`] on transcode error.
pub fn bake_concept_video(
    video_path: &Path,
    output_dir: &Path,
) -> Result<FlipbookAtlasMeta, BakerError> {
    let png_path = output_dir.join("concept_video.png");
    let ron_path = output_dir.join("concept_video.flipbook.ron");
    let config = FfmpegExtractConfig {
        ffmpeg_path: PathBuf::from("/usr/bin/ffmpeg"),
        target_size: 256,
        target_fps: 24,
    };

    extract_and_pack_video(
        video_path,
        &png_path,
        &ron_path,
        "concept_video",
        &config,
        BTreeMap::new(),
    )
}

/// Bakes an arbitrary user video into a vertical strip PNG and `.flipbook.ron` manifest, with
/// a centre crop ([`BakeFraming::CenterCrop`]); identity bakes choose their framing from data
/// through `bake-unit-videos` instead.
///
/// # Arguments
/// - `video_path`: Input video file on disk.
/// - `output_dir`: Target directory for output files.
/// - `name`: Atlas name prefix used for files: `<name>.png` and `<name>.flipbook.ron`.
/// - `size`: Frame width and height in pixels.
/// - `fps`: Framerate for temporal downsampling.
///
/// # Errors
/// Returns [`BakerError`] on any failure in transcoding or packing.
pub fn bake_custom_video(
    video_path: &Path,
    output_dir: &Path,
    name: &str,
    size: u32,
    fps: u32,
) -> Result<FlipbookAtlasMeta, BakerError> {
    let (png_path, ron_path) = ffmpeg_importer::atlas_output_paths(output_dir, name)?;
    let config = FfmpegExtractConfig {
        ffmpeg_path: PathBuf::from("/usr/bin/ffmpeg"),
        target_size: size,
        target_fps: fps,
    };

    extract_and_pack_video(
        video_path,
        &png_path,
        &ron_path,
        name,
        &config,
        BTreeMap::new(),
    )
}
