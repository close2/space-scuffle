//! The neutral-still subcommands of the `asset_baker` binary (plan
//! `docs/plans/2026-12-16-neutral-images-with-alpha.md`, D-4 to D-6 and Amendment 1).
//!
//! # Responsibility
//! - `check-still --still <png>`: prints a still's P-S1 to P-S5 measures against the limits of
//!   `media_style.ron` with PASS or FAIL. Free; writes nothing.
//! - `import-still --still <png> --media-source ROOT=COMMIT --agent <who>`: records a still a
//!   Flow run left in a media checkout ([`asset_baker::still_handin::import_still`]). Free.
//! - `generate-still --requests <json> --id <id> --candidates <n>`: asks the image model for
//!   `n` transparent candidates of one still ([`asset_baker::neutral_still::run_still_job`]).
//!   Paid.
//! - `bake-sprite --media-source ROOT=COMMIT --still <png> --catalog-entry <entry> --name
//!   <stem>`: bakes a recorded still into `<out>/<stem>.png` with its record; with
//!   `--unfiled-media ROOT` for a recorded download the media repository does not hold yet
//!   ([`asset_baker::sprite_bake::bake_sprite_files`]). Free.
//! - `preview-sprite`: the bake of `bake-sprite` without a record, for review sheets. Free.
//! - `resample-still`: scales a still with the bake's resampler (the real test fixture). Free.
//!
//! # How it fits
//! The request list is the media repository's `prompts/neutral_g3.json` (WP-1); both the Flow
//! route and the API route read it, so a still's prompt is the same whichever made it.
//!
//! # Invariants
//! - `generate-still` checks the prompt, the model's price and the total budget (its whole
//!   `--candidates`) before it reads any credential; `--dry-run` stops there.
//! - Nothing here reads `tmp/` or `.env` itself; credentials are resolved only by the shared
//!   resolver and never printed.

use asset_baker::budget::{check_spend, BudgetConfig, SpendRequest, BUDGET_FILE};
use asset_baker::effects::image_client::{ImageClient, GLOBAL_LOCATION, PIN_ASPECT_RATIO};
use asset_baker::ledger::{new_run_id, Ledger, LedgerHistory};
use asset_baker::neutral_still::{run_still_job, StillJob};
use asset_baker::prompts::{check_prompt, ComposedPrompt, MediaStyle};
use asset_baker::provenance::MediaSource;
use asset_baker::sprite_bake::{
    bake_sprite, bake_sprite_files, encode_sprite_png, resample_area_premultiplied,
    SpriteBakeRequest,
};
use asset_baker::still::{check_still, read_still, StillMeasures};
use asset_baker::still_handin::{check_still_prompt, import_still, StillImport, StillRequests};
use asset_baker::BakerError;
use clap::{Args, Subcommand};
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of a subcommand.
type RunResult = Result<(), Box<dyn Error>>;

/// The image model `generate-still` asks by default: Nano Banana 3, the model of the media
/// repository's Flow keyframes (Amendment 1).
pub const DEFAULT_STILL_MODEL: &str = "gemini-nano-banana-3";

/// The image size `generate-still` asks by default: 2K, as the Flow keyframes.
pub const DEFAULT_STILL_SIZE: &str = "2K";

/// The thinking level `generate-still` asks by default: medium, as the Flow keyframes' log
/// records ("thinking medium").
pub const DEFAULT_THINKING_LEVEL: &str = "MEDIUM";

