//! The `encode-gpu` command: writes and checks the KTX2 GPU textures of flipbook atlases (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2, WP1, and Amendment 1: D-7′ and the
//! per-identity RGBA8 fallback).
//!
//! # Responsibility
//! `encode-gpu --unit <atlas> | --all` encodes the KTX2 of every atlas of each identity asked
//! for, BC7 or (when any atlas of the identity misses D-7′) RGBA8; `--check` instead checks
//! every file against its master and manifest and measures BC7 files against D-7′, and
//! `--exact` also re-encodes and compares bytes. In either mode `--report` writes the
//! measurements as a table (the worst place and margin of each D-7′ bar, D-7's numbers for
//! continuity), `--sheet` the mip-0 comparison sheet and `--play-sheet` the play-scale sheet
//! with animations (`gpu_sheet`).
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`EncodeGpuArgs`] here. The bakes call
//! [`write_gpu_texture`] after writing a PNG.
//!
//! # Invariants
//! - Every atlas asked for is accounted for: written, or checked and passed, or named in the
//!   error that ends the command; a check never stops at the first failure.

use crate::gpu_sheet::{write_play_sheet, write_sheet};
use asset_baker::frame_budget::AtlasFrameBudget;
use asset_baker::gpu_texture::ktx2_file::Supercompression;
use asset_baker::gpu_texture::perceptual::D7_PRIME_BARS;
use asset_baker::gpu_texture::{
    atlas_names, check_atlas, encode_atlas_bytes_match, encode_identity, identity_of, CheckReport,
    EncodeOptions, EncodeOutcome, GpuTextureError, SUPERCOMPRESSION,
};
use clap::Args;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// Result of the command; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// Arguments of `encode-gpu`.
#[derive(Args, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent command-line switches, each read by a different step"
)]
pub struct EncodeGpuArgs {
    /// Only these atlases (repeatable), e.g. `rhino_beetle` or `rhino_beetle.damaged`.
    #[arg(long = "unit", conflicts_with = "all", required_unless_present = "all")]
    pub units: Vec<String>,

    /// Every atlas of the directory (every `<atlas>.flipbook.ron`).
    #[arg(long)]
    pub all: bool,

    /// Check the files instead of writing them: digest, layers, size, levels, keys, the format
    /// rule, and D-7′'s visual bars against the PNG master.
    #[arg(long)]
    pub check: bool,

    /// With `--check`: also re-encode and compare bytes.
    #[arg(long, requires = "check")]
    pub exact: bool,

    /// Directory of the atlases (default: `<assets>/textures`).
    #[arg(long)]
    pub dir: Option<PathBuf>,

    /// Worker threads of the encoder (default: the machine's available parallelism).
    #[arg(long)]
    pub jobs: Option<NonZeroUsize>,

    /// Levels stored without supercompression instead of the default Zstandard (for
    /// measurements; shipped files use the default).
    #[arg(long)]
    pub uncompressed: bool,

    /// Write the per-atlas measurements as a Markdown table here.
    #[arg(long)]
    pub report: Option<PathBuf>,

    /// Write the mip-0 comparison sheet (`sheet.png`, `sheet.md`) into this directory.
    #[arg(long)]
    pub sheet: Option<PathBuf>,

    /// Write the play-scale sheet and animations (Amendment 1 §A1.5) into this directory.
    #[arg(long)]
    pub play_sheet: Option<PathBuf>,

    /// The seed of the sheet's draw of identities.
    #[arg(long, default_value_t = 237)]
    pub seed: u64,
}

/// The encode options from the arguments and `media_style.ron`'s frame budget.
fn options(args: &EncodeGpuArgs, budget: &AtlasFrameBudget) -> EncodeOptions {
    let threads = args
        .jobs
        .unwrap_or_else(|| std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));
    EncodeOptions {
        threads,
        supercompression: if args.uncompressed {
            Supercompression::None
        } else {
            SUPERCOMPRESSION
        },
        trim_margin_mip: budget.trim_margin_mip,
    }
}

/// The encode options a bake uses: the default supercompression, every core, the style's
/// trim margin.
pub(crate) fn bake_options(budget: &AtlasFrameBudget) -> EncodeOptions {
    EncodeOptions {
        threads: std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
        supercompression: SUPERCOMPRESSION,
        trim_margin_mip: budget.trim_margin_mip,
    }
}

