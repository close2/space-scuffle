//! The `encode-gpu` command: writes and checks the KTX2 GPU textures of flipbook atlases (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2, WP1; Amendment 1; Amendment 2 §A2.3:
//! BC7 everywhere except the identities the owner names, D-7 and D-7′ reported only, and the
//! owner's sheet as the acceptance).
//!
//! # Responsibility
//! `encode-gpu --unit <atlas> | --all` encodes the KTX2 of every atlas of each identity asked
//! for, BC7 or (when `media_style.ron`'s `gpu_format.rgba8` names the identity) RGBA8;
//! `--check` instead checks every file against its master, manifest and that list, and
//! `--exact` also re-encodes and compares bytes. In either mode `--report` writes the
//! measurements as information (the worst place and margin of each D-7′ bar, D-7's numbers,
//! and every frame's change ranked), `--sheet` the mip-0 comparison sheet, `--play-sheet` the
//! play-scale sheet and `--owner-sheet` the owner's acceptance sheet (`gpu_sheet`).
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`EncodeGpuArgs`] here. The bakes call
//! [`write_gpu_texture`] after writing a PNG.
//!
//! # Invariants
//! - Every atlas asked for is accounted for: written, or checked and passed, or named in the
//!   error that ends the command; a check never stops at the first failure.
//! - Nothing fails on D-7 or D-7′; an `--all` run refuses an owner list naming no atlas.

use crate::gpu_sheet::{write_owner_sheet, write_play_sheet, write_sheet, SheetInputs};
use asset_baker::frame_budget::AtlasFrameBudget;
use asset_baker::gpu_texture::ktx2_file::Supercompression;
use asset_baker::gpu_texture::perceptual::{most_changed, D7_PRIME_BARS};
use asset_baker::gpu_texture::{
    atlas_names, check_atlas, encode_atlas_bytes_match, encode_identity, identity_of, CheckReport,
    EncodeOptions, EncodeOutcome, GpuFormatPolicy,
};
use asset_baker::masters::{store_master, AtlasStore};
use asset_baker::prompts::MediaStyle;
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

    /// Check the files instead of writing them: digest, layers, size, levels, keys and the
    /// format rule against the PNG master and the owner's list; with `--report` or a sheet,
    /// also decode and measure them (information).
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

    /// Write the owner's acceptance sheet (Amendment 2 §A2.3: 8 seeded identities and the 8
    /// most-changed frames, with animations) into this directory.
    #[arg(long)]
    pub owner_sheet: Option<PathBuf>,

    /// The seed of the sheets' draw of identities.
    #[arg(long, default_value_t = 237)]
    pub seed: u64,
}

/// The worker threads asked for, or the machine's available parallelism.
fn threads(args: &EncodeGpuArgs) -> NonZeroUsize {
    args.jobs
        .unwrap_or_else(|| std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN))
}

/// The encode options from the arguments and `media_style.ron`'s frame budget.
fn options(args: &EncodeGpuArgs, budget: &AtlasFrameBudget) -> EncodeOptions {
    let mut options = EncodeOptions::of_budget(budget, threads(args));
    if args.uncompressed {
        options.supercompression = Supercompression::None;
    }
    options
}

/// The encode options a bake uses: the default supercompression, every core, the style's
/// trim margin and layer cap.
pub(crate) fn bake_options(budget: &AtlasFrameBudget) -> EncodeOptions {
    EncodeOptions::of_budget(
        budget,
        std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
    )
}