/// Arguments of `generate-still`.
#[derive(Args, Debug)]
pub struct GenerateStillArgs {
    /// The request list (`prompts/neutral_g3.json` of the media repository).
    #[arg(long)]
    requests: PathBuf,
    /// The still id in the list, e.g. `mineral_field`.
    #[arg(long)]
    id: String,
    /// Candidates to request, one paid request each; the whole number is charged against the
    /// total budget before the run starts.
    #[arg(long)]
    candidates: u32,
    /// The ledger (e.g. `docs/evidence/veo/ledger.jsonl`).
    #[arg(long)]
    ledger: PathBuf,
    /// Directory the candidates are written to as `<id>_c<k>.png` (outside the repository).
    #[arg(long)]
    out_dir: PathBuf,
    /// Image model id; it must have a price in `media/veo_budget.ron`.
    #[arg(long, default_value = DEFAULT_STILL_MODEL)]
    model: String,
    /// Vertex AI location (Nano Banana 3 is served only at `global`).
    #[arg(long, default_value = GLOBAL_LOCATION)]
    location: String,
    /// Requested image size (`1K`, `2K` or `4K`).
    #[arg(long, default_value = DEFAULT_STILL_SIZE)]
    image_size: String,
    /// Thinking level (`LOW`, `MEDIUM` or `HIGH`).
    #[arg(long, default_value = DEFAULT_THINKING_LEVEL)]
    thinking_level: String,
    /// Directory whose `.env` or `tmp/api-key.txt` (or its parent's) holds the key.
    #[arg(long)]
    credentials_dir: Option<PathBuf>,
    /// Print the prompt and check it and the budget, without reading credentials or spending.
    #[arg(long)]
    dry_run: bool,
    /// curl executable (tests point it at a loopback shim).
    #[arg(long, hide = true)]
    curl_path: Option<PathBuf>,
}

/// Arguments of `bake-sprite`.
#[derive(Args, Debug)]
pub struct BakeSpriteArgs {
    /// The media checkout and the commit it holds.
    #[arg(
        long = "media-source",
        value_name = "ROOT=COMMIT",
        required_unless_present = "unfiled_media",
        conflicts_with = "unfiled_media"
    )]
    media_source: Option<String>,
    /// In place of `--media-source`: a folder laid out as the media repository, with recorded
    /// downloads that are not filed there yet. The record then names no commit.
    #[arg(long, value_name = "ROOT")]
    unfiled_media: Option<PathBuf>,
    /// The still, inside the checkout or folder.
    #[arg(long)]
    still: PathBuf,
    /// The `map_entity_visuals.ron` entry the sprite is for.
    #[arg(long)]
    catalog_entry: String,
    /// The sprite's file stem, e.g. `mineral_field`.
    #[arg(long)]
    name: String,
    /// The ledger that recorded the still.
    #[arg(long)]
    ledger: PathBuf,
    /// Output directory (default: `<assets>/textures/map_entities`).
    #[arg(long)]
    out_dir: Option<PathBuf>,
}

/// The neutral-still subcommands.
#[derive(Subcommand, Debug)]
pub enum StillCommand {
    /// Prints a still's P-S1 to P-S5 measures against the limits of `media_style.ron`. Free;
    /// writes nothing.
    CheckStill {
        /// The still (8-bit RGBA PNG).
        #[arg(long)]
        still: PathBuf,
    },
    /// Records a still a Flow run left in a media checkout (`raw/neutral_g3/<id>_c<k>.png` with
    /// its folder's `prompts.json` and `log.md`) as a free external generation.
    ImportStill {
        /// The still, inside the checkout.
        #[arg(long)]
        still: PathBuf,
        /// The media checkout and the commit that holds the still.
        #[arg(long = "media-source", value_name = "ROOT=COMMIT")]
        media_source: String,
        /// Who ran the generator, as the ledger records it.
        #[arg(long)]
        agent: String,
        /// The style generation whose still text ends the prompt (default: the current one).
        #[arg(long)]
        style_version: Option<String>,
        /// The ledger (e.g. `docs/evidence/veo/ledger.jsonl`).
        #[arg(long)]
        ledger: PathBuf,
    },
    /// Generates transparent candidates of one neutral still with the image model. Paid:
    /// refused unless the model is priced and the run fits the total budget.
    GenerateStill(GenerateStillArgs),
    /// Bakes a recorded still into a square billboard sprite with its provenance record.
    BakeSprite(BakeSpriteArgs),
    /// Bakes a still into a sprite exactly as `bake-sprite` does, without a ledger line or a
    /// record, for review sheets (WP-R). Free; writes only `--out`.
    PreviewSprite {
        /// The still (8-bit RGBA PNG).
        #[arg(long)]
        still: PathBuf,
        /// The PNG to write.
        #[arg(long)]
        out: PathBuf,
    },
    /// Scales a still to another size with the sprite bake's resampler (premultiplied area
    /// average in linear light) and prints the source's SHA-256: how the test fixture of a
    /// real keyframe is made. Free; writes only `--out`.
    ResampleStill {
        /// The still (8-bit RGBA PNG).
        #[arg(long)]
        still: PathBuf,
        /// Output width in pixels.
        #[arg(long)]
        width: u32,
        /// Output height in pixels.
        #[arg(long)]
        height: u32,
        /// The PNG to write.
        #[arg(long)]
        out: PathBuf,
    },
}

