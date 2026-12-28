//! The `verify-media` command (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`,
//! Amendment 7 §A7.5 (2)).
//!
//! # Responsibility
//! Selects the atlases whose provenance records name media or cite their PNG master in the
//! media repository (all, or those `--atlas` names), checks each against
//! `--media-checkouts <DIR>`, where `<DIR>/<commit>/` is a checkout of each pinned commit, and
//! with `--rebake` re-bakes them; for an atlas that cites its master, checks its KTX2 against
//! the master (`encode-gpu --check`) and with `--gpu-exact` re-encodes it byte for byte (plan
//! `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6). Prints one line per atlas and every
//! failure, and fails when any atlas does. `--print` instead prints what the CI job needs to
//! make the checkouts: the repository's URL, the atlas names, or every `<commit> <path>` the
//! records name (clips, plate sets and masters).
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`VerifyMediaArgs`] here, and the work
//! is `asset_baker::media_verify`. The `media-verify` CI job runs it through
//! `tools/media_verify/run`.
//!
//! # Invariants
//! - Every atlas asked for is accounted for: passed, or named with its failures; an atlas
//!   named by `--atlas` that names no media fails the command.
//! - Nothing under `assets/` is written.
//! - Billboard sprites with a record (`textures/map_entities/*.provenance.ron`) are re-baked
//!   from their still and compared byte for byte, whatever `--rebake` says: their bake is
//!   cheap. One whose still is not filed in the media repository is reported as not re-baked.

use asset_baker::clip_review::DEFAULT_FFMPEG_PATH;
use asset_baker::gpu_texture::EncodeOptions;
use asset_baker::media_verify::{
    media_records, referenced_paths, verify_media, AtlasVerdict, GpuCheck, MediaVerifyRequest,
    RebakeCheck,
};
use asset_baker::prompts::MediaStyle;
use asset_baker::provenance::MediaRepository;
use asset_baker::sprite_bake::{sprite_records, verify_sprite, SpriteProvenance};

/// The directory of the billboard sprites under the textures directory.
const SPRITE_DIR: &str = "map_entities";
use clap::{Args, ValueEnum};
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of the command; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// What `--print` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PrintWhat {
    /// The URL of `media/media_repository.ron`.
    Repository,
    /// The names of the selected atlases with media, one per line.
    Atlases,
    /// `<commit> <path>` for every clip, plate set and master the selected atlases (and their
    /// identities' companions) name, sorted.
    Paths,
}

/// Arguments of `verify-media`.
#[derive(Args, Debug)]
pub struct VerifyMediaArgs {
    /// Directory holding a checkout of each pinned media commit as `<DIR>/<commit>/`.
    #[arg(long, required_unless_present = "print")]
    pub media_checkouts: Option<PathBuf>,

    /// Also re-bake each atlas into a temporary directory and require its PNG and manifest to
    /// equal the recorded hashes byte for byte.
    #[arg(long)]
    pub rebake: bool,

    /// For each atlas that cites its master: also re-encode its KTX2 from the master and
    /// require the committed file byte for byte (`encode-gpu --check --exact`).
    #[arg(long)]
    pub gpu_exact: bool,

    /// Only these exact atlas names (repeatable); default: every atlas with media.
    #[arg(long = "atlas")]
    pub atlases: Vec<String>,

    /// Directory of the atlases and their provenance records (default: `<assets>/textures`).
    #[arg(long)]
    pub textures_dir: Option<PathBuf>,

    /// Directory of the bundle's clips, for any slice of a re-baked atlas that names no media
    /// (default: `<assets>/videos`).
    #[arg(long)]
    pub videos_dir: Option<PathBuf>,

    /// Print this and exit, without checking anything.
    #[arg(long, value_enum)]
    pub print: Option<PrintWhat>,
}

/// Prints `what` for `--print`.
fn print(
    what: PrintWhat,
    repository: &MediaRepository,
    records: &[asset_baker::provenance::MediaProvenance],
    sprites: &[(PathBuf, SpriteProvenance)],
    textures_dir: &Path,
) -> RunResult {
    match what {
        PrintWhat::Repository => println!("{}", repository.url),
        PrintWhat::Atlases => {
            for record in records {
                println!("{}", record.name);
            }
        }
        PrintWhat::Paths => {
            for (commit, path) in referenced_paths(records, textures_dir)? {
                println!("{commit} {path}");
            }
            for (_, record) in sprites {
                if let Some(commit) = &record.source.media.commit {
                    println!("{commit} {}", record.source.media.path);
                }
            }
        }
    }
    Ok(())
}

