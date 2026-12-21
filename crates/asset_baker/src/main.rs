//! Command-line interface for the Space Scuffle asset baker.
//!
//! # Responsibility
//! Parses the command line and runs one subcommand: plan, validate, check and run paid Veo
//! generations; review, install and import their clips; transcode multi-action videos with
//! FFmpeg; audit installed media; bake terrain themes; or synthesize procedural atlases for
//! use as test fixtures.
//!
//! # How it fits
//! Each subcommand is one `run_*` function over the `asset_baker` library. Every command that
//! needs the unit catalog loads it from the asset bundle at run time (`--assets <dir>`, else the
//! search in [`asset_baker::resolve_assets_root`]), so editing `units.ron` needs no rebuild.
//!
//! The paid Veo workflow (plan `docs/plans/2026-11-04-phase-8-5-veo-media.md`) is:
//! `validate-prompts` and `generate-veo --dry-run` (free, no credential read), `veo-preflight`
//! (one free authenticated GET), `generate-veo --max-generations N` (downloads to
//! `--clips-dir`, every request in `--ledger`), `review` (contact sheets, `--reject`, and for
//! each looping state the numbers of `loop-check`, the measured loop continuity;
//! `withdraw-rejection` withdraws a rejection that stands), `install-clip`, then `bake-unit-videos` (which writes `<slug>.provenance.ron` beside the
//! atlas), then `audit-media --strict --ledger <ledger>`. `review` and `bake-unit-videos` fit
//! each clip into the square game frame as the `framing` section of `media_style.ron` says for
//! the identity's render shape, and `bake-unit-videos` repairs the loop seam of each state the
//! `loops` section gives a `seam` (plan `docs/plans/2026-11-04-veo-seamless-loops.md`, D-5);
//! `generate-veo` sends the parameters of `media/veo_request.ron`.
//!
//! The effect-texture commands (`effect-noise`, `effect-bake`, `effect-review`,
//! `effect-prompt`, `effect-image`, `effect-image-preflight`, `effect-veo`; plan
//! `docs/plans/2026-11-09-effect-visualization.md` §6) live in `effect_cli`; the mode-media
//! commands (`mode-veo`, `mode-reject`, `install-mode-clip`, `bake-mode-videos`; the same plan's
//! WP13) live in `mode_cli`; the commands for an outside generator's hand-ins (`import-handin`,
//! `install-pin`; `docs/media/README.md`) and for the paid starts an outside driver made on
//! this project's billing (`record-external-spend`) live in `handin_cli`. A handed-in clip,
//! once imported, goes through `review`, `install-clip` and `bake-unit-videos` like a download.
//! The key-backdrop commands (`key-check`, `generate-pin`; plan
//! `docs/plans/2026-12-03-swarm-media.md` Amendment 1) live in `pin_cli`; a picture
//! `generate-pin` made becomes a pin by `install-pin --from-ledger <request>`. `rebake` lives
//! in `rebake_cli`, and `verify-media` (the check of an atlas's clips and plate sets in the
//! media repository, plan `2026-12-09-grey-backdrop-ml-matting.md` Amendment 7) in
//! `media_verify_cli`. `placeholders install | check` (interim placeholder media, plan
//! `docs/plans/2026-12-15-swarm-playable.md` D-4) live in `placeholders_cli`.
//!
//! # Invariants
//! - The catalog is read once per run, from disk; nothing is compiled in.
//! - `generate-veo` validates its plan, prompts and budget before it reads any credential.
//! - Exit status: 0 on success; 3 when Veo or the image model refused a request for quota (wait, do not retry);
//!   4 when a run stopped on a result that needs a person (Cloud Storage URI, filtered, new
//!   failure kind); 2 for a usage error; 1 for any other failure.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(
    clippy::doc_markdown,
    clippy::uninlined_format_args,
    clippy::unnecessary_debug_formatting
)]

use asset_baker::budget::{check_spend, format_usd, BudgetConfig, SpendRequest, BUDGET_FILE};
use asset_baker::clip_review::{self, DEFAULT_FFMPEG_PATH};
use asset_baker::damaged_bake;
use asset_baker::ffmpeg_importer::{FrameSpec, DEFAULT_FFPROBE_PATH};
use asset_baker::framing::{BakeFraming, DEFAULT_UNIT_FPS, DEFAULT_UNIT_FRAME_SIZE};
use asset_baker::ledger::{self, Ledger, LedgerHistory};
use asset_baker::manifest::SliceKey;
use asset_baker::matte_sheet;
use asset_baker::media_audit::MediaAuditStatus;
use asset_baker::prompts::{atlas_loops, check_pin, SeamRepair};
use asset_baker::provenance;
use asset_baker::veo_plan::{parse_state, published_states, resolve_keyframe, state_slug, VeoDirs};
use asset_baker::{
    BakerError, MediaStyle, OmniClient, RunContext, VeoClient, VeoRequestSettings, VideoService,
};
use clap::{Args, Parser, Subcommand};
use sim_core::UnitCatalog;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod effect_cli;
mod gpu_cli;
mod gpu_sheet;
mod handin_cli;
mod map_art_cli;
mod masters_cli;
mod media_verify_cli;
mod mode_cli;
mod pin_cli;
mod placeholders_cli;
mod plates_cli;
mod rebake_cli;
mod still_cli;

#[derive(Parser, Debug)]
#[command(name = "asset_baker")]
#[command(author = "Space Scuffle Systems Engineering Team")]
#[command(version = "0.1.0")]
#[command(about = "Space Scuffle video and procedural flipbook atlas baker")]
struct Cli {
    /// Root of the asset bundle whose `catalog/` is loaded (default: `SPACE_SCUFFLE_ASSETS`, else
    /// the nearest `assets` directory above the crate or the current directory).
    #[arg(long, global = true)]
    assets: Option<PathBuf>,

    /// A checkout of the media repository (plan `2026-12-16-flipbook-media-memory.md` Amendment
    /// 2 §A2.6), such as `~/scratch/media-pipeline`. The bakes and `rebake` move each new PNG
    /// master into its `masters/textures/`; `encode-gpu`, `matte-sheet` and the bakes' GPU
    /// encode read a master cited in a provenance record (or no longer beside it) from here,
    /// checked against the record's `atlas_sha256`; `masters pin` cites the masters it holds.
    #[arg(long, global = true, env = asset_baker::masters::MEDIA_CHECKOUT_ENV)]
    media_checkout: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

/// Which identities and states a Veo command works on, and where their files are.
#[derive(Args, Debug)]
struct Selection {
    /// Exact catalog slug; repeat for several identities. Near matches are refused.
    #[arg(short, long = "unit")]
    units: Vec<String>,

    /// Every showcase hero in the catalog.
    #[arg(long)]
    all_starters: bool,

    /// Only these published states, comma-separated (e.g. `idle,constructing`). A state the
    /// identity does not publish is refused.
    #[arg(long, value_delimiter = ',', value_parser = parse_state)]
    states: Vec<AnimState>,

    /// Directory of authored keyframes (`<slug>_<state>.jpg`).
    #[arg(long, default_value = "assets/ai_keyframes")]
    keyframes_dir: PathBuf,

    /// Directory of installed clips (`<slug>_<state>.mp4`).
    #[arg(long, default_value = "assets/videos")]
    videos_dir: PathBuf,
}

/// Arguments of `generate-veo`.
#[derive(Args, Debug)]
struct GenerateArgs {
    #[command(flatten)]
    selection: Selection,

    /// Directory for downloads awaiting review, `<slug>/<state>/<operation>.mp4` (outside the
    /// repository, e.g. `~/scratch/veo/clips`).
    #[arg(long)]
    clips_dir: PathBuf,

    /// The append-only ledger of every request (e.g. `docs/evidence/veo/ledger.jsonl`).
    #[arg(long)]
    ledger: PathBuf,

    /// Model identifier.
    #[arg(short, long, default_value = asset_baker::DEFAULT_VEO_MODEL)]
    model: String,

    /// Most generations this run may start, retries included. Required for a paid run: the
    /// run's stated intent, charged in full against the total budget before it starts.
    #[arg(long)]
    max_generations: Option<u32>,

    /// Budget file: total budget and price per generation (default:
    /// `<assets>/media/veo_budget.ron`).
    #[arg(long)]
    budget_file: Option<PathBuf>,

    /// Allow clips whose earlier attempts produced no usable clip to be generated again.
    #[arg(long)]
    allow_regeneration: bool,

    /// Directory whose `.env` or `tmp/api-key.txt` (or its parent's) holds the key (default:
    /// the current directory). The key is read by this process only and never printed.
    #[arg(long)]
    credentials_dir: Option<PathBuf>,

    /// Print the plan and check prompts and budget, without reading credentials or spending.
    #[arg(long)]
    dry_run: bool,

    /// Sample seed sent as `parameters.seed` with every request of this run (0 to 4294967295;
    /// Vertex AI only). The same seed with an otherwise unchanged request guides the model to
    /// the same clip; without it the service picks one. The ledger records it.
    #[arg(long)]
    seed: Option<u32>,

    /// Output resolution of a Gemini Omni run (`360p`, `720p`, `1080p` or `4k`; default
    /// `720p`). Refused with a Veo model, whose requests send no resolution.
    #[arg(long)]
    resolution: Option<String>,

    /// Record a clip fetched by hand: `--import <SLUG> <STATE> <FILE> --operation <NAME>`.
    #[arg(long, num_args = 3, value_names = ["SLUG", "STATE", "FILE"])]
    import: Option<Vec<String>>,

    /// The recorded operation that produced an imported clip.
    #[arg(long)]
    operation: Option<String>,

