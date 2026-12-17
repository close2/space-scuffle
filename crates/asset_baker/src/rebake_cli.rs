//! The `rebake` command: re-bakes atlases from their provenance records with matte v2 (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, §7 step (b), §8 and D-10).
//!
//! # Responsibility
//! Loads every `<atlas>.provenance.ron` of a directory (or the ones `--atlas` names), derives
//! each atlas's seam repairs from `media_style.ron` exactly as `bake-unit-videos` and the mode
//! bake do, and re-bakes it with the `matte` block through `asset_baker::rebake`. With
//! `--changed-only` an atlas whose inputs are unchanged (clip bytes, matte spec hash, frame
//! budget, seam repairs) is left alone, so a reshoot of one unit re-bakes one atlas. This is
//! the reviewed branch's `rebake-provenance` (`8cec6eca`), renamed and extended.
//!
//! # How it fits
//! A binary module of `asset_baker`; `main` dispatches [`RebakeArgs`] here.
//!
//! # Invariants
//! - Every atlas asked for is accounted for: re-baked, left unchanged (and said so), passed
//!   over as an interim placeholder (and said so), or the command fails naming it. A refused clip ends the command with its matte error.

use asset_baker::prompts::MediaStyle;
use asset_baker::provenance::{MediaProvenance, MediaSource};
use asset_baker::rebake::{
    rebake_budget, rebake_from_provenance, rebake_reasons, seams_for, MediaCheckouts, RebakeAlpha,
};
use asset_baker::veo_plan::state_slug;
use clap::Args;
use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of the command; any error ends the process with a nonzero status.
type RunResult = Result<(), Box<dyn Error>>;

/// Arguments of `rebake`.
#[derive(Args, Debug)]
pub struct RebakeArgs {
    /// Directory of the `<atlas>.provenance.ron` records (default: `<assets>/textures`).
    #[arg(long)]
    pub provenance_dir: Option<PathBuf>,

    /// Directory of the source clips (default: `<assets>/videos`).
    #[arg(long)]
    pub videos_dir: Option<PathBuf>,

    /// Directory the re-baked atlases are written to (default: `<assets>/textures`).
    #[arg(short, long)]
    pub output_dir: Option<PathBuf>,

    /// Only these exact atlas names (repeatable); default: every record.
    #[arg(long = "atlas")]
    pub atlases: Vec<String>,

    /// Re-bake only atlases whose inputs changed: a clip's bytes, its matte (spec hash and
    /// treatment), the frame budget or a seam repair.
    #[arg(long)]
    pub changed_only: bool,

    /// The content-addressed store of alpha plate sets, `<store>/<clip stem>/<plate-set id>/`
    /// (plan `2026-12-09-grey-backdrop-ml-matting.md`, O-4); needed to re-bake a plated state.
    #[arg(long)]
    pub plates_store: Option<PathBuf>,

    /// `ROOT=COMMIT`: a checkout of the media repository at COMMIT (plan
    /// `2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.4). A slice whose record names
    /// its media is re-baked from its recorded paths in ROOT, needing neither `--videos-dir`
    /// nor `--plates-store`, and its new record names COMMIT; needed to re-bake such a slice.
    #[arg(long = "media-source", value_name = "ROOT=COMMIT")]
    pub media_source: Option<String>,

    /// Frames per slice for this re-bake (plan `2026-12-16-flipbook-media-memory.md`, §10),
    /// e.g. 24 for every fourth frame of a 96-frame clip; default: the record's own number, so
    /// the atlas keeps its approved frames. Every other parameter comes from the record.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub frames: Option<u32>,
}