/// Writes the KTX2 of `atlas`'s identity after a bake wrote `<dir>/<atlas>.png`, and says so.
///
/// # Errors
/// The encoder's error.
pub(crate) fn write_gpu_texture(dir: &Path, atlas: &str, budget: &AtlasFrameBudget) -> RunResult {
    for outcome in encode_identity(dir, atlas, bake_options(budget))? {
        println!("    GPU texture: {}", outcome_line(&outcome));
    }
    Ok(())
}

/// `bytes` in MiB with one decimal, for display.
#[expect(
    clippy::cast_precision_loss,
    reason = "display only; file sizes are far below 2^52 bytes"
)]
fn mib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_048_576.0)
}

/// The share of `level_bytes` that supercompression saved, in per cent with one decimal.
fn saved_percent(file_bytes: u64, level_bytes: u64) -> String {
    let saved_permille = 1000
        - (file_bytes * 1000)
            .checked_div(level_bytes)
            .unwrap_or(1000)
            .min(1000);
    format!("{}.{}", saved_permille / 10, saved_permille % 10)
}

/// One line about a written file.
fn outcome_line(outcome: &EncodeOutcome) -> String {
    let worst = D7_PRIME_BARS.worst(&outcome.perceptual);
    format!(
        "{} ({}{}; D-7′ worst {} {:.3}, {} {:.3}, {} {:.3}; {} layers, {} MiB on disk, {} MiB on the GPU, content {} = {} per mille)",
        outcome.path.display(),
        outcome.format,
        outcome
            .fallback
            .as_ref()
            .map_or_else(String::new, |f| format!(", fallback {f}")),
        worst.p1.0,
        worst.p1.1,
        worst.p2.0,
        worst.p2.1,
        worst.p3.0,
        worst.p3.1,
        outcome.layers,
        mib(outcome.file_bytes),
        mib(outcome.level_bytes),
        outcome.trim,
        outcome.trim.area_permille(outcome.frame_size),
    )
}

/// The atlases asked for, grouped by identity (each identity once, in first-asked order).
fn identities(atlases: &[String]) -> Vec<String> {
    let mut seen = Vec::<String>::new();
    for atlas in atlases {
        let identity = identity_of(atlas);
        if !seen.iter().any(|s| identity_of(s) == identity) {
            seen.push(atlas.clone());
        }
    }
    seen
}

/// An encode outcome as a report row.
fn encode_row(outcome: &EncodeOutcome) -> CheckReport {
    CheckReport {
        format: outcome.format,
        fallback: outcome.fallback.clone(),
        d7: Some(outcome.d7),
        perceptual: Some(outcome.perceptual.clone()),
    }
}

/// `encode-gpu`: see the module docs.
pub(crate) fn run(assets: Option<&Path>, args: &EncodeGpuArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let style = asset_baker::prompts::MediaStyle::load(&root)?;
    let dir = args.dir.clone().unwrap_or_else(|| root.join("textures"));
    let atlases = if args.all {
        atlas_names(&dir)?
    } else {
        args.units.clone()
    };
    if args.check {
        return run_check(&root, &dir, &atlases, args);
    }
    let options = options(args, &style.frame_budget);
    let (mut file_bytes, mut level_bytes) = (0_u64, 0_u64);
    let mut rows = BTreeMap::new();
    for atlas in identities(&atlases) {
        for outcome in encode_identity(&dir, &atlas, options)? {
            println!("==> {}: {}", outcome.atlas, outcome_line(&outcome));
            file_bytes += outcome.file_bytes;
            level_bytes += outcome.level_bytes;
            rows.insert(outcome.atlas.clone(), encode_row(&outcome));
        }
    }
    let fallbacks = rows.values().filter(|r| r.fallback.is_some()).count();
    println!(
        "==> Encoded {} atlas(es), {fallbacks} as RGBA8 fallbacks: {} MiB on disk, {} MiB of levels ({} % saved by supercompression).",
        rows.len(),
        mib(file_bytes),
        mib(level_bytes),
        saved_percent(file_bytes, level_bytes)
    );
    write_outputs(&root, &dir, &rows, args)
}

/// Writes what `--report`, `--sheet` and `--play-sheet` ask for.
fn write_outputs(
    root: &Path,
    dir: &Path,
    rows: &BTreeMap<String, CheckReport>,
    args: &EncodeGpuArgs,
) -> RunResult {
    if let Some(path) = &args.report {
        std::fs::write(path, report_table(rows))?;
        println!("==> Wrote the measurements to {}", path.display());
    }
    if let Some(sheet) = &args.sheet {
        write_sheet(root, dir, sheet, (rows, args.seed))?;
    }
    if let Some(sheet) = &args.play_sheet {
        let threads = args
            .jobs
            .unwrap_or_else(|| std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));
        write_play_sheet(root, dir, sheet, (rows, args.seed, threads))?;
    }
    Ok(())
}