    /// curl executable (tests point it at a loopback shim).
    #[arg(long, hide = true)]
    curl_path: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Audits exact installed media without baking or changing assets.
    AuditMedia(AuditArgs),
    /// Retired unsafe roster-copy command; fails without reading or writing assets.
    GenerateDefaults {
        /// Target output directory for baked PNG strips and .flipbook.ron manifests.
        #[arg(short, long, default_value = "assets/textures")]
        output_dir: PathBuf,

        /// Path to the concept MP4 video to bake into starter unit flipbook atlases.
        #[arg(
            long = "concept-mp4",
            alias = "concept-video",
            default_value = "tmp/gemini_generated_video_de659ff9.mp4"
        )]
        concept_video: PathBuf,

        /// Target frame size (default: 512).
        #[arg(short, long, default_value_t = 512)]
        size: u32,

        /// Target framerate (default: 15).
        #[arg(short, long, default_value_t = 15)]
        fps: u32,
    },

    /// Generates the published actions' clips with Google Veo into the clips directory.
    #[command(name = "generate-veo")]
    GenerateVeo(Box<GenerateArgs>),

    /// Checks the prompts and keyframes of every clip a run would pay for. Free.
    #[command(name = "validate-prompts")]
    ValidatePrompts {
        #[command(flatten)]
        selection: Selection,
        /// Ledger to read, so that clips awaiting review or resumable are not checked.
        #[arg(long)]
        ledger: Option<PathBuf>,
        /// Directory of downloads (only used to find clips the ledger recorded).
        #[arg(long)]
        clips_dir: Option<PathBuf>,
    },

    /// One free, authenticated GET of the model resource; prints mode, status and visibility.
    #[command(name = "veo-preflight")]
    VeoPreflight {
        /// Model identifier.
        #[arg(short, long, default_value = asset_baker::DEFAULT_VEO_MODEL)]
        model: String,
        /// Directory whose `.env` or `tmp/api-key.txt` (or its parent's) holds the key.
        #[arg(long)]
        credentials_dir: Option<PathBuf>,
        /// curl executable (tests point it at a loopback shim).
        #[arg(long, hide = true)]
        curl_path: Option<PathBuf>,
    },

    /// Writes the frame of a clip at a given time as a PNG.
    #[command(name = "keyframe-from-clip")]
    KeyframeFromClip {
        /// Source clip.
        #[arg(long)]
        clip: PathBuf,
        /// Time of the frame, in seconds.
        #[arg(long, default_value_t = 1.0)]
        at: f64,
        /// Destination PNG.
        #[arg(long)]
        output: PathBuf,
    },

    /// Writes contact sheets of an identity's clips (full 16:9 frames, and the framed squares
    /// that ship as `<slug>_<state>_framed.png`), or records a rejection with `--reject`.
    Review(ReviewArgs),

    /// Measures the loop continuity of a looping state's clip on the frames its atlas will
    /// hold, raw and after the seam repair (loops plan D-6). Exits 1 when the repaired frames
    /// fail. Free: reads only local files.
    #[command(name = "loop-check")]
    LoopCheck(LoopCheckArgs),

    /// Withdraws a reviewer's earlier rejection of a unit's clip, for example when the matte
    /// that refused it was corrected and the same bytes now pass; the clip counts as accepted
    /// again. Costs nothing.
    #[command(name = "withdraw-rejection")]
    WithdrawRejection(WithdrawRejectionArgs),

    /// Installs a reviewed download as `<videos>/<slug>_<state>.mp4`.
    #[command(name = "install-clip")]
    InstallClip {
        /// Exact catalog slug.
        #[arg(short, long)]
        unit: String,
        /// Animation state.
        #[arg(long, value_parser = parse_state)]
        state: AnimState,
        /// The downloaded clip.
        #[arg(long)]
        clip: PathBuf,
        /// The ledger that recorded the download.
        #[arg(long)]
        ledger: PathBuf,
        /// Directory of installed clips.
        #[arg(long, default_value = "assets/videos")]
        videos_dir: PathBuf,
        /// Replace an installed clip.
        #[arg(long)]
        replace: bool,
    },

    /// Bakes an identity's action clips into one atlas; only states it publishes are accepted.
    /// Looping states get the seam repair `media_style.ron`'s `loops` section gives them.
    #[command(name = "bake-unit-videos")]
    BakeUnitVideos(BakeUnitVideosArgs),

    /// Bakes a single video file into a flipbook atlas using FFmpeg (centre crop).
    BakeVideo {
        /// Source video file path.
        #[arg(short, long)]
        input: PathBuf,

        /// Target output directory for generated assets.
        #[arg(short, long, default_value = "assets/textures")]
        output_dir: PathBuf,

        /// Target square frame dimension in pixels (width and height).
        #[arg(short, long, default_value_t = 256)]
        size: u32,

        /// Playback framerate in frames per second (FPS).
        #[arg(short, long, default_value_t = 24)]
        fps: u32,

        /// Unique atlas name prefix for output files.
        #[arg(short, long)]
        name: String,
    },

    /// Synthesizes a single procedural atlas as a test fixture, never as game media.
    Procedural {
        /// Exact archetype slug from the catalog. Near matches are refused.
        #[arg(short, long)]
        archetype: String,

        /// Output directory, which must be outside any runtime asset bundle.
        #[arg(short, long)]
        output_dir: PathBuf,

        /// Frame dimension in pixels (defaults to 192 for units, 256 for domes).
        #[arg(short, long)]
        size: Option<u32>,

        /// Playback framerate (defaults to 15 FPS).
        #[arg(short, long)]
        fps: Option<u32>,
    },

    /// Bakes a terrain visual theme into tileable albedo, normal, and ORM textures.
    #[command(name = "bake-terrain-theme")]
    BakeTerrainTheme {
        /// Unique theme slug to bake (e.g. "orbital_foundry").
        #[arg(short, long)]
        theme: String,

        /// Path to the terrain theme catalog RON file (default:
        /// `<assets>/catalog/terrain_themes.ron`).
        #[arg(short, long)]
        catalog: Option<PathBuf>,
    },

    /// Effect textures (plan `2026-11-09-effect-visualization.md` §6): noise, bake, review,
    /// prompts and the image model.
    #[command(flatten)]
    Effects(effect_cli::EffectCommand),

    /// Media of units' catalog modes (plan `2026-11-09-effect-visualization.md` WP13): mode
    /// clips, their review, installation and the mode atlas bake.
    #[command(flatten)]
    Modes(mode_cli::ModeCommand),

    /// Clips and start pictures handed in by an outside generator (`docs/media/README.md`):
    /// their import into the ledger and the installation of pins.
    #[command(flatten)]
    Handins(handin_cli::HandinCommand),

    /// The key backdrop (plan `2026-12-03-swarm-media.md` Amendment 1): `key-check` of a clip
    /// or a still, and in-house start pictures from the image model (`generate-pin`).
    #[command(flatten)]
    Pins(pin_cli::PinCommand),

    /// Map-look art from the image model (plan `2026-12-16-map-look.md` D-13, WP2): the free
    /// `map-art-preflight` and the paid `map-art`.
    #[command(flatten)]
    MapArt(map_art_cli::MapArtCommand),

    /// Neutral map-object stills with real transparency (plan
    /// `2026-12-16-neutral-images-with-alpha.md`): `check-still`, `import-still`,
    /// `generate-still` and `bake-sprite`.
    #[command(flatten)]
    Stills(still_cli::StillCommand),

    /// Re-bakes atlases from their provenance records with the `media_style.ron` matte (plan
    /// `2026-11-30-unit-matte-v2-and-glass-landing.md` D-10); `--changed-only` skips atlases
    /// whose inputs are unchanged.
    Rebake(rebake_cli::RebakeArgs),
    /// Writes or checks the KTX2 GPU textures (BC7 sRGB, mips) of atlases (plan
    /// `2026-12-16-flipbook-media-memory.md` D-2, D-7); `--check` measures them against the
    /// PNG masters.
    EncodeGpu(gpu_cli::EncodeGpuArgs),

    /// Checks the clips and plate sets that atlas records name in the media repository against
    /// checkouts of the pinned commits, and with `--rebake` re-bakes those atlases from them
    /// (plan `2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.5).
    #[command(name = "verify-media")]
    VerifyMedia(media_verify_cli::VerifyMediaArgs),

    /// Decodes a clip canonically at its own size and writes every frame as an 8-bit RGB PNG,
    /// printing the raw stream's SHA-256: the exact pixels a matting tool mattes and the bake
    /// unmixes (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-3).
    #[command(name = "decode-frames")]
    DecodeFrames(plates_cli::DecodeFramesArgs),

    /// Pre-matted alpha plates (plan `2026-12-09-grey-backdrop-ml-matting.md`).
    #[command(subcommand)]
    Plates(plates_cli::PlatesCommand),

    /// Interim placeholder media (plan `2026-12-15-swarm-playable.md`, D-4): `install` byte
    /// copies of verified donors from `media/interim_placeholders.ron`, or `check` them.
    #[command(subcommand)]
    Placeholders(placeholders_cli::PlaceholdersCommand),

    /// Writes the matte v2 contact sheet of every keyed atlas state to a directory outside the
    /// bundle, with the numbers of tests T-2 to T-7 and the list of states that are not keyed
    /// (plan `2026-11-30-unit-matte-v2-and-glass-landing.md` §6, stop rule S-4).
    MatteSheet(MatteSheetArgs),
    /// PNG masters in the media repository (plan `2026-12-16-flipbook-media-memory.md`
    /// Amendment 2 §A2.6): `masters pin --commit <sha>` cites them in the provenance records.
    #[command(subcommand)]
    Masters(masters_cli::MastersCommand),
}

