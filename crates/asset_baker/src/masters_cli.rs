//! The `masters` commands (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, Amendment 2
//! §A2.6 and §A2.10 step 4).
//!
//! # Responsibility
//! `masters pin --commit <sha>` cites, in each provenance record of the textures directory,
//! the PNG master that the media checkout (`--media-checkout`, default `$SPACE_SCUFFLE_MEDIA`)
//! holds with the recorded `atlas_sha256`: every record without a citation, or exactly the
//! records `--atlas` names. The owner runs it after pushing the media repository and before
//! committing the game repository.
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`MastersCommand`] here, and the work is
//! `asset_baker::masters::pin_masters`.
//!
//! # Invariants
//! - All or nothing: a record whose master is missing or differs refuses the whole command,
//!   and nothing is written.
//! - The baker never runs git: the checkout is taken to hold `--commit`; `verify-media`
//!   proves each citation against the media repository.

use asset_baker::masters::{pin_masters, PinOutcome};
use clap::Subcommand;
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of the command; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// The `masters` subcommands.
#[derive(Subcommand, Debug)]
pub enum MastersCommand {
    /// Cites each record's PNG master at a pushed media repository commit.
    Pin {
        /// The media repository commit the checkout holds (40 lowercase hex digits), pushed to
        /// its `main`.
        #[arg(long)]
        commit: String,

        /// Only these exact atlas names (repeatable), re-citing them if already cited;
        /// default: every record without a citation.
        #[arg(long = "atlas")]
        atlases: Vec<String>,

        /// Directory of the records (default: `<assets>/textures`).
        #[arg(long)]
        textures_dir: Option<PathBuf>,
    },
}

/// `masters`: see the module docs.
pub(crate) fn run(
    assets: Option<&Path>,
    media: Option<&Path>,
    command: &MastersCommand,
) -> RunResult {
    match command {
        MastersCommand::Pin {
            commit,
            atlases,
            textures_dir,
        } => {
            let root = asset_baker::resolve_assets_root(assets)?;
            let textures = textures_dir
                .clone()
                .unwrap_or_else(|| root.join("textures"));
            let checkout = media.ok_or_else(|| {
                format!(
                    "masters pin needs --media-checkout <dir> (or ${}) at commit {commit}",
                    asset_baker::masters::MEDIA_CHECKOUT_ENV
                )
            })?;
            let outcomes = pin_masters(&textures, checkout, commit, atlases)?;
            let mut pinned = 0_usize;
            for outcome in &outcomes {
                match outcome {
                    PinOutcome::Pinned { atlas, master } => {
                        pinned += 1;
                        println!("    {atlas}: master {} at {}", master.path, master.commit);
                    }
                    PinOutcome::PlaceholderRefreshed { atlas, donor } => println!(
                        "    {atlas}: interim placeholder; donor '{donor}''s record hash refreshed"
                    ),
                }
            }
            println!(
                "==> masters pin: {pinned} record(s) cite their master at {commit} in '{}'.",
                textures.display()
            );
            Ok(())
        }
    }
}
