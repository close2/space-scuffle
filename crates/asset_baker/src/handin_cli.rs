//! Subcommands for clips and start pictures handed in by an outside generator (guide
//! `docs/media/README.md`; request documents `docs/media/veo-video-requests*.md`).
//!
//! # Responsibility
//! Parses and runs `import-handin <dir>` (checks one attempt of a hand-in folder and records
//! it in the ledger, [`asset_baker::handin::import_handin`]), `import-handin --media <checkout>
//! --clip <stem>` (hand-in v2: checks one clip of a media checkout and records it,
//! [`asset_baker::handin_media::import_media_clip`]), `install-pin` (copies a recorded start
//! picture into the keyframes directory, [`asset_baker::handin_pin::install_pin`]) and
//! `record-external-spend` (records the paid starts an outside driver made on this project's
//! billing from its spend log, [`asset_baker::external_spend::record_external_spend`]).
//!
//! # How it fits
//! All are free and offline: they read local files, run ffprobe and FFmpeg, and append to the
//! ledger. A recorded v1 clip then goes through the existing `review`, `install-clip` and
//! `bake-unit-videos`; a v2 clip stays in the media checkout and is baked from there.
//! `audit-media --strict --ledger <ledger>` verifies either.
//!
//! # Invariants
//! - The catalog, the media style and the request settings are read at run time.
//! - No credential is read and no network request is made.
//! - `install-pin --from-ledger` installs only a picture whose bytes the ledger recorded for
//!   the identity (plan `docs/plans/2026-12-03-swarm-media.md` A1.4).

use asset_baker::budget::{BudgetConfig, BUDGET_FILE};
use asset_baker::clip_review::DEFAULT_FFMPEG_PATH;
use asset_baker::external_spend::{record_external_spend, ExternalSpendRequest};
use asset_baker::ffmpeg_importer::DEFAULT_FFPROBE_PATH;
use asset_baker::handin::{import_handin, HandinContext, HandinImport, HandinKind};
use asset_baker::handin_media::{import_media_clip, MediaClipRequest, MediaHandinContext};
use asset_baker::handin_pin::{install_pin, PinRequests};
use asset_baker::ledger::{new_run_id, read_ledger, Ledger, LedgerHistory};
use asset_baker::manifest::SliceKey;
use asset_baker::unit_pin::{install_pin_from_ledger, PinInstall};
use asset_baker::veo_client::{VeoRequestSettings, VEO_REQUEST_FILE};
use asset_baker::veo_plan::state_slug;
use asset_baker::MediaStyle;
use clap::Subcommand;
use std::error::Error;
use std::path::{Path, PathBuf};

type RunResult = Result<(), Box<dyn Error>>;

/// The hand-in subcommands.
#[derive(Subcommand, Debug)]
pub enum HandinCommand {
    /// Checks one attempt of an outside generator's hand-in folder (`<slug>/<state>/` or
    /// `<slug>/pin/` with its `handin.json`), or with `--media` one clip of a checkout of the
    /// media repository (hand-in v2), and records it in the ledger as a free external
    /// generation. Free and offline.
    ImportHandin {
        /// The hand-in folder, e.g. `docs/media/veo-handin/colossus_mech/walk`.
        #[arg(required_unless_present = "media", conflicts_with = "media")]
        dir: Option<PathBuf>,
        /// Hand-in v2: the root of a checkout of the media repository, e.g.
        /// `~/scratch/media-pipeline`; the clip is read from `raw/videos_<generation>/`.
        #[arg(long, requires_all = ["clip", "agent"])]
        media: Option<PathBuf>,
        /// Hand-in v2: the clip's file stem, e.g. `abomination_vault_construct`, or a mode
        /// clip's `<slug>-<mode>_<slice>` (slice `enter`, `idle`, `walk`, `attack`, `cast` or
        /// `leave`).
        #[arg(long, requires = "media")]
        clip: Option<String>,
        /// Hand-in v2: who ran the generator, as the ledger records it.
        #[arg(long, requires = "media")]
        agent: Option<String>,
        /// Hand-in v2: the style generation the clip was made on (default: the current one).
        #[arg(long, requires = "media")]
        style_version: Option<String>,
        /// The ledger (e.g. `docs/evidence/veo/ledger.jsonl`).
        #[arg(long)]
        ledger: PathBuf,
        /// The attempt to import (`operation_stem` of a clip, `attempt_id` of a pin); default:
        /// the one marked `proposed`, else the one marked `best_effort`.
        #[arg(long)]
        attempt: Option<String>,
        /// Request list whose pin entries give the image prompts an image-model pin is checked
        /// against (e.g. `docs/media/veo-video-requests-batch-2.json`).
        #[arg(long)]
        requests: Option<PathBuf>,
        /// Directory of installed pins (default: `<assets>/ai_keyframes`).
        #[arg(long)]
        keyframes_dir: Option<PathBuf>,
    },
    /// Installs a start picture as `<keyframes>/<slug>_idle.png`: a hand-in's that
    /// `import-handin` recorded (`--pin`), or one that `generate-pin` downloaded
    /// (`--from-ledger <request>`), whose original is kept under `--originals-dir` and whose
    /// installation is recorded in the ledger.
    InstallPin {
        /// Exact catalog slug.
        #[arg(short, long)]
        unit: String,
        /// The recorded picture (the hand-in's `<slug>_idle.png`).
        #[arg(
            long,
            required_unless_present = "from_ledger",
            conflicts_with = "from_ledger"
        )]
        pin: Option<PathBuf>,
        /// The `generate-pin` request (`<run>/<n>`, as it printed) whose picture becomes the
        /// pin: untouched if it is a 1280x720 PNG, else scaled to cover and centre-cropped.
        #[arg(long)]
        from_ledger: Option<String>,
        /// Where a `--from-ledger` picture's original is kept as evidence.
        #[arg(long, default_value = "docs/evidence/veo/pins")]
        originals_dir: PathBuf,
        /// The ledger that recorded it.
        #[arg(long)]
        ledger: PathBuf,
        /// Directory of installed pins (default: `<assets>/ai_keyframes`).
        #[arg(long)]
        keyframes_dir: Option<PathBuf>,
        /// Replace an installed pin.
        #[arg(long)]
        replace: bool,
    },
    /// Records in the ledger the paid generations that a tool outside this pipeline started on
    /// this project's billing, read from that tool's spend log (one `external_paid_start` line
    /// per start the ledger does not yet hold), so that the total budget counts them. Prints the
    /// budget's spend before and after. Free and offline.
    RecordExternalSpend {
        /// The root of the checkout the spend log is in, e.g. `~/scratch/media-pipeline`.
        #[arg(long)]
        media: PathBuf,
        /// The spend log, relative to the checkout, e.g. `raw/videos_g3/api_spend.md`.
        #[arg(long)]
        spend_log: PathBuf,
        /// The outside tool that sent the requests, as the ledger records it.
        #[arg(long)]
        driver: String,
        /// Who ran it, as the ledger records it.
        #[arg(long)]
        agent: String,
        /// The ledger (e.g. `docs/evidence/veo/ledger.jsonl`).
        #[arg(long)]
        ledger: PathBuf,
    },
}

