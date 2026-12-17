//! The `encode-gpu` command: writes and checks the KTX2 GPU textures of flipbook atlases (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2 and D-7, WP1).
//!
//! # Responsibility
//! `encode-gpu --unit <atlas> | --all` encodes `<atlas>.ktx2` beside each PNG master;
//! `--check` instead checks every file against its master and manifest and measures it
//! against D-7's bars, `--exact` also re-encodes and compares bytes, `--report` writes the
//! measurements as a table, and `--sheet` writes the owner's comparison sheet (PNG frame beside
//! decoded BC7 frame for a seeded draw of identities per faction and the worst four by PSNR).
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`EncodeGpuArgs`] here. The bakes call
//! [`write_gpu_texture`] after writing a PNG.
//!
//! # Invariants
//! - Every atlas asked for is accounted for: written, or checked and passed, or named in the
//!   error that ends the command; a check never stops at the first failure.

use asset_baker::frame_budget::AtlasFrameBudget;
use asset_baker::gpu_texture::bars::{VisualReport, D7_BARS};
use asset_baker::gpu_texture::ktx2_file::Supercompression;
use asset_baker::gpu_texture::{
    atlas_names, check_atlas, encode_atlas, encode_atlas_bytes_match, frame_pair, EncodeOptions,
    EncodeOutcome, GpuTextureError, SUPERCOMPRESSION,
};
use clap::Args;
use image::RgbaImage;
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

    /// Check the files instead of writing them: digest, layers, size, levels, keys, and D-7's
    /// visual bars against the PNG master.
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

    /// With `--check`: write the per-atlas measurements as a Markdown table here.
    #[arg(long, requires = "check")]
    pub report: Option<PathBuf>,

    /// With `--check`: write the owner's comparison sheet (`sheet.png`, `sheet.md`) into this
    /// directory.
    #[arg(long, requires = "check")]
    pub sheet: Option<PathBuf>,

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

/// Writes `<dir>/<atlas>.ktx2` after a bake wrote `<dir>/<atlas>.png`, and says so.
///
/// # Errors
/// The encoder's error.
pub(crate) fn write_gpu_texture(dir: &Path, atlas: &str, budget: &AtlasFrameBudget) -> RunResult {
    let outcome = encode_atlas(dir, atlas, bake_options(budget))?;
    println!("    GPU texture: {}", outcome_line(&outcome));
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
    format!(
        "{} ({} layers, {} MiB on disk, {} MiB on the GPU, content {} = {} per mille)",
        outcome.path.display(),
        outcome.layers,
        mib(outcome.file_bytes),
        mib(outcome.level_bytes),
        outcome.trim,
        outcome.trim.area_permille(outcome.frame_size),
    )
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
    for atlas in &atlases {
        let outcome = encode_atlas(&dir, atlas, options)?;
        println!("==> {atlas}: {}", outcome_line(&outcome));
        file_bytes += outcome.file_bytes;
        level_bytes += outcome.level_bytes;
    }
    println!(
        "==> Encoded {} atlas(es): {} MiB on disk, {} MiB of levels ({} % saved by supercompression).",
        atlases.len(),
        mib(file_bytes),
        mib(level_bytes),
        saved_percent(file_bytes, level_bytes)
    );
    Ok(())
}