/// Arguments of `review`.
#[derive(Args, Debug)]
struct ReviewArgs {
    /// Exact catalog slug.
    #[arg(short, long)]
    unit: String,
    /// Directory of installed clips.
    #[arg(long, default_value = "assets/videos")]
    videos_dir: PathBuf,
    /// The ledger.
    #[arg(long)]
    ledger: PathBuf,
    /// Full-size sheets (e.g. `~/scratch/veo/review`).
    #[arg(long)]
    sheets_dir: Option<PathBuf>,
    /// Downscaled sheets for the committed evidence (e.g. `docs/evidence/veo/review`).
    #[arg(long)]
    evidence_dir: Option<PathBuf>,
    /// Reject the download of this state awaiting review.
    #[arg(long, value_parser = parse_state, requires = "reason")]
    reject: Option<AnimState>,
    /// Why it is rejected, against the written review criteria.
    #[arg(long)]
    reason: Option<String>,
}

/// Arguments of `withdraw-rejection`.
#[derive(Args, Debug)]
struct WithdrawRejectionArgs {
    /// Exact catalog slug.
    #[arg(short, long)]
    unit: String,
    /// Animation state.
    #[arg(long, value_parser = parse_state)]
    state: AnimState,
    /// The clip whose rejection is withdrawn (the download, or its installed copy).
    #[arg(long)]
    clip: PathBuf,
    /// Why the rejection is withdrawn.
    #[arg(long)]
    reason: String,
    /// The media ledger.
    #[arg(long)]
    ledger: PathBuf,
}

/// Arguments of `matte-sheet`.
#[derive(Args, Debug)]
struct MatteSheetArgs {
    /// Directory the sheet is written to; must lie outside the asset bundle.
    #[arg(long)]
    out: PathBuf,

    /// Directory of the atlases and their provenance records (default: `<assets>/textures`).
    #[arg(long)]
    textures_dir: Option<PathBuf>,

    /// Directory of the source clips (default: `<assets>/videos`).
    #[arg(long)]
    videos_dir: Option<PathBuf>,

    /// Only these exact atlas names (repeatable); default: every atlas.
    #[arg(long = "atlas")]
    atlases: Vec<String>,
}

/// Result of a subcommand; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// Exit status when Veo refused a request for quota.
const EXIT_QUOTA: u8 = 3;

/// Exit status when a run stopped on a result that needs a person.
const EXIT_STOPPED: u8 = 4;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            let baker = error
                .downcast_ref::<BakerError>()
                .or_else(|| error.downcast_ref().and_then(of_effect))
                .or_else(
                    || match error.downcast_ref::<asset_baker::unit_pin::PinError>() {
                        Some(asset_baker::unit_pin::PinError::Image(effect)) => of_effect(effect),
                        _ => None,
                    },
                );
            match baker {
                Some(BakerError::VeoQuotaExhausted { .. }) => ExitCode::from(EXIT_QUOTA),
                Some(BakerError::VeoRunStopped { .. }) => ExitCode::from(EXIT_STOPPED),
                _ => ExitCode::FAILURE,
            }
        }
    }
}

/// The `BakerError` inside an effect error, if any.
fn of_effect(effect: &asset_baker::effects::EffectError) -> Option<&BakerError> {
    match effect {
        asset_baker::effects::EffectError::Baker(inner) => Some(inner.as_ref()),
        _ => None,
    }
}

fn run(cli: Cli) -> RunResult {
    let assets = cli.assets.as_deref();
    let media = cli.media_checkout.as_deref();
    match cli.command {
        Commands::AuditMedia(args) => run_audit_media(assets, args),
        Commands::GenerateDefaults { .. } => Err(BakerError::ExplicitSourcesRequired.into()),
        Commands::GenerateVeo(args) => run_generate_veo(assets, &args),
        Commands::ValidatePrompts {
            selection,
            ledger,
            clips_dir,
        } => run_validate_prompts(assets, &selection, ledger.as_deref(), clips_dir),
        Commands::VeoPreflight {
            model,
            credentials_dir,
            curl_path,
        } => run_veo_preflight(&model, credentials_dir.as_deref(), curl_path.as_deref()),
        Commands::LoopCheck(args) => run_loop_check(assets, &args),
        Commands::KeyframeFromClip { clip, at, output } => {
            run_keyframe_from_clip(&clip, at, &output)
        }
        Commands::Review(args) => run_review_command(assets, args),
        Commands::WithdrawRejection(args) => run_withdraw_rejection(assets, &args),
        Commands::InstallClip {
            unit,
            state,
            clip,
            ledger,
            videos_dir,
            replace,
        } => run_install_clip(assets, (&unit, state), &clip, &ledger, videos_dir, replace),
        Commands::BakeUnitVideos(args) => run_bake_unit_videos(assets, args, media),
        Commands::BakeVideo {
            input,
            output_dir,
            size,
            fps,
            name,
        } => run_bake_video(&input, &output_dir, size, fps, &name),
        Commands::Procedural {
            archetype,
            output_dir,
            size,
            fps,
        } => run_procedural(assets, &archetype, &output_dir, size, fps),
        Commands::BakeTerrainTheme { theme, catalog } => {
            run_bake_terrain_theme(assets, &theme, catalog)
        }
        Commands::Effects(command) => effect_cli::run(assets, command),
        Commands::Modes(command) => mode_cli::run(assets, media, command),
        Commands::Handins(command) => handin_cli::run(assets, command),
        Commands::Pins(command) => pin_cli::run(assets, command),
        Commands::MapArt(command) => map_art_cli::run(assets, command),
        Commands::Stills(command) => still_cli::run(assets, command),
        Commands::Rebake(args) => rebake_cli::run(assets, media, &args),
        Commands::EncodeGpu(args) => gpu_cli::run(assets, media, &args),
        Commands::VerifyMedia(args) => media_verify_cli::run(assets, &args),
        Commands::DecodeFrames(args) => plates_cli::run_decode_frames(&args),
        Commands::Plates(command) => plates_cli::run(assets, command),
        Commands::Placeholders(command) => placeholders_cli::run(assets, command),
        Commands::MatteSheet(args) => run_matte_sheet(assets, media, &args),
        Commands::Masters(command) => masters_cli::run(assets, media, &command),
    }
}

/// Loads the unit catalog from the asset bundle chosen by `--assets` or the search.
fn load_unit_catalog(assets: Option<&Path>) -> Result<UnitCatalog, BakerError> {
    let root = asset_baker::resolve_assets_root(assets)?;
    Ok(asset_baker::load_catalogs(&root)?.units)
}

/// Arguments of `loop-check`.
#[derive(Args, Debug)]
struct LoopCheckArgs {
    /// Exact catalog slug.
    #[arg(short, long)]
    unit: String,
    /// The looping state (idle, walk or cast) whose bake budget and seam repair apply.
    #[arg(long, value_parser = parse_state)]
    state: AnimState,
    /// The clip to measure (a download awaiting review, or an installed clip).
    #[arg(long)]
    clip: PathBuf,
    /// The picture the clip was pinned to; default: the identity's pin when the loop policy
    /// pins the state's end and the picture passes the pin rules.
    #[arg(long, conflicts_with = "no_pin")]
    pin: Option<PathBuf>,
    /// The clip was not pinned (text-to-video, or started from another picture): no start
    /// fidelity is measured.
    #[arg(long)]
    no_pin: bool,
    /// Directory of authored keyframes, where the default pin is looked up (default:
    /// `<assets>/ai_keyframes`).
    #[arg(long)]
    keyframes_dir: Option<PathBuf>,
    /// Full-size sheets of the judged frames (`<slug>_<state>_repaired.png` and `_seam.png`).
    #[arg(long, requires = "evidence_dir")]
    sheets_dir: Option<PathBuf>,
    /// Downscaled copies of the sheets for the committed evidence.
    #[arg(long, requires = "sheets_dir")]
    evidence_dir: Option<PathBuf>,
    /// Square frame side in pixels, as `bake-unit-videos --size`.
    #[arg(short, long, default_value_t = DEFAULT_UNIT_FRAME_SIZE)]
    size: u32,
    /// Playback rate, as `bake-unit-videos --fps`.
    #[arg(short, long, default_value_t = DEFAULT_UNIT_FPS)]
    fps: u32,
}

/// Which picture a loop check compares the clip's frame 0 with.
enum PinChoice {
    /// The identity's pin, if the loop policy pins the state and the picture passes the pin
    /// rules; looked up in this keyframes directory.
    Policy(PathBuf),
    /// This picture.
    File(PathBuf),
    /// None: the clip was not pinned.
    Unpinned,
}

/// One looping state of one identity, measured by [`run_one_loop_check`].
struct LoopCheckTarget<'a> {
    catalog: &'a UnitCatalog,
    style: &'a MediaStyle,
    unit: &'a str,
    state: AnimState,
    clip: &'a Path,
    spec: FrameSpec,
}

/// Measures one state's clip with the identity's budget, seam and pin, and prints the report.
fn run_one_loop_check(
    target: &LoopCheckTarget<'_>,
    pin: &PinChoice,
) -> Result<clip_review::LoopCheck, Box<dyn Error>> {
    let (unit, state) = (target.unit, target.state);
    published_states(target.catalog, unit, Some(&[state]))?;
    if !atlas_loops(state) {
        return Err(BakerError::InvalidArgument {
            reason: format!(
                "{unit} {}: the state does not loop, so it has no loop to check",
                state_slug(state)
            ),
        }
        .into());
    }
    let states = published_states(target.catalog, unit, None)?;
    let pin = match pin {
        PinChoice::Unpinned => None,
        PinChoice::File(path) => Some(path.clone()),
        PinChoice::Policy(keyframes) => target
            .style
            .loops
            .pins_end(unit, state)
            .then(|| resolve_keyframe(keyframes, unit, state))
            .and_then(|source| source.file().map(Path::to_path_buf))
            .filter(|path| check_pin(path).is_none()),
    };
    let label = format!("{unit} {}", state_slug(state));
    let request = clip_review::LoopCheckRequest {
        clip: target.clip,
        spec: target.spec,
        budget: target.spec.budget.frames_per_state(states.len()),
        seam: target
            .style
            .loops
            .spec_for(unit, state)
            .and_then(|spec| spec.seam),
        pin: pin.as_deref(),
        label: &label,
    };
    let check = clip_review::loop_check(Path::new(DEFAULT_FFMPEG_PATH), &request)?;
    println!(
        "loop-check {label}: {} ({} px {}, {} fps, budget {} frames, pin {})",
        target.clip.display(),
        target.spec.size,
        target.spec.framing,
        target.spec.fps,
        request.budget,
        pin.as_deref()
            .map_or_else(|| "none".to_string(), |path| path.display().to_string())
    );
    println!("{}", check.render());
    Ok(check)
}