/// Prints each atlas verdict and each billboard sprite's re-bake check, and returns the names that
/// failed.
fn report_verdicts(
    verdicts: &[AtlasVerdict],
    sprites: &[(PathBuf, SpriteProvenance)],
    checkouts: &Path,
    gpu_exact: bool,
) -> Vec<String> {
    let mut failed = Vec::new();
    for verdict in verdicts {
        if verdict.failures.is_empty() {
            let master = verdict.master.as_ref().map_or_else(String::new, |m| {
                format!(
                    "; master {} at {} verified with its KTX2{}",
                    m.path,
                    m.commit,
                    if gpu_exact {
                        ", re-encoded byte for byte"
                    } else {
                        ""
                    }
                )
            });
            println!(
                "    {}: {} slice(s) with media verified{}{master}",
                verdict.name,
                verdict.slices,
                if verdict.rebaked {
                    "; re-baked byte for byte"
                } else {
                    ""
                }
            );
        } else {
            println!("    {}: FAILED", verdict.name);
            for failure in &verdict.failures {
                println!("        {failure}");
            }
            failed.push(verdict.name.clone());
        }
    }
    for (path, record) in sprites {
        let failures = verify_sprite(path, record, checkouts);
        if failures.is_empty() && record.source.media.commit.is_none() {
            println!(
                "    {}: committed sprite verified; NOT re-baked, because its still is not filed in the media repository as {} yet",
                record.sprite, record.source.media.path
            );
        } else if failures.is_empty() {
            println!("    {}: sprite re-baked byte for byte", record.sprite);
        } else {
            println!("    {}: FAILED", record.sprite);
            for failure in &failures {
                println!("        {failure}");
            }
            failed.push(record.sprite.clone());
        }
    }
    failed
}

/// `verify-media`: see the module docs.
pub(crate) fn run(assets: Option<&Path>, args: &VerifyMediaArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let repository = MediaRepository::load(&root)?;
    let textures_dir = args
        .textures_dir
        .clone()
        .unwrap_or_else(|| root.join("textures"));
    let records = media_records(&textures_dir, &args.atlases)?;
    // Billboard sprites (plan 2026-12-16-neutral-images-with-alpha, T-6) are checked unless
    // `--atlas` selects atlases.
    let sprites = if args.atlases.is_empty() {
        sprite_records(&textures_dir.join(SPRITE_DIR))?
    } else {
        Vec::new()
    };
    if let Some(what) = args.print {
        return print(what, &repository, &records, &sprites, &textures_dir);
    }
    let checkouts = args
        .media_checkouts
        .as_deref()
        .ok_or("--media-checkouts is required")?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let videos_dir = args
        .videos_dir
        .clone()
        .unwrap_or_else(|| root.join("videos"));
    println!(
        "==> {} atlas(es) with media in '{}' (media repository {}); checking against '{}'{}{}.",
        records.len(),
        textures_dir.display(),
        repository.url,
        checkouts.display(),
        if args.rebake { ", with re-bake" } else { "" },
        if args.gpu_exact {
            ", with the exact GPU re-encode"
        } else {
            ""
        }
    );
    let threads = std::thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN);
    let verdicts = verify_media(
        &records,
        &MediaVerifyRequest {
            textures_dir: &textures_dir,
            checkouts,
            ffmpeg: Path::new(DEFAULT_FFMPEG_PATH),
            rebake: args.rebake.then_some(RebakeCheck {
                style: &style,
                videos_dir: &videos_dir,
            }),
            gpu: Some(GpuCheck {
                policy: &style.gpu_format,
                options: EncodeOptions::of_budget(&style.frame_budget, threads),
                exact: args.gpu_exact,
            }),
        },
    )?;
    let failed = report_verdicts(&verdicts, &sprites, checkouts, args.gpu_exact);
    println!(
        "==> verify-media: {} atlas(es) with media, {} passed, {} failed.",
        verdicts.len(),
        verdicts.len() - failed.len(),
        failed.len()
    );
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("verify-media failed for {failed:?}").into())
    }
}