/// `encode-gpu --check`: checks every atlas, then writes the report and the sheet.
fn run_check(root: &Path, dir: &Path, atlases: &[String], args: &EncodeGpuArgs) -> RunResult {
    let style = asset_baker::prompts::MediaStyle::load(root)?;
    let mut reports = BTreeMap::new();
    let mut failures = Vec::new();
    for atlas in atlases {
        match check_atlas(dir, atlas, Some(&D7_BARS)) {
            Ok(outcome) => {
                if let Some(report) = outcome.report {
                    println!("==> {atlas}: {}", report_text(&report));
                    reports.insert(atlas.clone(), report);
                }
            }
            Err(error) => {
                // A missed bar is still a measurement: the table and sheet show it too.
                if let GpuTextureError::Bars { report, .. } = &error {
                    reports.insert(atlas.clone(), *report);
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
    if let Some(path) = &args.report {
        std::fs::write(path, report_table(&reports))?;
        println!("==> Wrote the measurements to {}", path.display());
    }
    if let Some(sheet) = &args.sheet {
        write_sheet(root, dir, sheet, (&reports, args.seed))?;
    }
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

/// The three measures and the worst frame of one atlas.
fn report_text(report: &VisualReport) -> String {
    format!(
        "colour {:.2} dB, alpha {:.2} dB, max alpha error {}, worst frame {} at {:.2} dB",
        report.colour_psnr_db,
        report.alpha_psnr_db,
        report.max_alpha_error,
        report.worst_frame_colour.1,
        report.worst_frame_colour.0
    )
}

/// The measurements as a Markdown table, one row per atlas, sorted by name.
fn report_table(reports: &BTreeMap<String, VisualReport>) -> String {
    let mut out = String::from(
        "| Atlas | Colour PSNR (dB) | Alpha PSNR (dB) | Max alpha error | Worst frame | Its colour PSNR (dB) | D-7 |\n|---|---|---|---|---|---|---|\n",
    );
    for (atlas, r) in reports {
        let verdict = if D7_BARS.misses(r).is_empty() {
            "pass"
        } else {
            "miss"
        };
        let _ = writeln!(
            out,
            "| {atlas} | {:.2} | {:.2} | {} | {} | {:.2} | {verdict} |",
            r.colour_psnr_db,
            r.alpha_psnr_db,
            r.max_alpha_error,
            r.worst_frame_colour.1,
            r.worst_frame_colour.0
        );
    }
    out
}

/// The sheet's identities: per faction the two atlases first by the seeded digest of their
/// slug, then the four lowest colour PSNRs not already drawn.
fn sheet_atlases(
    root: &Path,
    reports: &BTreeMap<String, VisualReport>,
    seed: u64,
) -> Result<Vec<String>, Box<dyn Error>> {
    let catalog = asset_baker::load_catalogs(root)?.units;
    let mut by_faction: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for archetype in catalog.archetypes() {
        if reports.contains_key(&archetype.slug) {
            let key = blake3::hash(format!("{seed}:{}", archetype.slug).as_bytes())
                .to_hex()
                .to_string();
            by_faction
                .entry(archetype.faction.to_string())
                .or_default()
                .push((key, archetype.slug.clone()));
        }
    }
    let mut chosen: Vec<String> = Vec::new();
    for slugs in by_faction.values_mut() {
        slugs.sort();
        chosen.extend(slugs.iter().take(2).map(|(_, slug)| slug.clone()));
    }
    let mut worst: Vec<(&String, f64)> = reports
        .iter()
        .map(|(atlas, r)| (atlas, r.colour_psnr_db))
        .collect();
    worst.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (atlas, _) in worst {
        if chosen.len() >= 2 * by_faction.len() + 4 {
            break;
        }
        if !chosen.contains(atlas) {
            chosen.push(atlas.clone());
        }
    }
    Ok(chosen)
}

/// A frame drawn over a checkerboard, so its alpha shows.
fn over_checker(frame: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(frame.width(), frame.height(), |x, y| {
        let back: u16 = if (x / 16 + y / 16) % 2 == 0 { 96 } else { 160 };
        let texel = frame.get_pixel(x, y);
        let a = u16::from(texel[3]);
        let mix = |c: u8| {
            u8::try_from((u16::from(c) * a + back * (255 - a) + 127) / 255).unwrap_or(u8::MAX)
        };
        image::Rgba([mix(texel[0]), mix(texel[1]), mix(texel[2]), 255])
    })
}

/// Writes `sheet.png` (per row: PNG frame, decoded BC7 frame, each over a checkerboard; the
/// middle frame of the atlas) and `sheet.md` (what each row is) into `out`.
fn write_sheet(
    root: &Path,
    dir: &Path,
    out: &Path,
    (reports, seed): (&BTreeMap<String, VisualReport>, u64),
) -> RunResult {
    let atlases = sheet_atlases(root, reports, seed)?;
    std::fs::create_dir_all(out)?;
    let mut rows = Vec::new();
    let mut index = String::from(
        "# BC7 comparison sheet\n\nLeft: the PNG master's frame; right: the same frame decoded from the KTX2 (BC7 sRGB, mip 0). Both over a checkerboard.\n\n| Row | Atlas | Frame | Colour PSNR (dB) | Alpha PSNR (dB) | Max alpha error |\n|---|---|---|---|---|---|\n",
    );
    for (row, atlas) in atlases.iter().enumerate() {
        let (master, decoded, frame) = frame_pair(dir, atlas, None)?;
        let r = reports.get(atlas).copied();
        let _ = writeln!(
            index,
            "| {row} | {atlas} | {frame} | {} | {} | {} |",
            r.map_or("-".into(), |r| format!("{:.2}", r.colour_psnr_db)),
            r.map_or("-".into(), |r| format!("{:.2}", r.alpha_psnr_db)),
            r.map_or("-".into(), |r| r.max_alpha_error.to_string())
        );
        rows.push((over_checker(&master), over_checker(&decoded)));
    }
    let side = rows.first().map_or(1, |(m, _)| m.width());
    let mut sheet = RgbaImage::new(
        side * 2,
        side * u32::try_from(rows.len()).unwrap_or(0).max(1),
    );
    for (i, (master, decoded)) in rows.iter().enumerate() {
        let y = i64::from(side) * i64::try_from(i).unwrap_or(i64::MAX);
        image::imageops::replace(&mut sheet, master, 0, y);
        image::imageops::replace(&mut sheet, decoded, i64::from(side), y);
    }
    sheet.save(out.join("sheet.png"))?;
    std::fs::write(out.join("sheet.md"), index)?;
    println!(
        "==> Wrote the comparison sheet of {} atlases to {}",
        rows.len(),
        out.display()
    );
    Ok(())
}