/// The provenance records in `dir`, sorted by path.
fn records_in(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read '{}': {error}", dir.display()))?
    {
        let path = entry?.path();
        let is_record = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".provenance.ron"));
        if is_record {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

/// `rebake`: see the module docs.
pub(crate) fn run(
    assets: Option<&Path>,
    media_checkout: Option<&Path>,
    args: &RebakeArgs,
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let or_default =
        |given: &Option<PathBuf>, sub: &str| given.clone().unwrap_or_else(|| root.join(sub));
    let provenance_dir = or_default(&args.provenance_dir, "textures");
    let videos_dir = or_default(&args.videos_dir, "videos");
    let output_dir = or_default(&args.output_dir, "textures");
    let wanted: BTreeSet<&str> = args.atlases.iter().map(String::as_str).collect();
    let media = args
        .media_source
        .as_deref()
        .map(MediaSource::parse)
        .transpose()?;
    let mut seen = BTreeSet::new();
    let (mut baked, mut unchanged) = (0_usize, 0_usize);
    for path in records_in(&provenance_dir)? {
        let prior = MediaProvenance::load(&path)?;
        if !wanted.is_empty() && !wanted.contains(prior.name.as_str()) {
            continue;
        }
        seen.insert(prior.name.clone());
        if let Some(placeholder) = &prior.placeholder {
            // A placeholder is a byte copy of its donor (plan `2026-12-15-swarm-playable.md`
            // D-4); re-baking it would turn it into a real-looking record of borrowed clips.
            println!(
                "==> '{}' is an interim placeholder of '{}'; re-run `placeholders install` instead.",
                prior.name, placeholder.donor
            );
            continue;
        }
        let seams = seams_for(&style, &prior);
        let budget = rebake_budget(&style.frame_budget, &prior, args.frames);
        let alpha = RebakeAlpha {
            matte: &style.matte,
            plates: &style.plates,
            plates_store: args.plates_store.as_deref(),
            media: media.as_ref().map(MediaCheckouts::Source),
        };
        if args.changed_only {
            let reasons = rebake_reasons(&prior, &videos_dir, (&seams, budget), alpha)?;
            if reasons.is_empty() {
                println!("==> '{}' is unchanged; not re-baked.", prior.name);
                unchanged += 1;
                continue;
            }
            for reason in &reasons {
                println!("    '{}': {reason}", prior.name);
            }
        }
        println!("==> Re-baking '{}' ({})...", prior.name, prior.bake.framing);
        let record =
            rebake_from_provenance(&prior, &videos_dir, &output_dir, (&seams, budget), alpha)?;
        for (state, entry) in &record.states {
            crate::print_matte(state_slug(*state), entry.matte.as_ref());
        }
        for (morph, entry) in &record.morphs {
            crate::print_matte(morph.stem(), entry.matte.as_ref());
        }
        keep_citation(&output_dir, &prior, record)?;
        crate::gpu_cli::write_gpu_texture(&output_dir, &prior.name, &style, media_checkout)?;
        baked += 1;
    }
    let missing: Vec<&&str> = wanted
        .iter()
        .filter(|name| !seen.contains(**name))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "no provenance record in '{}' for {missing:?}",
            provenance_dir.display()
        )
        .into());
    }
    println!(
        "==> Re-baked {baked} atlas(es) into '{}'; {unchanged} unchanged.",
        output_dir.display()
    );
    Ok(())
}

/// Keeps `prior`'s `master` citation on the re-baked `record` (saved in `output_dir`) when the
/// re-bake reproduced the cited master byte for byte (plan `2026-12-16-flipbook-media-memory.md`
/// Amendment 2 §A2.6); a re-bake that changed the PNG leaves the record unpinned, for
/// `masters pin` after the new master is pushed.
///
/// # Errors
/// The record cannot be written.
fn keep_citation(output_dir: &Path, prior: &MediaProvenance, record: MediaProvenance) -> RunResult {
    let Some(master) = prior.master.clone() else {
        return Ok(());
    };
    if record.atlas_sha256 == prior.atlas_sha256 {
        let mut pinned = record;
        pinned.master = Some(master);
        pinned.save(&output_dir.join(format!("{}.provenance.ron", prior.name)))?;
        println!(
            "    '{}': the master is unchanged; its citation stays.",
            prior.name
        );
    } else {
        println!(
            "    '{}': the master changed; `masters pin` cites the new one once it is pushed.",
            prior.name
        );
    }
    Ok(())
}