/// Writes the KTX2 of `atlas`'s identity after a bake wrote `<dir>/<atlas>.png`, in the format
/// `style`'s `gpu_format` asks for, and says so. Given a media checkout (`--media-checkout`,
/// plan Amendment 2 §A2.6), the identity's other masters are read from it where they are no
/// longer in `dir`, and the new PNG then moves into its `masters/textures/`; `masters pin`
/// cites it once the media repository is pushed.
///
/// # Errors
/// The encoder's error, or a master that cannot be moved.
pub(crate) fn write_gpu_texture(
    dir: &Path,
    atlas: &str,
    style: &MediaStyle,
    media: Option<&Path>,
) -> RunResult {
    let options = bake_options(&style.frame_budget);
    let store = AtlasStore::with_checkout(dir, media);
    for outcome in encode_identity(store, atlas, options, &style.gpu_format)? {
        println!("    GPU texture: {}", outcome_line(&outcome));
    }
    if let Some(checkout) = media {
        let master = store_master(dir, checkout, atlas)?;
        println!(
            "    PNG master: moved to {} (commit and push the media repository, then `masters pin --commit <sha>`)",
            master.display()
        );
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
        "{} ({}{}; D-7′ worst (information) {} {:.3}, {} {:.3}, {} {:.3}; {} layers, {} MiB on disk, {} MiB on the GPU, content {} = {} per mille)",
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

/// Refuses an owner list that names an atlas the directory does not hold (an `--all` run sees
/// every atlas, so a stale name would otherwise go unnoticed).
fn check_policy_names(policy: &GpuFormatPolicy, atlases: &[String]) -> RunResult {
    let unknown: Vec<&String> = policy
        .rgba8
        .iter()
        .filter(|name| !atlases.contains(name))
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(format!("gpu_format.rgba8 names atlases that do not exist: {unknown:?}").into())
    }
}

/// `encode-gpu`: see the module docs.
pub(crate) fn run(assets: Option<&Path>, media: Option<&Path>, args: &EncodeGpuArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let style = MediaStyle::load(&root)?;
    let dir = args.dir.clone().unwrap_or_else(|| root.join("textures"));
    let store = AtlasStore::with_checkout(&dir, media);
    let atlases = if args.all {
        let all = atlas_names(&dir)?;
        check_policy_names(&style.gpu_format, &all)?;
        all
    } else {
        args.units.clone()
    };
    if args.check {
        return run_check(&root, store, &atlases, (args, &style));
    }
    let options = options(args, &style.frame_budget);
    let (mut file_bytes, mut level_bytes) = (0_u64, 0_u64);
    let mut rows = BTreeMap::new();
    for atlas in identities(&atlases) {
        for outcome in encode_identity(store, &atlas, options, &style.gpu_format)? {
            println!("==> {}: {}", outcome.atlas, outcome_line(&outcome));
            file_bytes += outcome.file_bytes;
            level_bytes += outcome.level_bytes;
            rows.insert(outcome.atlas.clone(), encode_row(&outcome));
        }
    }
    let fallbacks = rows.values().filter(|r| r.fallback.is_some()).count();
    println!(
        "==> Encoded {} atlas(es), {fallbacks} as RGBA8 (named by the owner): {} MiB on disk, {} MiB of levels ({} % saved by supercompression).",
        rows.len(),
        mib(file_bytes),
        mib(level_bytes),
        saved_percent(file_bytes, level_bytes)
    );
    write_outputs(&root, store, &rows, (args, &style.gpu_format))
}

/// Writes what `--report`, `--sheet`, `--play-sheet` and `--owner-sheet` ask for.
fn write_outputs(
    root: &Path,
    store: AtlasStore<'_>,
    rows: &BTreeMap<String, CheckReport>,
    (args, policy): (&EncodeGpuArgs, &GpuFormatPolicy),
) -> RunResult {
    if let Some(path) = &args.report {
        std::fs::write(path, report_table(rows) + &frame_ranking(rows))?;
        println!("==> Wrote the measurements to {}", path.display());
    }
    let inputs = SheetInputs {
        root,
        store,
        reports: rows,
        seed: args.seed,
        threads: threads(args),
        policy,
    };
    if let Some(sheet) = &args.sheet {
        write_sheet(&inputs, sheet)?;
    }
    if let Some(sheet) = &args.play_sheet {
        write_play_sheet(&inputs, sheet)?;
    }
    if let Some(sheet) = &args.owner_sheet {
        write_owner_sheet(&inputs, sheet)?;
    }
    Ok(())
}

/// Whether the arguments want measurements (a report or a sheet).
fn wants_measurements(args: &EncodeGpuArgs) -> bool {
    args.report.is_some()
        || args.sheet.is_some()
        || args.play_sheet.is_some()
        || args.owner_sheet.is_some()
}

/// `encode-gpu --check`: checks every atlas, then writes the report and the sheets.
fn run_check(
    root: &Path,
    store: AtlasStore<'_>,
    atlases: &[String],
    (args, style): (&EncodeGpuArgs, &MediaStyle),
) -> RunResult {
    let policy = &style.gpu_format;
    let measure = wants_measurements(args);
    let mut rows = BTreeMap::new();
    let mut failures = Vec::new();
    for atlas in atlases {
        match check_atlas(store, atlas, policy, measure) {
            Ok(outcome) => {
                if let Some(report) = outcome.report {
                    println!("==> {atlas}: {}", report_text(&report));
                    rows.insert(atlas.clone(), report);
                }
            }
            Err(error) => {
                println!("==> {atlas}: FAILED: {error}");
                failures.push(format!("{atlas}: {error}"));
            }
        }
        if args.exact
            && !encode_atlas_bytes_match(store, atlas, options(args, &style.frame_budget), policy)?
        {
            println!("==> {atlas}: FAILED: a fresh encode differs from the file");
            failures.push(format!("{atlas}: a fresh encode differs from the file"));
        }
    }
    write_outputs(root, store, &rows, (args, policy))?;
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

/// The format and worst D-7′ places (information) of one checked atlas.
fn report_text(report: &CheckReport) -> String {
    match &report.perceptual {
        Some(perceptual) => {
            let worst = D7_PRIME_BARS.worst(perceptual);
            format!(
                "{}, D-7′ worst (information) {} {:.3} (margin {:.3}), {} {:.3} (margin {:.3}), {} {:.3} (margin {:.3})",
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
/// the worst place, value and margin to the retired bar of each D-7′ measure, and D-7's
/// numbers. All of it is information (Amendment 2 §A2.3).
fn report_table(rows: &BTreeMap<String, CheckReport>) -> String {
    let mut out = String::from(
        "# Measurements (information only: D-7 and D-7′ are no longer bars, plan Amendment 2 §A2.3)\n\nMargins are to the retired bars; a negative margin is where the old bar would have missed.\n\n| Atlas | Format | Fallback | P1 worst | P1 ΔE₀₀ | P1 margin | P2 worst | P2 ΔE₀₀ | P2 margin | P3 worst | P3 test | P3 margin | D-7 colour (dB) | D-7 alpha (dB) | D-7 max alpha error |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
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
        // Writing to a String cannot fail.
        let _ = writeln!(
            out,
            "| {atlas} | {} | {} | {bars} | {d7} |",
            r.format,
            r.fallback.as_deref().unwrap_or("-")
        );
    }
    out
}

/// Every measured frame ranked by its change (§A2.3: the 99th percentile of ΔE₀₀ over its mip-0
/// footprint over mid grey), descending, ties by atlas then frame; the rows marked "sheet"
/// are the owner's sheet's most-changed rows (one per atlas).
fn frame_ranking(rows: &BTreeMap<String, CheckReport>) -> String {
    let changes: Vec<(&str, &[_])> = rows
        .iter()
        .filter_map(|(atlas, r)| {
            r.perceptual
                .as_ref()
                .map(|p| (atlas.as_str(), p.changes.as_slice()))
        })
        .collect();
    let chosen = most_changed(changes.iter().copied(), crate::gpu_sheet::MOST_CHANGED_ROWS);
    let mut all: Vec<(&str, usize, f64)> = changes
        .iter()
        .flat_map(|(atlas, frames)| frames.iter().map(|c| (*atlas, c.frame, c.p99)))
        .collect();
    all.sort_by(|a, b| {
        b.2.total_cmp(&a.2)
            .then_with(|| a.0.cmp(b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    let mut out = String::from(
        "\n## Every frame by change (99th percentile of ΔE₀₀, mip 0, over mid grey)\n\n| Rank | Atlas | Frame | p99 ΔE₀₀ | Sheet |\n|---|---|---|---|---|\n",
    );
    for (rank, (atlas, frame, p99)) in all.iter().enumerate() {
        let on_sheet = chosen
            .iter()
            .any(|c| c.atlas == *atlas && c.change.frame == *frame);
        // Writing to a String cannot fail.
        let _ = writeln!(
            out,
            "| {} | {atlas} | {frame} | {p99:.3} | {} |",
            rank + 1,
            if on_sheet { "sheet" } else { "" }
        );
    }
    out
}