/// `loop-check`: the D-6 measures of one clip; fails when the repaired frames fail.
fn run_loop_check(assets: Option<&Path>, args: &LoopCheckArgs) -> RunResult {
    let (catalog, style) = identity_style(assets, &args.unit)?;
    let framing = framing_of(&catalog, &style, &args.unit)?;
    let pin = match (&args.pin, args.no_pin, &args.keyframes_dir) {
        (Some(path), _, _) => PinChoice::File(path.clone()),
        (None, true, _) => PinChoice::Unpinned,
        (None, false, Some(dir)) => PinChoice::Policy(dir.clone()),
        (None, false, None) => {
            PinChoice::Policy(asset_baker::resolve_assets_root(assets)?.join("ai_keyframes"))
        }
    };
    let target = LoopCheckTarget {
        catalog: &catalog,
        style: &style,
        unit: &args.unit,
        state: args.state,
        clip: &args.clip,
        spec: FrameSpec {
            size: args.size,
            fps: args.fps,
            framing,
            budget: style.frame_budget,
        },
    };
    let check = run_one_loop_check(&target, &pin)?;
    if let (Some(sheets), Some(evidence)) = (&args.sheets_dir, &args.evidence_dir) {
        let stem = format!("{}_{}", args.unit, state_slug(args.state));
        let (repaired, seam) = clip_review::loop_sheets(&check, sheets, evidence, &stem)?;
        println!("  sheets: {} and {}", repaired.display(), seam.display());
    }
    if check.passes() {
        Ok(())
    } else {
        Err(format!(
            "{} {} fails the loop-continuity criterion",
            args.unit,
            state_slug(args.state)
        )
        .into())
    }
}

/// Arguments of `audit-media`.
#[derive(Args, Debug)]
struct AuditArgs {
    /// External catalog directory loaded at command invocation (default: `<assets>/catalog`).
    #[arg(long)]
    catalog_dir: Option<PathBuf>,
    /// Machine-readable JSON report destination (existing files are refused).
    #[arg(long)]
    report: PathBuf,
    /// Exit nonzero unless every identity of the required set is `Verified`.
    #[arg(long)]
    strict: bool,
    /// Required set (default: `<assets>/media/required_set.ron`).
    #[arg(long)]
    required_set: Option<PathBuf>,
    /// The Veo ledger, needed to verify clips generated by this pipeline (e.g.
    /// `docs/evidence/veo/ledger.jsonl`). Without it such clips are reported unverified.
    #[arg(long)]
    ledger: Option<PathBuf>,
}

/// `audit-media`: reports the installed media of every catalog unit and, with `--strict`,
/// fails unless every identity of the required set is `Verified`.
fn run_audit_media(assets: Option<&Path>, args: AuditArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog_dir = args.catalog_dir.unwrap_or_else(|| root.join("catalog"));
    let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(catalog_dir)?;
    let required_path = args
        .required_set
        .unwrap_or_else(|| root.join(provenance::REQUIRED_SET_FILE));
    let required = provenance::RequiredSet::load(&required_path, &catalogs.units)?;
    let ledger = match &args.ledger {
        Some(path) => Some(ledger::read_ledger_numbered(path)?),
        None => None,
    };
    let style = MediaStyle::load(&root)?;
    let repository_file = root.join(provenance::MEDIA_REPOSITORY_FILE);
    let media_repository = if repository_file.is_file() {
        Some(provenance::MediaRepository::load(&root)?)
    } else {
        None
    };
    let list_file = root.join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE);
    let placeholders = if list_file.is_file() {
        Some(asset_baker::placeholders::PlaceholderList::load(
            &list_file,
            &catalogs.units,
            &required,
        )?)
    } else {
        None
    };
    let audit = asset_baker::media_audit::audit_media(
        &root,
        &catalogs.units,
        &asset_baker::media_audit::AuditInputs {
            required: &required,
            ledger: ledger.as_deref(),
            styles: Some(&style.style),
            plates: Some(&style.plates),
            routes: Some(&style.routes),
            media_repository: media_repository.as_ref(),
            placeholders: placeholders.as_ref(),
        },
    );
    audit.write_json(&args.report)?;
    for entry in &audit.entries {
        let tier = entry
            .required_tier
            .map_or(String::new(), |tier| format!(" [{tier:?}]"));
        println!("{}{tier}", entry.summary());
    }
    for entry in &audit.mode_entries {
        match entry.status {
            MediaAuditStatus::Verified => println!("{} (mode atlas, Verified)", entry.atlas),
            MediaAuditStatus::InterimPlaceholder => println!(
                "{} (mode atlas, InterimPlaceholder: retained, {} clip(s) not in the bundle)",
                entry.atlas,
                entry.unchecked.len()
            ),
            _ => println!("{} (mode atlas, unverified)", entry.summary()),
        }
    }
    for entry in &audit.companion_entries {
        match entry.status {
            MediaAuditStatus::Verified => println!("{} (damaged companion, Verified)", entry.atlas),
            MediaAuditStatus::InterimPlaceholder => {
                println!("{} (damaged companion, InterimPlaceholder)", entry.atlas);
            }
            _ => println!("{} (damaged companion, unverified)", entry.summary()),
        }
    }
    let verified = audit
        .entries
        .iter()
        .filter(|e| e.required_tier.is_some() && e.status == MediaAuditStatus::Verified)
        .count();
    println!(
        "Required set {}: {verified} of {} verified. Report: {}. Verified provenance is not artistic approval.",
        required_path.display(),
        required.identities.len(),
        args.report.display()
    );
    let interim = audit.interim_placeholders().count();
    if interim > 0 || placeholders.as_ref().is_some_and(|list| !list.is_empty()) {
        let authority = placeholders.as_ref().map_or_else(
            || "unlisted".to_string(),
            asset_baker::placeholders::PlaceholderList::authorities,
        );
        println!("{interim} interim placeholder(s) ({authority}); not final media.");
    }
    for statement in &audit.not_checked_here {
        println!("not checked here: {statement}");
    }
    for problem in &audit.placeholder_problems {
        println!("placeholder problem: {problem}");
    }
    if args.strict {
        audit.require_verified()?;
    }
    Ok(())
}

/// The identities a Veo command works on: every showcase hero, or those named, each checked
/// against the catalog before credentials are read or anything is spent.
fn veo_units(catalog: &UnitCatalog, selection: &Selection) -> Result<Vec<String>, Box<dyn Error>> {
    let units: Vec<String> = if selection.all_starters {
        catalog
            .archetypes()
            .filter(|a| a.showcase_hero)
            .map(|a| a.slug.clone())
            .collect()
    } else if selection.units.is_empty() {
        return Err("either `--unit <slug>` or `--all-starters` must be given".into());
    } else {
        selection.units.clone()
    };
    for unit in &units {
        asset_baker::validate_catalog_slug(catalog, unit)?;
    }
    Ok(units)
}

/// The catalog, media style and plan of a Veo command.
struct PlannedRun {
    style: MediaStyle,
    root: PathBuf,
    history: LedgerHistory,
    dirs: VeoDirs,
    plan: asset_baker::RunPlan,
}

/// Loads the data (including `media/veo_request.ron`) and the ledger and plans the run of
/// `selection`, whose requests carry `seed` when one is given.
fn plan_selection(
    assets: Option<&Path>,
    selection: &Selection,
    clips_dir: PathBuf,
    ledger: Option<&Path>,
    seed: Option<u32>,
) -> Result<PlannedRun, Box<dyn Error>> {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let request = VeoRequestSettings::load(&root.join(asset_baker::VEO_REQUEST_FILE))?;
    let parameters = asset_baker::VeoParameters {
        seed,
        ..request.parameters()
    };
    let units = veo_units(&catalog, selection)?;
    let history = match ledger {
        Some(path) => LedgerHistory::load(path)?,
        None => LedgerHistory::default(),
    };
    let dirs = VeoDirs {
        keyframes: selection.keyframes_dir.clone(),
        videos: selection.videos_dir.clone(),
        clips: clips_dir,
    };
    let filter = (!selection.states.is_empty()).then_some(selection.states.as_slice());
    let plan = asset_baker::plan_run(
        &catalog,
        &style,
        &parameters,
        &units,
        filter,
        &dirs,
        &history,
    )?;
    Ok(PlannedRun {
        style,
        root,
        history,
        dirs,
        plan,
    })
}

/// `validate-prompts`: refuses while any clip a run would pay for has a prompt or negative
/// prompt problem. Every action text of every kind and override is checked when the media
/// style loads. Reads no credential.
fn run_validate_prompts(
    assets: Option<&Path>,
    selection: &Selection,
    ledger: Option<&Path>,
    clips_dir: Option<PathBuf>,
) -> RunResult {
    let clips_dir = clips_dir.unwrap_or_else(|| PathBuf::from("clips"));
    let planned = plan_selection(assets, selection, clips_dir, ledger, None)?;
    let problems = planned.plan.problems(&planned.style);
    if !problems.is_empty() {
        return Err(BakerError::PromptsInvalid { problems }.into());
    }
    println!(
        "Prompts valid for {} clip(s) to generate.",
        planned.plan.generations()
    );
    Ok(())
}

