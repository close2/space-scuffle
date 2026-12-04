//! The key-backdrop subcommands of the `asset_baker` binary (plan
//! `docs/plans/2026-12-03-swarm-media.md`, Amendment 1, A1.4): `key-check` and `generate-pin`.
//!
//! # Responsibility
//! - `key-check --clip <mp4> | --still <png>` prints the matte's own border figures of a clip or
//!   a still (R-1's distance, R-2's p99, a clip's largest per-frame drift) against the limits of
//!   `media_style.ron`, with PASS or FAIL ([`asset_baker::key_check`]). Free; writes nothing.
//! - `generate-pin --unit <slug> --max-images <n> --seed <n>` asks the image model for `n` 16:9
//!   start pictures of the identity on the current style generation
//!   ([`asset_baker::unit_pin::run_pin_job`]), at the `global` location unless `--location`
//!   names another. Paid.
//!
//! # How it fits
//! `install-pin --from-ledger <request>` (`handin_cli`) makes the accepted picture the
//! identity's pin; every clip then starts and ends on it.
//!
//! # Invariants
//! - `generate-pin` checks the prompt, the model's price and the total budget (its whole
//!   `--max-images`) before it reads any credential; `--dry-run` stops there.
//! - Nothing here reads `tmp/` or `.env` itself; credentials are resolved only by the shared
//!   resolver and never printed.

use asset_baker::budget::{check_spend, BudgetConfig, SpendRequest, BUDGET_FILE};
use asset_baker::clip_review::DEFAULT_FFMPEG_PATH;
use asset_baker::effects::image_client::{
    ImageClient, DEFAULT_IMAGE_SIZE, GLOBAL_LOCATION, PIN_ASPECT_RATIO,
};
use asset_baker::key_check::{key_check, KeySubject};
use asset_baker::ledger::{new_run_id, Ledger, LedgerHistory};
use asset_baker::prompts::{build_pin_prompt, check_prompt, MediaStyle};
use asset_baker::unit_pin::{run_pin_job, PinJob};
use asset_baker::veo_plan::published_states;
use asset_baker::BakerError;
use clap::{Args, Subcommand};
use sim_types::enums::AnimState;
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of a subcommand.
type RunResult = Result<(), Box<dyn Error>>;

/// The image model `generate-pin` asks by default (priced in `media/veo_budget.ron`; Q0078).
pub const DEFAULT_PIN_MODEL: &str = "gemini-nano-banana-2.1";

/// What `key-check` measures: exactly one of a clip or a still.
#[derive(Args, Debug)]
#[group(required = true, multiple = false)]
pub struct KeySubjectArgs {
    /// A clip (`.mp4`); every frame is measured.
    #[arg(long)]
    clip: Option<PathBuf>,
    /// A still picture (PNG or JPEG), such as a start picture.
    #[arg(long)]
    still: Option<PathBuf>,
}