/// Runs one hand-in subcommand.
pub fn run(assets: Option<&Path>, command: HandinCommand) -> RunResult {
    match command {
        HandinCommand::ImportHandin {
            dir,
            media,
            clip,
            agent,
            style_version,
            ledger,
            attempt,
            requests,
            keyframes_dir,
        } => match (dir, media, clip, agent) {
            (Some(dir), None, None, None) => run_import(
                assets,
                &dir,
                &ledger,
                attempt.as_deref(),
                (requests.as_deref(), keyframes_dir),
            ),
            (None, Some(checkout), Some(clip), Some(agent)) => {
                let request = MediaClipRequest {
                    checkout: &checkout,
                    clip: &clip,
                    style_version: style_version.as_deref(),
                    agent: &agent,
                };
                run_import_media(assets, &ledger, &request)
            }
            _ => Err(
                "import-handin needs a hand-in folder, or --media with --clip and --agent".into(),
            ),
        },
        HandinCommand::InstallPin {
            unit,
            pin,
            from_ledger,
            originals_dir,
            ledger,
            keyframes_dir,
            replace,
        } => {
            let root = asset_baker::resolve_assets_root(assets)?;
            let catalog = asset_baker::load_catalogs(&root)?.units;
            let keyframes = keyframes_dir.unwrap_or_else(|| root.join("ai_keyframes"));
            let records = read_ledger(&ledger)?;
            match (pin, from_ledger) {
                (Some(pin), None) => {
                    let target =
                        install_pin(&catalog, &records, &keyframes, (&unit, &pin), replace)?;
                    println!("Installed {}", target.display());
                    Ok(())
                }
                (None, Some(request_id)) => {
                    let install = PinInstall {
                        request_id: &request_id,
                        slug: &unit,
                        keyframes_dir: &keyframes,
                        originals_dir: &originals_dir,
                        replace,
                    };
                    install_generated_pin(&catalog, &records, &ledger, &install)
                }
                _ => Err("install-pin needs exactly one of --pin and --from-ledger".into()),
            }
        }
        HandinCommand::RecordExternalSpend {
            media,
            spend_log,
            driver,
            agent,
            ledger,
        } => {
            let request = ExternalSpendRequest {
                checkout: &media,
                spend_log: &spend_log,
                driver: &driver,
                agent: &agent,
            };
            run_record_external_spend(assets, &ledger, &request)
        }
    }
}