/// `generate-veo`: plans, checks and (unless a dry run) executes a paid run, or imports a clip.
fn run_generate_veo(assets: Option<&Path>, args: &GenerateArgs) -> RunResult {
    if let Some(import) = &args.import {
        return run_import(assets, args, import);
    }
    let planned = plan_selection(
        assets,
        &args.selection,
        args.clips_dir.clone(),
        Some(&args.ledger),
        args.seed,
    )?;
    if args.resolution.is_some() && !asset_baker::is_omni_model(&args.model) {
        return Err(BakerError::InvalidArgument {
            reason: format!(
                "--resolution is for Gemini Omni models; '{}' sends no resolution",
                args.model
            ),
        }
        .into());
    }
    let mut stdout = std::io::stdout().lock();
    println!("==> Veo plan (model {}):", args.model);
    planned.plan.print(&mut stdout)?;
    println!(
        "Request parameters ({} and --seed; each clip sends its own negativePrompt): {}",
        planned.root.join(asset_baker::VEO_REQUEST_FILE).display(),
        planned.plan.parameters
    );
    let regenerations = planned.plan.regenerations();
    if !args.dry_run && !regenerations.is_empty() && !args.allow_regeneration {
        return Err(BakerError::RegenerationNotAllowed {
            clips: regenerations,
        }
        .into());
    }
    let problems = planned.plan.problems(&planned.style);
    if !problems.is_empty() {
        return Err(BakerError::PromptsInvalid { problems }.into());
    }
    let budget_file = args
        .budget_file
        .clone()
        .unwrap_or_else(|| planned.root.join(BUDGET_FILE));
    let config = BudgetConfig::load(&budget_file)?;
    let spent_cents = config.spent_cents(&planned.history)?;
    let price_cents = config.price_cents(&args.model)?;
    let needed = planned.plan.generations();
    println!("Budget: {}.", config.spend_line(spent_cents));
    println!(
        "Planned cost: {needed} generation(s) at {} = {}.",
        format_usd(price_cents),
        format_usd(u64::from(needed).saturating_mul(price_cents))
    );
    if args.dry_run {
        return Ok(());
    }
    check_spend(
        &config,
        SpendRequest {
            needed,
            max_generations: args.max_generations,
            spent_cents,
            price_cents,
        },
    )?;
    let result = execute(&planned, args, needed, &mut stdout);
    let after = LedgerHistory::load(&args.ledger)
        .map_err(BakerError::from)
        .and_then(|history| config.spent_cents(&history).map_err(BakerError::from));
    match after {
        Ok(spent) => println!("Budget after the run: {}.", config.spend_line(spent)),
        Err(error) => eprintln!("cannot total the spend after the run: {error}"),
    }
    result
}

/// Resolves credentials, opens the ledger and runs the plan, sending each clip's parameters
/// ([`asset_baker::RunPlan::parameters_for`]) with each of at most `needed` generations.
fn execute(
    planned: &PlannedRun,
    args: &GenerateArgs,
    needed: u32,
    out: &mut dyn std::io::Write,
) -> RunResult {
    let veo = veo_client(
        &args.model,
        args.credentials_dir.as_deref(),
        args.curl_path.as_deref(),
    )?
    .with_parameters(planned.plan.parameters.clone());
    let omni = if asset_baker::is_omni_model(&args.model) {
        let omni = OmniClient::new(veo.clone(), &args.model)?;
        Some(match &args.resolution {
            Some(resolution) => omni.with_resolution(resolution)?,
            None => omni,
        })
    } else {
        None
    };
    let client: &dyn VideoService = match &omni {
        Some(omni) => omni,
        None => &veo,
    };
    println!(
        "==> Veo run: {needed} generation(s) at most, {} with model {}.",
        client.mode().label(),
        client.model()
    );
    let mut ledger = Ledger::open(&args.ledger, ledger::new_run_id())?;
    let summary = asset_baker::execute_plan(
        &planned.plan,
        RunContext {
            client,
            ledger: &mut ledger,
            history: &planned.history,
            dirs: &planned.dirs,
            max_generations: args.max_generations.unwrap_or(needed),
            out,
        },
    )?;
    println!(
        "==> Done: {} started, {} downloaded. Review with `asset_baker review` before installing.",
        summary.started, summary.downloaded
    );
    Ok(())
}

/// Resolves the key from the environment or `credentials_dir` and builds a client.
fn veo_client(
    model: &str,
    credentials_dir: Option<&Path>,
    curl_path: Option<&Path>,
) -> Result<VeoClient, BakerError> {
    let search_root = match credentials_dir {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().map_err(|source| BakerError::Io {
            path: PathBuf::from("."),
            source,
        })?,
    };
    let credentials =
        asset_baker::resolve_credentials_from(|name| std::env::var(name).ok(), &search_root)?;
    let client = VeoClient::with_credentials(credentials).with_model(model);
    Ok(match curl_path {
        Some(path) => client.with_curl_path(path),
        None => client,
    })
}

/// `generate-veo --import`: records a clip fetched by hand against its recorded operation.
fn run_import(assets: Option<&Path>, args: &GenerateArgs, import: &[String]) -> RunResult {
    let [slug, state, file] = import else {
        return Err("--import takes <SLUG> <STATE> <FILE>".into());
    };
    let operation = args
        .operation
        .as_deref()
        .ok_or(BakerError::ImportNeedsOperation)?;
    let state = parse_state(state)?;
    let catalog = load_unit_catalog(assets)?;
    asset_baker::validate_catalog_slug(&catalog, slug)?;
    published_states(&catalog, slug, Some(&[state]))?;
    let history = LedgerHistory::load(&args.ledger)?;
    let dirs = VeoDirs {
        keyframes: args.selection.keyframes_dir.clone(),
        videos: args.selection.videos_dir.clone(),
        clips: args.clips_dir.clone(),
    };
    let mut ledger = Ledger::open(&args.ledger, ledger::new_run_id())?;
    let target = clip_review::import_clip(
        Path::new(DEFAULT_FFPROBE_PATH),
        &history,
        &mut ledger,
        &dirs,
        (slug, state),
        Path::new(file),
        operation,
    )?;
    println!(
        "Imported {} for {slug} {}; review it before installing.",
        target.display(),
        state_slug(state)
    );
    Ok(())
}

/// `veo-preflight`: one free authenticated GET; prints the mode, status and visibility only.
fn run_veo_preflight(
    model: &str,
    credentials_dir: Option<&Path>,
    curl_path: Option<&Path>,
) -> RunResult {
    let client = veo_client(model, credentials_dir, curl_path)?;
    if asset_baker::is_omni_model(model) {
        return run_omni_preflight(&OmniClient::new(client, model)?);
    }
    let report = client.preflight()?;
    println!("Mode: {}", report.mode.label());
    println!("Model: {}", report.model);
    println!("HTTP status: {}", report.http_status);
    if let Some(status) = &report.error_status {
        println!("Error status: {status}");
    }
    let visible = report.model_visible();
    println!("Model visible: {}", if visible { "yes" } else { "no" });
    if visible {
        Ok(())
    } else {
        Err(format!(
            "the key cannot read model '{model}' (HTTP {})",
            report.http_status
        )
        .into())
    }
}

/// `veo-preflight --model gemini-omni-*`: the free probes of [`OmniClient::preflight`],
/// printed with each refusal's status and redacted message. The project-less express probes
/// are reported as not applicable in OAuth mode.
fn run_omni_preflight(client: &OmniClient) -> RunResult {
    let report = client.preflight()?;
    println!("Mode: {} (global endpoint)", client.mode().label());
    println!("Model: {}", report.model_id);
    for (what, probe) in [
        ("Model resource", Some(&report.model)),
        ("Interactions API", Some(&report.interactions)),
        (
            "Model resource, project-less path",
            report.express_model.as_ref(),
        ),
        (
            "Interactions API, project-less path",
            report.express_interactions.as_ref(),
        ),
        (
            "Interactions API, empty create (POST {})",
            Some(&report.empty_create),
        ),
    ] {
        let Some(probe) = probe else {
            println!("{what}: not applicable (an API-key express-mode diagnosis)");
            continue;
        };
        println!("{what}: HTTP {}", probe.http_status);
        if let Some(status) = &probe.error_status {
            println!("  error status: {status}");
        }
        if let Some(message) = &probe.message {
            println!("  message: {message}");
        }
    }
    let reachable = report.interactions_reachable();
    println!(
        "Interactions API reachable with these credentials: {}",
        if reachable { "yes" } else { "no" }
    );
    if reachable {
        Ok(())
    } else {
        Err(format!(
            "these credentials cannot call the Interactions API for '{}' (HTTP {})",
            report.model_id, report.interactions.http_status
        )
        .into())
    }
}

/// `keyframe-from-clip`: the frame of a clip at `at` seconds.
fn run_keyframe_from_clip(clip: &Path, at: f64, output: &Path) -> RunResult {
    let at = std::time::Duration::try_from_secs_f64(at).map_err(|error| {
        BakerError::InvalidArgument {
            reason: format!("--at {at}: {error}"),
        }
    })?;
    clip_review::extract_keyframe(Path::new(DEFAULT_FFMPEG_PATH), clip, at, output)?;
    println!("Wrote {}", output.display());
    Ok(())
}

/// The identity and files a `review` works on.
struct ReviewTarget<'a> {
    unit: &'a str,
    videos_dir: PathBuf,
    ledger: &'a Path,
}

impl ReviewTarget<'_> {
    fn dirs(&self) -> VeoDirs {
        VeoDirs {
            keyframes: PathBuf::new(),
            videos: self.videos_dir.clone(),
            clips: PathBuf::new(),
        }
    }
}

