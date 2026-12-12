//! The baker's commands for pre-matted alpha plates (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-3 and D-4).
//!
//! # Responsibility
//! - `decode-frames` writes a clip's canonical decode, every frame at the clip's own size, as
//!   8-bit RGB PNGs and prints the raw stream's SHA-256: the one decoder of record, whose
//!   pixels a matting tool mattes and the bake unmixes.
//! - `plates verify` loads a plate set against its clip and runs P-1 to P-7 exactly as the bake
//!   does, printing every figure; with `--strict` it also checks P-8 against
//!   `media_style.ron`'s accepted tools. It writes nothing.
//!
//! # How it fits
//! The matting tool (`tools/matting/`) calls `decode-frames` for its input and `plates verify`
//! for its round-trip test; the owner and the evidence use `plates verify --report-only` to
//! measure a set of clips before limits are chosen (S-P4).
//!
//! # Invariants
//! - No command here runs Python or a model; the plates are files.

use asset_baker::canonical_decode::decode_native;
use asset_baker::clip_review::DEFAULT_FFMPEG_PATH;
use asset_baker::plates::checks::{CheckFailure, CoreHole, FrameRegion, PlatesChecks};
use asset_baker::plates::measure_plates;
use asset_baker::prompts::MediaStyle;
use clap::{Args, Subcommand};
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of a command; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// Arguments of `decode-frames`.
#[derive(Args, Debug)]
pub struct DecodeFramesArgs {
    /// The clip (8-bit 4:2:0 H.264 at a constant rate).
    #[arg(long)]
    pub clip: PathBuf,
    /// Directory to write `000000.png`, `000001.png`, ... into; created if missing.
    #[arg(long)]
    pub out: PathBuf,
}

/// The `plates` subcommands.
#[derive(Subcommand, Debug)]
pub enum PlatesCommand {
    /// Checks a plate set against its clip (P-1 to P-7; P-8 with `--strict`) and prints the
    /// figures of every check.
    Verify {
        /// The committed clip the plates were matted from.
        #[arg(long)]
        clip: PathBuf,
        /// The plate-set directory (named by its plate-set id).
        #[arg(long)]
        plates: PathBuf,
        /// Print the figures without judging them against the limits (for measurements).
        #[arg(long)]
        report_only: bool,
        /// Also require the tool and alpha source to be accepted (P-8).
        #[arg(long)]
        strict: bool,
    },
}

/// `decode-frames`: see the module docs.
pub(crate) fn run_decode_frames(args: &DecodeFramesArgs) -> RunResult {
    std::fs::create_dir_all(&args.out)
        .map_err(|error| format!("cannot create '{}': {error}", args.out.display()))?;
    let mut failure: Option<String> = None;
    let mut size = (0_u32, 0_u32);
    let probe =
        asset_baker::canonical_decode::probe_stream(Path::new(DEFAULT_FFMPEG_PATH), &args.clip)?;
    size.0 = probe.width;
    size.1 = probe.height;
    let decode = decode_native(
        Path::new(DEFAULT_FFMPEG_PATH),
        &args.clip,
        &mut |index, rgb| {
            if failure.is_some() {
                return;
            }
            let path = args.out.join(format!("{index:06}.png"));
            let saved = image::RgbImage::from_raw(size.0, size.1, rgb.to_vec())
                .ok_or_else(|| format!("frame {index} has {} bytes", rgb.len()))
                .and_then(|frame| frame.save(&path).map_err(|error| error.to_string()));
            if let Err(error) = saved {
                failure = Some(format!("'{}': {error}", path.display()));
            }
        },
    )?;
    if let Some(error) = failure {
        return Err(error.into());
    }
    println!(
        "Wrote {} frames of {}x{} to '{}'.",
        decode.info.frames,
        decode.info.width,
        decode.info.height,
        args.out.display()
    );
    println!("decoded_sha256: {}", decode.record.decoded_sha256);
    println!("decoder: {}", decode.record.decoder);
    Ok(())
}

/// The figures of a plate set's checks as one line.
pub(crate) fn checks_text(checks: &PlatesChecks) -> String {
    format!(
        "P-3 backdrop delta {} sRGB steps, noise {} milli, P-5 cut subject {} ppm{}, P-6 stray veil {} ppm{}, P-7 coverage {}..{} per mille, P-9 core hole {}; diagnostics: far transparent {} ppm, kept backdrop {} ppm",
        checks.backdrop_delta_srgb8,
        checks.noise_milli,
        checks.cut_subject_ppm,
        region_text(checks.cut_subject_region),
        checks.stray_veil_ppm,
        region_text(checks.stray_veil_region),
        checks.coverage_min_permille,
        checks.coverage_max_permille,
        core_hole_text(checks.core_hole),
        checks.far_transparent_ppm,
        checks.kept_backdrop_ppm,
    )
}

/// P-9's longest chain of core holes, or `none`.
fn core_hole_text(hole: Option<CoreHole>) -> String {
    hole.map_or_else(
        || "none".to_string(),
        |h| format!("{} frames at {h}", h.frames),
    )
}

/// ` at <region>` for a figure's region, or nothing.
fn region_text(region: Option<FrameRegion>) -> String {
    region.map_or_else(String::new, |r| format!(" at {r}"))
}

/// `plates`: see the module docs.
pub(crate) fn run(assets: Option<&Path>, command: PlatesCommand) -> RunResult {
    match command {
        PlatesCommand::Verify {
            clip,
            plates,
            report_only,
            strict,
        } => run_verify(assets, &clip, &plates, (report_only, strict)),
    }
}

/// `plates verify`.
fn run_verify(
    assets: Option<&Path>,
    clip: &Path,
    plates: &Path,
    (report_only, strict): (bool, bool),
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let style = MediaStyle::load(&root)?;
    let spec = &style.plates;
    let label = clip
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("clip")
        .to_string();
    let measured = measure_plates(Path::new(DEFAULT_FFMPEG_PATH), clip, plates, spec, &label)?;
    let record = &measured.plates.record;
    println!(
        "P-1 and P-2 pass: plate set {} ({} frames of {}x{}) from tool {} {} with alpha source {}.",
        record.plate_set_id(),
        record.source.frames,
        record.source.width,
        record.source.height,
        record.tool.id,
        record.tool.version,
        record.alpha_source.id
    );
    println!(
        "Backdrop: baker {:?}, tool {:?}; decoded_sha256 {}.",
        measured.backdrop_srgb8, record.backdrop.srgb8, measured.decode.decoded_sha256
    );
    println!("{}", checks_text(&measured.checks));
    let profile: Vec<String> = measured
        .transparent_profile
        .iter()
        .map(|(milli, ppm)| format!(">{milli}m {ppm}"))
        .collect();
    println!(
        "Transparent pixels beyond OKLab distance (milli: ppm): {}",
        profile.join(", ")
    );
    if report_only {
        return Ok(());
    }
    let failures = measured.checks.failures(spec);
    for failure in &failures {
        let name = match failure {
            CheckFailure::BackdropAgreement => "P-3",
            CheckFailure::CutSubject => "P-5",
            CheckFailure::StrayVeil => "P-6",
            CheckFailure::Coverage => "P-7",
            CheckFailure::CoreHole => "P-9",
        };
        println!("{name} FAILS");
    }
    measured.checks.verdict(spec, &label)?;
    if strict && !spec.accepts(&record.tool, &record.alpha_source) {
        return Err(format!(
            "P-8: tool {} {} with alpha source {} is not in plates.accepted_tools",
            record.tool.id, record.tool.version, record.alpha_source.id
        )
        .into());
    }
    println!("Every check passes.");
    Ok(())
}