/// `record-external-spend`: records an outside driver's paid starts and prints the spend.
fn run_record_external_spend(
    assets: Option<&Path>,
    ledger_path: &Path,
    request: &ExternalSpendRequest<'_>,
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let budget = BudgetConfig::load(&root.join(BUDGET_FILE))?;
    let records = read_ledger(ledger_path)?;
    let before = budget.spent_cents(&LedgerHistory::from_records(&records))?;
    println!("Budget before: {}.", budget.spend_line(before));
    let mut ledger = Ledger::open(ledger_path, new_run_id())?;
    let report = record_external_spend(&budget, &records, &mut ledger, request)?;
    let after = budget.spent_cents(&LedgerHistory::load(ledger_path)?)?;
    println!(
        "Recorded {} of the {} paid starts in {} (SHA-256 {}), {} cents; {} were already recorded.",
        report.recorded,
        report.starts_in_log,
        request.spend_log.display(),
        report.spend_log_sha256,
        report.recorded_cents,
        report.already_recorded
    );
    println!("Budget after: {}.", budget.spend_line(after));
    Ok(())
}

/// `install-pin --from-ledger`: installs a `generate-pin` picture and records it.
fn install_generated_pin(
    catalog: &sim_core::UnitCatalog,
    records: &[asset_baker::ledger::LedgerRecord],
    ledger_path: &Path,
    install: &PinInstall<'_>,
) -> RunResult {
    let mut ledger = Ledger::open(ledger_path, new_run_id())?;
    let installed = install_pin_from_ledger(catalog, records, &mut ledger, install)?;
    println!(
        "Installed {} (SHA-256 {}); original kept as {}; {}.",
        installed.path.display(),
        installed.sha256,
        installed.original_path.display(),
        installed
            .transform
            .as_deref()
            .unwrap_or("the picture untouched")
    );
    Ok(())
}

/// `import-handin`.
fn run_import(
    assets: Option<&Path>,
    dir: &Path,
    ledger_path: &Path,
    attempt: Option<&str>,
    (requests, keyframes_dir): (Option<&Path>, Option<PathBuf>),
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let request = VeoRequestSettings::load(&root.join(VEO_REQUEST_FILE))?;
    let pin_requests = requests.map(PinRequests::load).transpose()?;
    let keyframes = keyframes_dir.unwrap_or_else(|| root.join("ai_keyframes"));
    let context = HandinContext {
        catalog: &catalog,
        style: &style,
        request: &request,
        keyframes_dir: &keyframes,
        ffprobe: Path::new(DEFAULT_FFPROBE_PATH),
        ffmpeg: Path::new(DEFAULT_FFMPEG_PATH),
        pin_requests: pin_requests.as_ref(),
    };
    let records = read_ledger(ledger_path)?;
    let mut ledger = Ledger::open(ledger_path, new_run_id())?;
    let imported = import_handin(&context, &records, &mut ledger, dir, attempt)?;
    report_import(&imported);
    Ok(())
}

/// `import-handin --media`: hand-in v2 of one clip of a media checkout.
fn run_import_media(
    assets: Option<&Path>,
    ledger_path: &Path,
    request: &MediaClipRequest<'_>,
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let settings = VeoRequestSettings::load(&root.join(VEO_REQUEST_FILE))?;
    let context = MediaHandinContext {
        catalog: &catalog,
        style: &style,
        request: &settings,
        ffprobe: Path::new(DEFAULT_FFPROBE_PATH),
    };
    let records = read_ledger(ledger_path)?;
    let mut ledger = Ledger::open(ledger_path, new_run_id())?;
    let imported = import_media_clip(&context, &records, &mut ledger, request)?;
    let what = match imported.kind {
        HandinKind::Clip(state) => format!("{} {}", imported.slug, state_slug(state)),
        HandinKind::Damaged(state) => {
            format!("{} {}", imported.slug, SliceKey::Damaged(state).stem())
        }
        HandinKind::ModeClip(slot) => format!("{} mode {slot}", imported.attempt_id),
        HandinKind::Pin => format!("{} pin", imported.slug),
    };
    println!(
        "Recorded {what} clip {} (SHA-256 {}) from the media checkout as an external generation at no cost to the budget.",
        imported.path.display(),
        imported.sha256
    );
    println!("It stays in the checkout: bake it from there with --ledger (no install-clip).");
    Ok(())
}

/// Prints what a v1 import recorded and what to do next.
fn report_import(imported: &HandinImport) {
    let what = match imported.kind {
        HandinKind::Clip(state) => format!("{} {} clip", imported.slug, state_slug(state)),
        HandinKind::Damaged(state) => {
            format!("{} {} clip", imported.slug, SliceKey::Damaged(state).stem())
        }
        HandinKind::ModeClip(slot) => format!("{} {slot} clip", imported.attempt_id),
        HandinKind::Pin => format!("{} start picture", imported.slug),
    };
    println!(
        "Recorded {what} {} (attempt {}, SHA-256 {}) as an external generation at no cost to the budget.",
        imported.path.display(),
        imported.attempt_id,
        imported.sha256
    );
    if let Some(reason) = &imported.prompt_variant {
        println!("PROMPT VARIANT: {reason}");
    }
    match imported.kind {
        HandinKind::Clip(_) | HandinKind::Damaged(_) | HandinKind::ModeClip(_) => {
            println!("Review it (asset_baker review) before installing it.");
        }
        HandinKind::Pin => println!("Review it before installing it (asset_baker install-pin)."),
    }
}