/// `review`: contact sheets of each published state's clip awaiting review, else installed.
fn run_review(
    assets: Option<&Path>,
    target: &ReviewTarget<'_>,
    sheets_dir: Option<PathBuf>,
    evidence_dir: Option<PathBuf>,
) -> RunResult {
    let (Some(sheets_dir), Some(evidence_dir)) = (sheets_dir, evidence_dir) else {
        return Err(
            "review needs --sheets-dir and --evidence-dir (or --reject and --reason)".into(),
        );
    };
    let (catalog, style) = identity_style(assets, target.unit)?;
    let framing = framing_of(&catalog, &style, target.unit)?;
    let spec = FrameSpec {
        size: DEFAULT_UNIT_FRAME_SIZE,
        fps: DEFAULT_UNIT_FPS,
        framing,
        budget: style.frame_budget,
    };
    let keyframes = asset_baker::resolve_assets_root(assets)?.join("ai_keyframes");
    let records = ledger::read_ledger(target.ledger)?;
    let history = LedgerHistory::from_records(&records);
    let dirs = target.dirs();
    let mut written = 0;
    for state in published_states(&catalog, target.unit, None)? {
        let Some(clip) = clip_review::review_target(&history, &dirs, target.unit, state) else {
            println!("{} {}: no clip to review", target.unit, state_slug(state));
            continue;
        };
        let name = format!("{}_{}.png", target.unit, state_slug(state));
        clip_review::contact_sheet(
            Path::new(DEFAULT_FFMPEG_PATH),
            Path::new(DEFAULT_FFPROBE_PATH),
            &clip,
            &sheets_dir.join(&name),
            &evidence_dir.join(&name),
        )?;
        let framed_name = format!("{}_{}_framed.png", target.unit, state_slug(state));
        let bar = clip_review::framed_sheet(
            Path::new(DEFAULT_FFMPEG_PATH),
            &clip,
            spec,
            &sheets_dir.join(&framed_name),
            &evidence_dir.join(&framed_name),
        )?;
        println!(
            "{} {}: {} -> {} and {} ({framing}{})",
            target.unit,
            state_slug(state),
            clip.display(),
            sheets_dir.join(&name).display(),
            sheets_dir.join(&framed_name).display(),
            bar_note(bar)
        );
        let sha256 = ledger::sha256_file(&clip)?;
        if let Some(note) =
            asset_baker::handin::external_note(&records, target.unit, state, &sha256)
        {
            println!("  {note}");
        }
        if atlas_loops(state) {
            let check_target = LoopCheckTarget {
                catalog: &catalog,
                style: &style,
                unit: target.unit,
                state,
                clip: &clip,
                spec,
            };
            let check = run_one_loop_check(&check_target, &PinChoice::Policy(keyframes.clone()))?;
            let stem = format!("{}_{}", target.unit, state_slug(state));
            let (repaired, seam) =
                clip_review::loop_sheets(&check, &sheets_dir, &evidence_dir, &stem)?;
            println!("  sheets: {} and {}", repaired.display(), seam.display());
        }
        written += 1;
    }
    if written == 0 {
        return Err(format!("{} has no clip to review", target.unit).into());
    }
    Ok(())
}

/// The catalog and the media style, after checking that `unit` is a catalog identity.
fn identity_style(
    assets: Option<&Path>,
    unit: &str,
) -> Result<(UnitCatalog, MediaStyle), Box<dyn Error>> {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    asset_baker::validate_catalog_slug(&catalog, unit)?;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    Ok((catalog, style))
}

/// The framing `style` gives `unit`'s render shape.
fn framing_of(
    catalog: &UnitCatalog,
    style: &MediaStyle,
    unit: &str,
) -> Result<BakeFraming, Box<dyn Error>> {
    let shape = catalog
        .get_by_slug(unit)
        .map(|archetype| archetype.shape)
        .ok_or_else(|| format!("'{unit}' is not a catalog identity"))?;
    Ok(style.framing.framing_for(unit, &shape))
}

/// The seam repair `style`'s loop policy gives each of `states` of `unit` (loops plan, D-1 and
/// D-5); states without one are absent.
fn seam_repairs(
    style: &MediaStyle,
    unit: &str,
    states: &[AnimState],
) -> BTreeMap<AnimState, SeamRepair> {
    states
        .iter()
        .filter_map(|state| {
            let seam = style.loops.spec_for(unit, *state)?.seam?;
            Some((*state, seam))
        })
        .collect()
}

/// `, bars #rrggbb` for a measured bar colour, else nothing.
fn bar_note(bar: Option<[u8; 3]>) -> String {
    bar.map_or(String::new(), |[r, g, b]| {
        format!(", bars #{r:02x}{g:02x}{b:02x}")
    })
}

/// `review --reject`: records the rejection of a download awaiting review.
fn run_reject(
    assets: Option<&Path>,
    target: &ReviewTarget<'_>,
    state: AnimState,
    reason: &str,
) -> RunResult {
    let catalog = load_unit_catalog(assets)?;
    published_states(&catalog, target.unit, Some(&[state]))?;
    let history = LedgerHistory::load(target.ledger)?;
    let mut ledger = Ledger::open(target.ledger, ledger::new_run_id())?;
    let sha256 = clip_review::reject_clip(&history, &mut ledger, target.unit, state, reason)?;
    println!(
        "Rejected {} {} ({sha256}); the next run may regenerate it with --allow-regeneration.",
        target.unit,
        state_slug(state)
    );
    Ok(())
}

/// `review`: the contact sheets, or with `--reject` a rejection.
fn run_review_command(assets: Option<&Path>, args: ReviewArgs) -> RunResult {
    let target = ReviewTarget {
        unit: &args.unit,
        videos_dir: args.videos_dir,
        ledger: &args.ledger,
    };
    match (args.reject, args.reason) {
        (Some(state), Some(reason)) => run_reject(assets, &target, state, &reason),
        _ => run_review(assets, &target, args.sheets_dir, args.evidence_dir),
    }
}

/// `withdraw-rejection`: records that the standing rejection of a unit's clip is withdrawn.
fn run_withdraw_rejection(assets: Option<&Path>, args: &WithdrawRejectionArgs) -> RunResult {
    let (unit, state) = (args.unit.as_str(), args.state);
    let catalog = load_unit_catalog(assets)?;
    published_states(&catalog, unit, Some(&[state]))?;
    let sha256 =
        clip_review::withdraw_rejection(&args.ledger, (unit, state), &args.clip, &args.reason)?;
    println!(
        "Withdrew the rejection of {unit} {} ({sha256}); it counts as accepted again.",
        state_slug(state)
    );
    Ok(())
}

/// `install-clip`: installs a reviewed download.
fn run_install_clip(
    assets: Option<&Path>,
    (unit, state): (&str, AnimState),
    clip: &Path,
    ledger: &Path,
    videos_dir: PathBuf,
    replace: bool,
) -> RunResult {
    let catalog = load_unit_catalog(assets)?;
    published_states(&catalog, unit, Some(&[state]))?;
    let history = LedgerHistory::load(ledger)?;
    let dirs = VeoDirs {
        keyframes: PathBuf::new(),
        videos: videos_dir,
        clips: PathBuf::new(),
    };
    let target = clip_review::install_clip(
        Path::new(DEFAULT_FFPROBE_PATH),
        &history,
        &dirs,
        unit,
        state,
        clip,
        replace,
    )?;
    println!("Installed {}", target.display());
    Ok(())
}

/// The arguments of `bake-unit-videos`.
#[derive(Args, Debug)]
struct BakeUnitVideosArgs {
    /// Exact catalog slug.
    #[arg(short, long)]
    unit: String,

    /// Idle clip.
    #[arg(long)]
    idle: Option<PathBuf>,

    /// Walk clip.
    #[arg(long)]
    walk: Option<PathBuf>,

    /// Attack clip.
    #[arg(long)]
    attack: Option<PathBuf>,

    /// Constructing clip.
    #[arg(long)]
    constructing: Option<PathBuf>,

    /// Cast clip.
    #[arg(long)]
    cast: Option<PathBuf>,

    /// The damaged clip: the damaged variant of Idle, `<slug>_damaged.mp4` (plan
    /// `2026-12-16-damaged-media-state.md`). Packed after the states, or alone into the
    /// companion atlas with `--companion damaged`.
    #[arg(long)]
    damaged: Option<PathBuf>,

    /// `STATE=CLIP`: the damaged variant of another state (`walk`, `attack`, `cast`;
    /// `<slug>_damaged_<state>.mp4`). Repeat per state.
    #[arg(long = "damaged-variant", value_name = "STATE=CLIP")]
    damaged_variant: Vec<String>,

    /// `damaged`: bake only the damaged clips, into the identity's companion atlas
    /// `<slug>.damaged`, leaving its own atlas (which must be in the output directory) as
    /// it is (plan `2026-12-16-damaged-media-state.md`, Amendment 1).
    #[arg(long, value_enum)]
    companion: Option<Companion>,

    /// Target output directory for generated assets.
    #[arg(short, long, default_value = "assets/textures")]
    output_dir: PathBuf,

    /// Directory of installed clips; every clip must be a file directly inside it, because
    /// the provenance record names clips by file name.
    #[arg(long, default_value = "assets/videos")]
    videos_dir: PathBuf,

    /// Ledger in which to find the `downloaded` line of each clip this pipeline generated.
    #[arg(long)]
    ledger: Option<PathBuf>,

    /// `STATE=COMMIT`: the state's clip was committed by the original Veo work in COMMIT and
    /// has no ledger record (provenance origin `LegacyVeo`). Repeat per state.
    #[arg(long = "legacy-veo", value_name = "STATE=COMMIT")]
    legacy_veo: Vec<String>,

