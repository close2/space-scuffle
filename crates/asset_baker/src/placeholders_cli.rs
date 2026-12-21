//! The `placeholders install | check` commands (plan
//! `docs/plans/2026-12-15-swarm-playable.md`, D-4; owner answer Q0223 (b)).
//!
//! # Responsibility
//! - `placeholders install [--slug S]…` audits the bundle against the ledger, then installs
//!   every listed interim placeholder (or the named ones) as a byte copy of its verified donor
//!   through [`asset_baker::placeholders::install`], printing one line per entry.
//! - `placeholders check` writes nothing: it audits the bundle and fails unless every installed
//!   placeholder is graded `InterimPlaceholder` and every listed one is installed
//!   ([`asset_baker::media_audit::MediaAuditReport::placeholder_problems`]).
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`PlaceholdersCommand`] here. Both
//! commands audit with the same inputs as `audit-media --strict`, so a donor is used only when
//! the strict audit would call it `Verified`.
//!
//! # Invariants
//! - `install` writes nothing when any selected entry fails a check.
//! - Neither command runs FFmpeg or reads `assets/videos/` beyond the audit's hash checks.

use asset_baker::ledger;
use asset_baker::media_audit::{audit_media, AuditInputs};
use asset_baker::placeholders::{
    companion_problems, install, PlaceholderList, PLACEHOLDER_LIST_FILE,
};
use asset_baker::prompts::MediaStyle;
use asset_baker::provenance::{self, MediaRepository, RequiredSet};
use clap::{Args, Subcommand};
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of a command; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// The interim placeholder commands.
#[derive(Subcommand, Debug)]
pub enum PlaceholdersCommand {
    /// Installs the listed placeholders (or the `--slug` ones) as byte copies of their verified
    /// donors, with format-5 provenance records; writes nothing if any entry fails a check.
    Install(InstallArgs),
    /// Fails unless every installed placeholder audits `InterimPlaceholder` and every listed
    /// one is installed; writes nothing.
    Check(CheckArgs),
}

/// Arguments of `placeholders install`.
#[derive(Args, Debug)]
pub struct InstallArgs {
    /// Only these exact slugs of the list (repeatable); default: every entry.
    #[arg(long = "slug")]
    pub slugs: Vec<String>,
    /// The media ledger the donors' clips are verified against (e.g.
    /// `docs/evidence/veo/ledger.jsonl`).
    #[arg(long)]
    pub ledger: PathBuf,
}

/// Arguments of `placeholders check`.
#[derive(Args, Debug)]
pub struct CheckArgs {
    /// The media ledger the donors' clips are verified against.
    #[arg(long)]
    pub ledger: PathBuf,
}

/// Runs one placeholder command against the bundle at `assets` (or the searched one).
///
/// # Errors
/// Any failure to load the bundle, a refused entry, or a placeholder problem.
pub fn run(assets: Option<&Path>, command: PlaceholdersCommand) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalogs = asset_baker::load_catalogs(&root)?;
    let catalog = &catalogs.units;
    let required = RequiredSet::load(&root.join(provenance::REQUIRED_SET_FILE), catalog)?;
    let list = PlaceholderList::load(&root.join(PLACEHOLDER_LIST_FILE), catalog, &required)?;
    let ledger_path = match &command {
        PlaceholdersCommand::Install(args) => &args.ledger,
        PlaceholdersCommand::Check(args) => &args.ledger,
    };
    let records = ledger::read_ledger_numbered(ledger_path)?;
    let style = MediaStyle::load(&root)?;
    let media_repository = if root.join(provenance::MEDIA_REPOSITORY_FILE).is_file() {
        Some(MediaRepository::load(&root)?)
    } else {
        None
    };
    let inputs = AuditInputs {
        required: &required,
        ledger: Some(&records),
        styles: Some(&style.style),
        plates: Some(&style.plates),
        routes: Some(&style.routes),
        media_repository: media_repository.as_ref(),
        placeholders: Some(&list),
    };
    match command {
        PlaceholdersCommand::Install(args) => {
            let installed = install(&root, catalog, &list, &inputs, &args.slugs)?;
            for entry in &installed {
                let what = if entry.changed {
                    "installed"
                } else {
                    "unchanged"
                };
                println!("{} <- {} ({what})", entry.slug, entry.donor);
            }
            println!(
                "==> {} interim placeholder(s) ({}). Run `placeholders check` next.",
                installed.len(),
                list.authorities()
            );
            Ok(())
        }
        PlaceholdersCommand::Check(_) => {
            let report = audit_media(&root, catalog, &inputs);
            let mut problems = report.placeholder_problems(Some(&list));
            problems.extend(companion_problems(&root, &list));
            let count = report.interim_placeholders().count();
            let retained = report
                .mode_entries
                .iter()
                .filter(|entry| entry.placeholder_authority.is_some())
                .count();
            if problems.is_empty() {
                println!(
                    "==> {count} interim placeholder(s) and {retained} retained mode atlas(es) \
                     ({}), every listed one installed.",
                    list.authorities()
                );
                Ok(())
            } else {
                for problem in &problems {
                    println!("{problem}");
                }
                Err(format!("{} placeholder problem(s)", problems.len()).into())
            }
        }
    }
}