/// Runs one subcommand.
pub fn run(assets: Option<&Path>, command: StillCommand) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let style = MediaStyle::load(&root)?;
    match command {
        StillCommand::CheckStill { still } => run_check(&style, &still),
        StillCommand::ImportStill {
            still,
            media_source,
            agent,
            style_version,
            ledger,
        } => {
            let media = MediaSource::parse(&media_source)?;
            let generation = style_version.unwrap_or_else(|| style.style.current().id.to_string());
            let request = StillImport {
                media: &media,
                still: &still,
                generation: &generation,
                agent: &agent,
            };
            let (record, measures) =
                import_still(&ledger, &style.style, &style.stills.limits, &request)?;
            println!(
                "Recorded {} at {} as an external still at no cost to the budget.",
                still.display(),
                record.time_utc
            );
            print_measures(&measures);
            Ok(())
        }
        StillCommand::GenerateStill(args) => run_generate(&root, &style, &args),
        StillCommand::PreviewSprite { still, out } => {
            let (_, picture) = read_still(&still)?;
            let measures = check_still(&picture, &style.stills.limits)?;
            let baked = bake_sprite(
                &picture,
                &style.stills.bake,
                style.stills.limits.clear_alpha_max,
            )?;
            std::fs::write(&out, encode_sprite_png(&baked.image)?)?;
            let (x, y, w, h) = baked.trimmed_box;
            println!("Wrote {} (trimmed box {x},{y} {w}x{h}).", out.display());
            print_measures(&measures);
            Ok(())
        }
        StillCommand::ResampleStill {
            still,
            width,
            height,
            out,
        } => {
            let (bytes, picture) = read_still(&still)?;
            let scaled = resample_area_premultiplied(&picture, (width, height))?;
            std::fs::write(&out, encode_sprite_png(&scaled)?)?;
            println!(
                "Wrote {} ({width}x{height}) from {} (SHA-256 {}).",
                out.display(),
                still.display(),
                asset_baker::ledger::sha256_hex(&bytes)
            );
            Ok(())
        }
        StillCommand::BakeSprite(args) => run_bake_sprite(&root, &style, args),
    }
}

/// `bake-sprite`: bakes a recorded still from a media checkout or from unfiled downloads.
fn run_bake_sprite(root: &Path, style: &MediaStyle, args: BakeSpriteArgs) -> RunResult {
    let source = args
        .media_source
        .as_deref()
        .map(MediaSource::parse)
        .transpose()?;
    let unfiled = args
        .unfiled_media
        .as_deref()
        .map(Path::canonicalize)
        .transpose()?;
    let media_root = source
        .as_ref()
        .map(MediaSource::root)
        .or(unfiled.as_deref())
        .ok_or("--media-source or --unfiled-media is required")?;
    let out_dir = args
        .out_dir
        .unwrap_or_else(|| root.join("textures").join("map_entities"));
    let request = SpriteBakeRequest {
        media_root,
        media_commit: source.as_ref().map(MediaSource::commit),
        still: &args.still,
        catalog_entry: &args.catalog_entry,
        name: &args.name,
        ledger: &args.ledger,
        out_dir: &out_dir,
        limits: &style.stills.limits,
        spec: &style.stills.bake,
    };
    let record = bake_sprite_files(&request)?;
    println!(
        "Baked {} (SHA-256 {}) from ledger line {} into {}.",
        record.sprite,
        record.sprite_sha256,
        record.source.ledger_line,
        out_dir.display()
    );
    Ok(())
}