    /// `SLICE=FILE`: the slice's clip was made outside this pipeline (for example in
    /// Google Flow); FILE is a RON `ClipOrigin::ExternalClip(...)` record of it. SLICE is
    /// a state (`idle`, ...) or a damaged variant (`damaged`, `damaged_<state>`). Repeat
    /// per slice (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-9).
    #[arg(long = "external-origin", value_name = "SLICE=FILE")]
    external_origin: Vec<String>,

    /// `SLICE=DIR`: bake the slice from the pre-matted alpha plate set in DIR instead of
    /// keying it; the plates are checked (P-1 to P-7) and the colour unmixed by the baker.
    /// SLICE is a state or a damaged variant, as for `--external-origin`. Repeat per slice
    /// (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-4).
    #[arg(long = "plates", value_name = "SLICE=DIR")]
    plates: Vec<String>,

    /// `ROOT=COMMIT`: ROOT is a checkout of the media repository at COMMIT (plan
    /// `2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.4); every state's record
    /// names where its clip and plate set are in it, and a clip or plate set outside ROOT
    /// is refused. COMMIT is recorded as given; `verify-media` checks what it holds.
    #[arg(long = "media-source", value_name = "ROOT=COMMIT")]
    media_source: Option<String>,

    /// Target square frame dimension in pixels.
    #[arg(short, long, default_value_t = DEFAULT_UNIT_FRAME_SIZE)]
    size: u32,

    /// Playback framerate.
    #[arg(short, long, default_value_t = DEFAULT_UNIT_FPS)]
    fps: u32,
}

/// Which companion atlas `bake-unit-videos --companion` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Companion {
    /// The damaged companion `<slug>.damaged` (plan `2026-12-16-damaged-media-state.md`,
    /// Amendment 1).
    Damaged,
}

/// Where and how `bake-unit-videos` bakes, and how it learns each clip's origin.
struct BakeTarget {
    output_dir: PathBuf,
    videos_dir: PathBuf,
    ledger: Option<PathBuf>,
    legacy_veo: Vec<String>,
    external_origin: Vec<String>,
    plates: Vec<String>,
    media_source: Option<String>,
    size: u32,
    fps: u32,
    companion: Option<Companion>,
}

/// The clips of one `bake-unit-videos` run as slices, in the order they are packed: the
/// states in the command's order (Idle, Constructing, Walk, Attack, Cast, as every atlas
/// baked so far), then the damaged variants in state order (`--damaged` for Idle, then
/// `--damaged-variant STATE=CLIP`).
fn unit_clips(
    states: [(AnimState, Option<PathBuf>); 5],
    damaged: Option<PathBuf>,
    variants: &[String],
) -> Result<Vec<(SliceKey, PathBuf)>, Box<dyn Error>> {
    let mut damaged_clips: BTreeMap<AnimState, PathBuf> =
        state_values(variants, "--damaged-variant")?
            .into_iter()
            .map(|(state, clip)| (state, PathBuf::from(clip)))
            .collect();
    if let Some(clip) = damaged {
        if damaged_clips.insert(AnimState::Idle, clip).is_some() {
            return Err(
                "--damaged is the damaged Idle clip; --damaged-variant names idle too".into(),
            );
        }
    }
    let ordered: Vec<(SliceKey, PathBuf)> = states
        .into_iter()
        .filter_map(|(state, path)| path.map(|p| (SliceKey::Action(state), p)))
        .chain(
            asset_baker::manifest::DAMAGED_STATES
                .into_iter()
                .filter_map(|state| {
                    damaged_clips
                        .remove(&state)
                        .map(|p| (SliceKey::Damaged(state), p))
                }),
        )
        .collect();
    if let Some(state) = damaged_clips.keys().next() {
        return Err(format!(
            "{state:?} has no damaged variant (only Idle, Walk, Attack and Cast have one)"
        )
        .into());
    }
    Ok(ordered)
}

/// The atlas a bake writes and its frame budget ([`damaged_bake::plan_unit_bake`]); a
/// companion bake reads its identity's manifest from the output directory.
fn plan_bake<'a>(
    unit: &'a str,
    slots: &[SliceKey],
    style: &MediaStyle,
    target: &BakeTarget,
) -> Result<damaged_bake::UnitBakePlan<'a>, Box<dyn Error>> {
    let identity = match target.companion {
        Some(Companion::Damaged) => {
            let path = target.output_dir.join(format!("{unit}.flipbook.ron"));
            // `Some(None)`: a companion bake whose identity has no atlas yet, which the plan refuses.
            Some(
                path.is_file()
                    .then(|| asset_baker::manifest::FlipbookAtlasMeta::load_from_ron(&path))
                    .transpose()?,
            )
        }
        None => None,
    };
    let companion = identity
        .as_ref()
        .map(|identity| damaged_bake::CompanionTarget {
            identity: identity.as_ref(),
            frame_size: target.size,
        });
    Ok(damaged_bake::plan_unit_bake(
        unit,
        slots,
        style.frame_budget,
        companion,
    )?)
}

/// `bake-unit-videos`: packs the given clips into one atlas with its provenance record,
/// refusing states the identity does not publish and naming the published states that are
/// missing; with `--companion damaged`, bakes the damaged clips alone into the identity's
/// companion atlas.
fn run_bake_unit_videos(
    assets: Option<&Path>,
    args: BakeUnitVideosArgs,
    media_checkout: Option<&Path>,
) -> RunResult {
    let states = [
        (AnimState::Idle, args.idle),
        (AnimState::Constructing, args.constructing),
        (AnimState::Walk, args.walk),
        (AnimState::Attack, args.attack),
        (AnimState::Cast, args.cast),
    ];
    let clips = unit_clips(states, args.damaged, &args.damaged_variant)?;
    let target = &BakeTarget {
        output_dir: args.output_dir,
        videos_dir: args.videos_dir,
        ledger: args.ledger,
        legacy_veo: args.legacy_veo,
        external_origin: args.external_origin,
        plates: args.plates,
        media_source: args.media_source,
        size: args.size,
        fps: args.fps,
        companion: args.companion,
    };
    bake_unit_clips(assets, &args.unit, clips, (target, media_checkout))
}

/// The bake of [`run_bake_unit_videos`], from its clips as slices.
fn bake_unit_clips(
    assets: Option<&Path>,
    unit: &str,
    clips: Vec<(SliceKey, PathBuf)>,
    (target, media_checkout): (&BakeTarget, Option<&Path>),
) -> RunResult {
    let (catalog, style) = identity_style(assets, unit)?;
    let framing = framing_of(&catalog, &style, unit)?;
    let slots: Vec<SliceKey> = clips.iter().map(|(slot, _)| *slot).collect();
    let plan = plan_bake(unit, &slots, &style, target)?;
    let bases: Vec<AnimState> = slots.iter().filter_map(|slot| slot.base_state()).collect();
    published_states(&catalog, unit, Some(&bases))?;
    let seams = seam_repairs(&style, unit, &bases);
    if plan.layout == damaged_bake::DamagedLayout::Packed {
        warn_missing_states(&catalog, unit, &bases)?;
    }
    let clips = clip_origins(unit, clips, target)?;
    let atlas = plan.atlas_name();
    println!(
        "==> Baking {} video clips for unit '{unit}' into '{atlas}' in {:?} ({framing})...",
        clips.len(),
        target.output_dir
    );
    let spec = FrameSpec {
        size: target.size,
        fps: target.fps,
        framing,
        budget: plan.budget,
    };
    let plate_sets: BTreeMap<SliceKey, PathBuf> = slot_values(&target.plates, "--plates")?
        .into_iter()
        .map(|(slot, dir)| (slot, PathBuf::from(dir)))
        .collect();
    let plates = (!plate_sets.is_empty()).then_some(asset_baker::ffmpeg_importer::PlatesInputs {
        spec: &style.plates,
        sets: &plate_sets,
    });
    let media = target
        .media_source
        .as_deref()
        .map(provenance::MediaSource::parse)
        .transpose()?;
    let record = provenance::bake_slices_with_provenance(
        &atlas,
        &clips,
        (&target.videos_dir, &target.output_dir),
        spec,
        (&seams, None),
        (Some(&style.matte), plates),
        media.as_ref(),
    )?;
    print_bake(&record);
    gpu_cli::write_gpu_texture(&target.output_dir, &record.name, &style, media_checkout)
}

/// Warns about the states `unit` publishes that a bake of its atlas leaves out.
fn warn_missing_states(
    catalog: &UnitCatalog,
    unit: &str,
    given: &[AnimState],
) -> Result<(), Box<dyn Error>> {
    let missing: Vec<&str> = published_states(catalog, unit, None)?
        .into_iter()
        .filter(|state| !given.contains(state))
        .map(state_slug)
        .collect();
    if !missing.is_empty() {
        eprintln!(
            "Warning: '{unit}' also publishes {missing:?}; the game shows \"No approved media\" until they are baked."
        );
    }
    Ok(())
}

/// Prints what a bake wrote: the atlas, and per slice its seam repair, bars and matte.
fn print_bake(record: &provenance::MediaProvenance) {
    println!(
        "    Successfully generated multi-action atlas '{}' ({} slices at {}x{} @ {} fps, {} frames per slice at most) with its provenance record.",
        record.name,
        record.slices().count(),
        record.bake.frame_size,
        record.bake.frame_size,
        record.bake.fps,
        record.bake.max_frames_per_state
    );
    for (slot, entry) in record.slices() {
        let label = slot.stem();
        if let Some(seam) = entry.seam {
            println!(
                "    {label}: seam repair, loop sampling, scale lock {} per mille, cross-fade {} frames",
                seam.scale_permille, seam.crossfade_frames
            );
        }
        if let Some(bar) = entry.bar_rgb {
            let [r, g, b] = bar;
            println!("    {label}: bars #{r:02x}{g:02x}{b:02x}");
        }
        print_matte(label, entry.matte.as_ref());
    }
}

