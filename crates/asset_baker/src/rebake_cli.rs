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
//! - Every atlas asked for is accounted for: re-baked, left unchanged (and said so), or the
//!   command fails naming it. A refused clip ends the command with its matte error.

use asset_baker::mode_media::{ModeAtlasId, MODE_ATLAS_SEPARATOR};
use asset_baker::prompts::{MediaStyle, SeamRepair};
use asset_baker::provenance::MediaProvenance;
use asset_baker::rebake::{rebake_from_provenance, rebake_reasons};
use asset_baker::veo_plan::state_slug;
use clap::Args;
use sim_types::enums::AnimState;
use std::collections::{BTreeMap, BTreeSet};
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
}

/// The seam repairs `media_style.ron` asks for each state of `prior`: the mode's `loops` for a
/// mode atlas (`<slug>-<mode>`), the identity's `loops` otherwise.
fn seams_for(style: &MediaStyle, prior: &MediaProvenance) -> BTreeMap<AnimState, SeamRepair> {
    let mode = prior
        .name
        .split_once(MODE_ATLAS_SEPARATOR)
        .and_then(|(slug, stance)| style.modes.spec(ModeAtlasId { slug, stance }));
    match mode {
        Some(spec) => spec
            .loops
            .iter()
            .filter_map(|(state, loop_spec)| Some((*state, loop_spec.seam?)))
            .collect(),
        None => prior
            .states
            .keys()
            .filter_map(|state| {
                let seam = style.loops.spec_for(&prior.name, *state)?.seam?;
                Some((*state, seam))
            })
            .collect(),
    }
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
pub(crate) fn run(assets: Option<&Path>, args: &RebakeArgs) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let catalog = asset_baker::load_catalogs(&root)?.units;
    let style = MediaStyle::load_for_catalog(&root, &catalog)?;
    let or_default =
        |given: &Option<PathBuf>, sub: &str| given.clone().unwrap_or_else(|| root.join(sub));
    let provenance_dir = or_default(&args.provenance_dir, "textures");
    let videos_dir = or_default(&args.videos_dir, "videos");
    let output_dir = or_default(&args.output_dir, "textures");
    let wanted: BTreeSet<&str> = args.atlases.iter().map(String::as_str).collect();
    let mut seen = BTreeSet::new();
    let (mut baked, mut unchanged) = (0_usize, 0_usize);
    for path in records_in(&provenance_dir)? {
        let prior = MediaProvenance::load(&path)?;
        if !wanted.is_empty() && !wanted.contains(prior.name.as_str()) {
            continue;
        }
        seen.insert(prior.name.clone());
        let seams = seams_for(&style, &prior);
        if args.changed_only {
            let reasons = rebake_reasons(&prior, &videos_dir, &seams, &style.matte)?;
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
            rebake_from_provenance(&prior, &videos_dir, &output_dir, &seams, &style.matte)?;
        for (state, entry) in &record.states {
            crate::print_matte(state_slug(*state), entry.matte.as_ref());
        }
        for (morph, entry) in &record.morphs {
            crate::print_matte(morph.stem(), entry.matte.as_ref());
        }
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