/// Prints the measures of P-S1 to P-S5.
fn print_measures(measures: &StillMeasures) {
    println!(
        "    P-S1 clear {} ppm, opaque {} ppm; P-S2 margin max alpha {}; P-S3 main component {} ppm; P-S4 soft in box {} ppm; P-S5 straight edge {} ppm",
        measures.clear_ppm,
        measures.opaque_ppm,
        measures.margin_max_alpha,
        measures.main_component_ppm,
        measures.soft_in_box_ppm,
        measures.straight_edge_ppm
    );
}

/// `check-still`: prints the measures; fails when a check refuses the still.
fn run_check(style: &MediaStyle, still: &Path) -> RunResult {
    let (_, picture) = read_still(still)?;
    println!(
        "{}: {}x{} RGBA8",
        still.display(),
        picture.width(),
        picture.height()
    );
    print_measures(&asset_baker::still::measure_still(
        &picture,
        &style.stills.limits,
    ));
    check_still(&picture, &style.stills.limits)?;
    println!("check-still: PASS");
    Ok(())
}

/// `generate-still`: checks the prompt and the budget, then runs the paid requests.
fn run_generate(root: &Path, style: &MediaStyle, args: &GenerateStillArgs) -> RunResult {
    let requests = StillRequests::load(&args.requests)?;
    let request = requests
        .requests
        .get(&args.id)
        .ok_or_else(|| BakerError::InvalidArgument {
            reason: format!("'{}' has no request '{}'", args.requests.display(), args.id),
        })?;
    let generation = style.style.current().id;
    check_still_prompt(&style.style, generation, &args.id, &request.prompt)?;
    let composed = ComposedPrompt {
        text: request.prompt.clone(),
        authored: true,
    };
    let issues = check_prompt(style, &composed);
    if !issues.is_empty() {
        let lines: Vec<String> = issues.iter().map(|issue| format!("  {issue}")).collect();
        return Err(format!("the prompt cannot be paid for:\n{}", lines.join("\n")).into());
    }
    println!(
        "==> {} for '{}', style generation {generation} ({} characters):\n    {}",
        args.id,
        request.catalog_entry,
        request.prompt.chars().count(),
        request.prompt
    );
    let budget = BudgetConfig::load(&root.join(BUDGET_FILE))?;
    let price_cents = budget.price_cents(&args.model)?;
    let spent_cents = budget.spent_cents(&LedgerHistory::load(&args.ledger)?)?;
    check_spend(
        &budget,
        SpendRequest {
            needed: args.candidates,
            max_generations: Some(args.candidates),
            spent_cents,
            price_cents,
        },
    )?;
    println!("Budget: {}", budget.spend_line(spent_cents));
    if args.dry_run {
        println!("Dry run: nothing was sent and no credential was read.");
        return Ok(());
    }
    let transport = crate::effect_cli::image_transport(
        &args.model,
        args.credentials_dir.as_deref(),
        args.curl_path.as_deref(),
    )?;
    let client = ImageClient::new(transport, &args.location, &args.image_size)?
        .with_aspect_ratio(PIN_ASPECT_RATIO)?
        .with_transparent_png(&args.thinking_level)?;
    let mut ledger = Ledger::open(&args.ledger, new_run_id())?;
    let job = StillJob {
        id: &args.id,
        request,
        generation,
        candidates: args.candidates,
        out_dir: &args.out_dir,
    };
    let saved = run_still_job(&client, &mut ledger, &job, &style.stills.limits)?;
    let mut refused = 0_usize;
    for still in &saved {
        println!(
            "Candidate {} ({}x{}): {} (SHA-256 {})",
            still.request_id,
            still.size.0,
            still.size.1,
            still.path.display(),
            still.sha256
        );
        match &still.checks {
            Ok(measures) => {
                print_measures(measures);
                println!("    checks: PASS");
            }
            Err(error) => {
                refused += 1;
                println!("    checks: FAIL: {error}");
            }
        }
    }
    if refused > 0 {
        return Err(format!(
            "{refused} of {} candidates failed the still checks (stop rule S-N2 / S-N5)",
            saved.len()
        )
        .into());
    }
    Ok(())
}