/// Prints what matte v2 did to one slice (plan `2026-11-30-unit-matte-v2-and-glass-landing.md`
/// D-10): the measured key, noise and coverage of a keyed clip, or that a `per_clip` entry
/// baked it opaque. Prints nothing for a slice baked without a matte spec.
fn print_matte(label: &str, matte: Option<&provenance::StateMatte>) {
    match matte {
        Some(provenance::StateMatte::Keyed {
            key_oklab_milli,
            noise_milli,
            coverage_permille,
            ..
        }) => println!(
            "    {label}: keyed, measured key OKLab {key_oklab_milli:?} milli, noise {noise_milli} milli, opaque {coverage_permille} per mille"
        ),
        Some(provenance::StateMatte::Opaque { reason }) => {
            println!("    {label}: opaque by media_style.ron per_clip ({reason:?})");
        }
        Some(provenance::StateMatte::LegacyV2(_)) => {
            println!("    {label}: the reviewed branch's format 2 matte");
        }
        Some(provenance::StateMatte::Plates {
            plate_set_id,
            alpha_source,
            backdrop_srgb8,
            checks,
            ..
        }) => println!(
            "    {label}: plates {plate_set_id} ({}), backdrop {backdrop_srgb8:?}, {}",
            alpha_source.id,
            plates_cli::checks_text(checks)
        ),
        None => {}
    }
}

/// `matte-sheet`: writes the contact sheet and prints its summary.
fn run_matte_sheet(
    assets: Option<&Path>,
    media: Option<&Path>,
    args: &MatteSheetArgs,
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let or_default =
        |given: &Option<PathBuf>, sub: &str| given.clone().unwrap_or_else(|| root.join(sub));
    let textures_dir = or_default(&args.textures_dir, "textures");
    let videos_dir = or_default(&args.videos_dir, "videos");
    let summary = matte_sheet::write_contact_sheet(matte_sheet::SheetRequest {
        assets_root: &root,
        textures_dir: &textures_dir,
        media_checkout: media,
        videos_dir: &videos_dir,
        out_dir: &args.out,
        atlases: &args.atlases,
        style: &style,
        ground_rgb: matte_sheet::ground_colour(&root)?,
    })?;
    print!(
        "{}",
        matte_sheet::summary_text(&summary.survey, &summary.checks)
    );
    println!(
        "==> Wrote {} page(s) and '{}'.",
        summary.pages.len(),
        summary.summary.display()
    );
    let failing = summary
        .checks
        .iter()
        .filter(|check| !check.failures().is_empty())
        .count();
    let problems = summary.survey.problems().count();
    if failing > 0 || problems > 0 {
        return Err(format!(
            "{failing} keyed state(s) break an asserted bound of T-2 to T-12 (T-7 and T-11 are reported, plan Amendment 5) and {problems} record(s) contradict media_style.ron (T-8); see the summary"
        )
        .into());
    }
    Ok(())
}

/// Parses `--legacy-veo STATE=COMMIT` values.
fn legacy_origins(values: &[String]) -> Result<BTreeMap<AnimState, String>, Box<dyn Error>> {
    state_values(values, "--legacy-veo")
}

/// The `STATE=VALUE` entries of the repeatable option `option`, each state at most once.
fn state_values(
    values: &[String],
    option: &str,
) -> Result<BTreeMap<AnimState, String>, Box<dyn Error>> {
    let mut parsed = BTreeMap::new();
    for entry in values {
        let (state, value) = entry
            .split_once('=')
            .ok_or_else(|| format!("{option} '{entry}' is not STATE=VALUE"))?;
        if parsed
            .insert(parse_state(state)?, value.to_string())
            .is_some()
        {
            return Err(format!("{option} names {state} twice").into());
        }
    }
    Ok(parsed)
}

/// The `SLICE=VALUE` entries of the repeatable option `option` of `bake-unit-videos`, each
/// slice at most once: a state (`idle`, ...) or a damaged variant (`damaged`,
/// `damaged_<state>`; plan `2026-12-16-damaged-media-state.md` §5.4). A morph is refused: it
/// belongs to a mode atlas.
fn slot_values(
    values: &[String],
    option: &str,
) -> Result<BTreeMap<SliceKey, String>, Box<dyn Error>> {
    let mut parsed = BTreeMap::new();
    for entry in values {
        let (slice, value) = entry
            .split_once('=')
            .ok_or_else(|| format!("{option} '{entry}' is not SLICE=VALUE"))?;
        let slot = SliceKey::parse(slice)?;
        if slot.base_state().is_none() {
            return Err(format!("{option} names {slice}, a slice of a mode atlas").into());
        }
        if parsed.insert(slot, value.to_string()).is_some() {
            return Err(format!("{option} names {slice} twice").into());
        }
    }
    Ok(parsed)
}

/// The `--external-origin` records: each file holds one RON `ClipOrigin`, which must be an
/// `ExternalClip`.
fn external_origins(
    values: &[String],
) -> Result<BTreeMap<SliceKey, provenance::ClipOrigin>, Box<dyn Error>> {
    let mut origins = BTreeMap::new();
    for (slot, file) in slot_values(values, "--external-origin")? {
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("cannot read '{file}': {error}"))?;
        let origin: provenance::ClipOrigin =
            ron::from_str(&text).map_err(|error| format!("'{file}': {error}"))?;
        if !matches!(origin, provenance::ClipOrigin::ExternalClip { .. }) {
            return Err(format!("'{file}' is not an ExternalClip origin").into());
        }
        origins.insert(slot, origin);
    }
    Ok(origins)
}

/// The origin of each clip: `--legacy-veo` for the states it names, `--external-origin` for
/// the slices it names, otherwise the ledger's `downloaded` or `external_downloaded` line of
/// the clip's bytes for its slice (a damaged clip's is its hand-in's line). A clip with none
/// is refused before baking.
fn clip_origins(
    unit: &str,
    clips: Vec<(SliceKey, PathBuf)>,
    target: &BakeTarget,
) -> Result<Vec<provenance::SliceClip>, Box<dyn Error>> {
    let mut legacy = legacy_origins(&target.legacy_veo)?;
    let mut external = external_origins(&target.external_origin)?;
    let records = match &target.ledger {
        Some(path) => ledger::read_ledger_numbered(path)?,
        None => Vec::new(),
    };
    let mut baked = Vec::with_capacity(clips.len());
    for (slot, path) in clips {
        let legacy_commit = match slot {
            SliceKey::Action(state) => legacy.remove(&state),
            SliceKey::Damaged(_) | SliceKey::Morph(_) => None,
        };
        let origin = if let Some(commit) = legacy_commit {
            provenance::ClipOrigin::LegacyVeo { commit }
        } else if let Some(origin) = external.remove(&slot) {
            origin
        } else {
            let sha256 = ledger::sha256_file(&path)?;
            provenance::slice_origin_from_ledger(&records, unit, slot, &sha256).ok_or_else(|| {
                format!(
                    "{unit} {}: '{}' has no `downloaded` or `external_downloaded` line in the ledger and no --legacy-veo or --external-origin origin; its provenance is unknown",
                    slot.stem(),
                    path.display()
                )
            })?
        };
        baked.push(provenance::SliceClip {
            slot,
            path,
            origin,
            media: None,
        });
    }
    let unused = legacy
        .keys()
        .map(|state| state_slug(*state))
        .chain(external.keys().map(|slot| slot.stem()))
        .next();
    if let Some(slice) = unused {
        return Err(format!(
            "--legacy-veo or --external-origin names {slice}, for which no clip was given"
        )
        .into());
    }
    Ok(baked)
}

/// `bake-video`: bakes one video file into a flipbook atlas.
fn run_bake_video(input: &Path, output_dir: &Path, size: u32, fps: u32, name: &str) -> RunResult {
    println!(
        "==> Baking video {:?} into atlas '{}' at {}x{} @ {} fps...",
        input, name, size, size, fps
    );
    let meta = asset_baker::bake_custom_video(input, output_dir, name, size, fps)?;
    println!(
        "    Successfully generated '{}' with {} frames.",
        meta.name, meta.total_frames
    );
    Ok(())
}

/// `procedural`: synthesizes one archetype's test-fixture atlas from the run-time catalog.
fn run_procedural(
    assets: Option<&Path>,
    archetype: &str,
    output_dir: &Path,
    size: Option<u32>,
    fps: Option<u32>,
) -> RunResult {
    println!("==> Synthesizing procedural archetype '{}'...", archetype);
    // Checked first so that a refused path does not cost the render.
    asset_baker::ensure_outside_runtime_assets(output_dir)?;
    let catalog = load_unit_catalog(assets)?;
    let output = asset_baker::generate_procedural_atlas(&catalog, archetype, size, fps)?;
    asset_baker::write_procedural_atlas(&output, output_dir)?;

    println!(
        "    Successfully generated '{}' ({} frames at {}x{} @ {} fps).",
        output.meta.name,
        output.meta.total_frames,
        output.meta.frame_width,
        output.meta.frame_height,
        output.meta.fps
    );
    Ok(())
}

/// `bake-terrain-theme`: bakes one terrain theme's textures into the asset bundle.
fn run_bake_terrain_theme(
    assets: Option<&Path>,
    theme: &str,
    catalog: Option<PathBuf>,
) -> RunResult {
    let assets = asset_baker::resolve_assets_root(assets)?;
    let catalog = catalog.unwrap_or_else(|| assets.join("catalog/terrain_themes.ron"));
    println!(
        "==> Baking terrain theme '{theme}' from catalog {:?} (assets: {:?})...",
        catalog, assets
    );
    match asset_baker::bake_theme(&catalog, theme, &assets) {
        Ok(report) => {
            println!("{report}");
            println!("==> Terrain theme '{theme}' baked successfully.");
            Ok(())
        }
        Err(err) => {
            eprintln!("Error baking terrain theme '{theme}': {err}");
            Err(Box::new(err))
        }
    }
}