/// `encode-gpu --check`: checks every atlas, then writes the report and the sheets.
fn run_check(root: &Path, dir: &Path, atlases: &[String], args: &EncodeGpuArgs) -> RunResult {
    let style = asset_baker::prompts::MediaStyle::load(root)?;
    let mut rows = BTreeMap::new();
    let mut failures = Vec::new();
    for atlas in atlases {
        match check_atlas(dir, atlas, Some(&D7_PRIME_BARS)) {
            Ok(outcome) => {
                if let Some(report) = outcome.report {
                    println!("==> {atlas}: {}", report_text(&report));
                    rows.insert(atlas.clone(), report);
                }
            }
            Err(error) => {
                // A missed bar is still a measurement: the table and sheets show it too.
                if let GpuTextureError::Bars { report, .. } = &error {
                    rows.insert(
                        atlas.clone(),
                        CheckReport {
                            format: asset_baker::gpu_texture::ktx2_file::TextureFormat::Bc7Srgb,
                            fallback: None,
                            d7: None,
                            perceptual: Some((**report).clone()),
                        },
                    );
                }
                println!("==> {atlas}: FAILED: {error}");
                failures.push(format!("{atlas}: {error}"));
            }
        }
        if args.exact && !encode_atlas_bytes_match(dir, atlas, options(args, &style.frame_budget))?
        {
            println!("==> {atlas}: FAILED: a fresh encode differs from the file");
            failures.push(format!("{atlas}: a fresh encode differs from the file"));
        }
    }
    write_outputs(root, dir, &rows, args)?;
    if failures.is_empty() {
        println!("==> {} atlas(es) pass.", atlases.len());
        Ok(())
    } else {
        Err(format!(
            "{} atlas(es) failed:\n{}",
            failures.len(),
            failures.join("\n")
        )
        .into())
    }
}

/// The format and worst D-7′ places of one checked atlas.
fn report_text(report: &CheckReport) -> String {
    match &report.perceptual {
        Some(perceptual) => {
            let worst = D7_PRIME_BARS.worst(perceptual);
            format!(
                "{}, D-7′ worst {} {:.3} (margin {:.3}), {} {:.3} (margin {:.3}), {} {:.3} (margin {:.3})",
                report.format,
                worst.p1.0, worst.p1.1, worst.p1.2,
                worst.p2.0, worst.p2.1, worst.p2.2,
                worst.p3.0, worst.p3.1, worst.p3.2,
            )
        }
        None => format!(
            "{}, the master's chain exactly (fallback {})",
            report.format,
            report.fallback.as_deref().unwrap_or("-")
        ),
    }
}

/// The measurements as a Markdown table, one row per atlas, sorted by name: format, fallback,
/// the worst place, value and margin of each D-7′ bar, and D-7's numbers for continuity.
fn report_table(rows: &BTreeMap<String, CheckReport>) -> String {
    let mut out = String::from(
        "| Atlas | Format | Fallback | P1 worst | P1 ΔE₀₀ | P1 margin | P2 worst | P2 ΔE₀₀ | P2 margin | P3 worst | P3 test | P3 margin | D-7 colour (dB) | D-7 alpha (dB) | D-7 max alpha error |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (atlas, r) in rows {
        let bars = r.perceptual.as_ref().map_or_else(
            || "- | - | - | - | - | - | - | - | -".to_string(),
            |p| {
                let w = D7_PRIME_BARS.worst(p);
                format!(
                    "{} | {:.3} | {:.3} | {} | {:.3} | {:.3} | {} | {:.3} | {:.3}",
                    w.p1.0, w.p1.1, w.p1.2, w.p2.0, w.p2.1, w.p2.2, w.p3.0, w.p3.1, w.p3.2
                )
            },
        );
        let d7 = r.d7.map_or_else(
            || "- | - | -".to_string(),
            |d| {
                format!(
                    "{:.2} | {:.2} | {}",
                    d.colour_psnr_db, d.alpha_psnr_db, d.max_alpha_error
                )
            },
        );
        let _ = writeln!(
            out,
            "| {atlas} | {} | {} | {bars} | {d7} |",
            r.format,
            r.fallback.as_deref().unwrap_or("-")
        );
    }
    out
}