/// Arguments of `generate-pin`.
#[derive(Args, Debug)]
pub struct GeneratePinArgs {
    /// Exact catalog slug.
    #[arg(short, long)]
    unit: String,
    /// Pictures to request, one paid request each; the whole number is charged against the
    /// total budget before the run starts.
    #[arg(long)]
    max_images: u32,
    /// Sample seed of the first picture; picture `k` (from 0) sends `seed + k`.
    #[arg(long)]
    seed: u32,
    /// The ledger (e.g. `docs/evidence/veo/ledger.jsonl`).
    #[arg(long)]
    ledger: PathBuf,
    /// Directory the pictures are written to, `<slug>/<request>.pin.<ext>` (outside the
    /// repository, e.g. `~/scratch/swarm-media/pins`).
    #[arg(long)]
    out_dir: PathBuf,
    /// Image model id; it must have a price in `media/veo_budget.ron`.
    #[arg(long, default_value = DEFAULT_PIN_MODEL)]
    model: String,
    /// Vertex AI location: `global` (the default, where the image model is served for this
    /// project) or `us-central1` (plan `2026-12-03-swarm-media.md`, Amendment 2, A2.2: a request
    /// there was answered 404 and is still recorded as paid).
    #[arg(long, default_value = GLOBAL_LOCATION)]
    location: String,
    /// Requested image size (`1K`, `2K` or `4K`).
    #[arg(long, default_value = DEFAULT_IMAGE_SIZE)]
    image_size: String,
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

/// The key-backdrop subcommands.
#[derive(Subcommand, Debug)]
pub enum PinCommand {
    /// Measures how far a clip's or a still's backdrop is from the matte's key (R-1, R-2), with
    /// the matte's own code and the limits of `media_style.ron`. Free; writes nothing.
    KeyCheck {
        #[command(flatten)]
        subject: KeySubjectArgs,
    },
    /// Generates 16:9 start pictures of one identity with the image model on the current style
    /// generation. Paid: refused unless the model is priced and the run fits the total budget.
    GeneratePin(GeneratePinArgs),
}

/// Runs one subcommand.
pub fn run(assets: Option<&Path>, command: PinCommand) -> RunResult {
    match command {
        PinCommand::KeyCheck { subject } => run_key_check(assets, &subject),
        PinCommand::GeneratePin(args) => run_generate_pin(assets, &args),
    }
}

/// `key-check`: prints the report; fails when any figure is beyond its limit.
fn run_key_check(assets: Option<&Path>, subject: &KeySubjectArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let style = MediaStyle::load(&root)?;
    let subject = match (&subject.clip, &subject.still) {
        (Some(clip), _) => KeySubject::Clip(clip),
        (None, Some(still)) => KeySubject::Still(still),
        (None, None) => {
            return Err(BakerError::InvalidArgument {
                reason: "key-check needs --clip or --still".to_string(),
            }
            .into())
        }
    };
    let report = key_check(Path::new(DEFAULT_FFMPEG_PATH), subject, &style.matte)?;
    println!("{}", report.render());
    if report.passes() {
        println!("key-check: PASS");
        Ok(())
    } else {
        Err("key-check: the backdrop is beyond a limit (FAIL above)".into())
    }
}

/// `generate-pin`: prompt, price and budget checks, then the requests.
fn run_generate_pin(assets: Option<&Path>, args: &GeneratePinArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    published_states(&catalog, &args.unit, Some(&[AnimState::Idle]))?;
    let prompt = build_pin_prompt(&catalog, &style, &args.unit)?;
    let generation = style.style.current();
    println!(
        "==> {} start picture, style generation {} ({} characters):\n    {}",
        args.unit,
        generation.id,
        prompt.text.chars().count(),
        prompt.text
    );
    let issues = check_prompt(&style, &prompt);
    if !issues.is_empty() {
        let lines: Vec<String> = issues.iter().map(|issue| format!("  {issue}")).collect();
        return Err(format!("the prompt cannot be paid for:\n{}", lines.join("\n")).into());
    }
    let budget = BudgetConfig::load(&root.join(BUDGET_FILE))?;
    let price_cents = budget.price_cents(&args.model)?;
    let spent_cents = budget.spent_cents(&LedgerHistory::load(&args.ledger)?)?;
    check_spend(
        &budget,
        SpendRequest {
            needed: args.max_images,
            max_generations: Some(args.max_images),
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
        .with_aspect_ratio(PIN_ASPECT_RATIO)?;
    let mut ledger = Ledger::open(&args.ledger, new_run_id())?;
    let job = PinJob {
        slug: &args.unit,
        prompt: &prompt,
        style_version: generation.id,
        first_seed: args.seed,
        images: args.max_images,
        out_dir: &args.out_dir,
    };
    for saved in run_pin_job(&client, &mut ledger, &job)? {
        println!(
            "Picture {} (seed {}, {}x{}): {} (SHA-256 {})",
            saved.request_id,
            saved.seed,
            saved.size.0,
            saved.size.1,
            saved.path.display(),
            saved.sha256
        );
    }
    println!(
        "Judge each with `asset_baker key-check --still <file>` and by eye (bar P) before `asset_baker install-pin --unit {} --from-ledger <request> --ledger <ledger>`.",
        args.unit
    );
    Ok(())
}
