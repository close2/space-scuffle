//! The map-art subcommands of the `asset_baker` binary (plan
//! `docs/plans/2026-12-16-map-look.md` D-13, WP2): `map-art-preflight` and `map-art`.
//!
//! # Responsibility
//! - `map-art-preflight --model <id>…` makes the free `:countTokens` call on each named image
//!   model and prints whether the configured credential may call it. It generates nothing and
//!   costs nothing; it is how WP2 lists the image models the credential reaches.
//! - `map-art-texture-check --image <file>` measures a returned opaque texture the way the terrain
//!   bake will: the seam score before and after the baker's tileable pass
//!   ([`asset_baker::make_tileable`]), the lattice of a plating (`--cells`,
//!   [`asset_baker::lattice_check`]), and writes the tileable result tiled 3×3 (`--tiled-out`).
//!   Free; nothing is requested.
//! - `bake-decals --theme <slug> --media-source ROOT=COMMIT` bakes the theme's terrain decals
//!   (D-7) from the media repository checkout ([`asset_baker::doodads::decal_bake`]). Free.
//! - `bake-doodads --theme <slug> --media-source ROOT=COMMIT` bakes the theme's doodad sprites
//!   (D-8, D-10) the same way ([`asset_baker::doodads::sprite_bake`]). Free.
//! - `scatter-decor --map <file> --seed <n> [--rules <name>]` re-scatters a map's decoration
//!   sidecar (D-9, [`asset_baker::doodads::scatter`]): its locked entries are kept, every other
//!   entry is drawn anew, and the sidecar is written beside the map. Free.
//! - `map-art --prompts <json> --element <name>…` sends one paid text-to-image request per named
//!   element, with the prompt the JSON file holds for it, at the chosen size and aspect ratio,
//!   through [`asset_baker::effects::image_client::run_image_job`] (so the request is written to
//!   the ledger before it is sent, and its result after).
//!
//! # How it fits
//! `main.rs` flattens [`MapArtCommand`] into its subcommands. The prompts are the plan's own
//! (D-12 and the g3 keyframe prompt shape), kept in the media repository, not here: this module
//! composes nothing, so no catalog or identity text is embedded in Rust. Returned images go to
//! `--out-dir`, outside the asset bundle; the media repository's `raw/map_look_v1/` copy and its
//! `log.md` line are the agent's, after the request.
//!
//! # Invariants
//! - `map-art` checks the model's price in `media/veo_budget.ron` and that the whole run fits
//!   the total budget and `--max-generations`, before it reads any credential. An unpriced
//!   model is refused, never counted as free; `--max-generations` is required.
//! - Every named element must have a non-empty prompt in the file, and an element is requested
//!   once per run; nothing is retried here.
//! - Nothing here reads `tmp/` or `.env` itself; credentials are resolved only by the shared
//!   resolver, and are never printed.

use crate::effect_cli::image_transport;
use asset_baker::budget::{check_spend, BudgetConfig, SpendRequest, BUDGET_FILE};
use asset_baker::doodads::decal_bake::bake_decals;
use asset_baker::doodads::decor::{load_sidecar, sidecar_path};
use asset_baker::doodads::scatter::{scatter, ScatterRequest};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::sprite_bake::bake_sprites;
use asset_baker::doodads::{DoodadCatalog, DOODAD_CATALOG_FILE};
use asset_baker::effects::image_client::{
    run_image_job, ImageClient, ImageJob, DEFAULT_IMAGE_LOCATION, DEFAULT_IMAGE_SIZE,
    GLOBAL_LOCATION,
};
use asset_baker::ledger::{new_run_id, Ledger, LedgerHistory};
use asset_baker::prompts::ComposedPrompt;
use asset_baker::provenance::MediaSource;
use asset_baker::{
    lattice_check, linear_to_srgb_image, load_and_resize, make_tileable, seam_score, BakerError,
    Rgba8Image,
};
use clap::{Args, Subcommand};
use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

/// Result of a subcommand.
type RunResult = Result<(), Box<dyn Error>>;

/// Where the image client connects.
#[derive(Args, Debug)]
pub struct MapArtConnection {
    /// Vertex AI location: `global` or `us-central1`.
    #[arg(long, default_value = GLOBAL_LOCATION)]
    location: String,
    /// Directory whose `.env` or `tmp/api-key.txt` (or its parent's) holds the key.
    #[arg(long)]
    credentials_dir: Option<PathBuf>,
    /// curl executable (tests point it at a loopback shim).
    #[arg(long, hide = true)]
    curl_path: Option<PathBuf>,
}

/// The map-art subcommands.
#[derive(Subcommand, Debug)]
pub enum MapArtCommand {
    /// Checks, for every named image model, that the key may call it (a free `:countTokens`
    /// request). Prints one line per model and fails only when none is callable.
    #[command(name = "map-art-preflight")]
    Preflight {
        /// Image model ids to check (repeatable).
        #[arg(long = "model", required = true)]
        models: Vec<String>,
        #[command(flatten)]
        connection: MapArtConnection,
    },
    /// Measures a returned opaque texture as the terrain bake will: seam score before and after
    /// the tileable pass, the panel lattice (with `--cells`) and a 3x3 tiled preview. Free.
    #[command(name = "map-art-texture-check")]
    TextureCheck {
        /// The returned image (square).
        #[arg(long)]
        image: PathBuf,
        /// Working size in pixels (the baker's texture size).
        #[arg(long, default_value_t = 1024)]
        size: u32,
        /// Check the panel lattice of an `N`x`N` plating.
        #[arg(long)]
        cells: Option<u32>,
        /// Write the tileable result tiled 3x3 to this PNG.
        #[arg(long)]
        tiled_out: Option<PathBuf>,
    },
    /// Requests one image per named element from the image model, with the element's prompt from
    /// the prompts file. Paid: refused unless the model is priced and the run fits the budget.
    #[command(name = "map-art")]
    Generate {
        /// Image model id; it must have a price in `media/veo_budget.ron`.
        #[arg(long)]
        model: String,
        /// Request set name recorded in the ledger (e.g. `map_look_v1`).
        #[arg(long)]
        set: String,
        /// JSON file mapping each element name to its full prompt text.
        #[arg(long)]
        prompts: PathBuf,
        /// Element to request (repeatable); each is requested once.
        #[arg(long = "element", required = true)]
        elements: Vec<String>,
        /// Image size: `1K`, `2K` or `4K`.
        #[arg(long, default_value = DEFAULT_IMAGE_SIZE)]
        image_size: String,
        /// Aspect ratio, such as `1:1` or `16:9`.
        #[arg(long, default_value = "1:1")]
        aspect_ratio: String,
        /// Ask for a transparent PNG (`imageConfig.background: TRANSPARENT`) with this thinking
        /// level (`LOW`, `MEDIUM` or `HIGH`), as Vertex AI documents for Nano Banana 3. Leave
        /// it out for an opaque image.
        #[arg(long)]
        transparent_thinking: Option<String>,
        /// The most requests this run may start; the whole number is charged against the
        /// budget before the run starts.
        #[arg(long)]
        max_generations: u32,
        /// The media ledger.
        #[arg(long)]
        ledger: PathBuf,
        /// Directory the images are written to (outside the repository).
        #[arg(long)]
        out_dir: PathBuf,
        #[command(flatten)]
        connection: MapArtConnection,
    },
    /// Bakes a theme's terrain decals (D-7) from their sources in a media-repository checkout
    /// into `<atlas_dir>/decals/` and writes their provenance record. Free.
    #[command(name = "bake-decals")]
    BakeDecals {
        /// Terrain theme slug (e.g. the first theme of `catalog/doodads.ron`).
        #[arg(long)]
        theme: String,
        /// A checkout of the media repository and the commit it holds, `ROOT=COMMIT`; it must
        /// be the commit every decal's `origin` pins (Q0245 default (a)).
        #[arg(long = "media-source", value_name = "ROOT=COMMIT")]
        media_source: String,
        /// The doodad catalog (default: `<assets>/catalog/doodads.ron`).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Bakes a theme's doodad sprites (D-8, D-10) from their sources in a media-repository
    /// checkout into `<atlas_dir>/sprites/` and writes their provenance record. Free.
    #[command(name = "bake-doodads")]
    BakeDoodads {
        /// Terrain theme slug.
        #[arg(long)]
        theme: String,
        /// A checkout of the media repository and the commit it holds, `ROOT=COMMIT`; it must
        /// be the commit every sprite's `origin` pins (Q0245 default (a)).
        #[arg(long = "media-source", value_name = "ROOT=COMMIT")]
        media_source: String,
        /// The doodad catalog (default: `<assets>/catalog/doodads.ron`).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Re-scatters a map's decoration sidecar (D-9): keeps its locked entries, draws every other
    /// entry anew from the seed, validates the result and writes `<stem>.decor.ron` beside the
    /// map. Free.
    #[command(name = "scatter-decor")]
    ScatterDecor {
        /// The map file, `<stem>.scmap.ron`.
        #[arg(long)]
        map: PathBuf,
        /// The scatter's seed.
        #[arg(long)]
        seed: u64,
        /// The rule set of the theme's `scatter_rules`.
        #[arg(long, default_value = "default")]
        rules: String,
    },
}

/// Runs one map-art subcommand.
pub fn run(assets: Option<&Path>, command: MapArtCommand) -> RunResult {
    match command {
        MapArtCommand::Preflight { models, connection } => run_preflight(&models, &connection),
        MapArtCommand::BakeDecals {
            theme,
            media_source,
            catalog,
        } => run_bake_decals(assets, &theme, &media_source, catalog),
        MapArtCommand::BakeDoodads {
            theme,
            media_source,
            catalog,
        } => run_bake_doodads(assets, &theme, &media_source, catalog),
        MapArtCommand::ScatterDecor { map, seed, rules } => {
            run_scatter_decor(assets, &map, seed, &rules)
        }
        MapArtCommand::TextureCheck {
            image,
            size,
            cells,
            tiled_out,
        } => run_texture_check(&image, size, cells, tiled_out.as_deref()),
        MapArtCommand::Generate {
            model,
            set,
            prompts,
            elements,
            image_size,
            aspect_ratio,
            transparent_thinking,
            max_generations,
            ledger,
            out_dir,
            connection,
        } => {
            let run = GenerateRun {
                model: &model,
                set: &set,
                image_size: &image_size,
                aspect_ratio: &aspect_ratio,
                transparent_thinking: transparent_thinking.as_deref(),
                max_generations,
                ledger: &ledger,
                out_dir: &out_dir,
            };
            let prompts = load_prompts(&prompts, &elements)?;
            run_generate(assets, &run, &prompts, &connection)
        }
    }
}

/// The options of one paid run.
struct GenerateRun<'a> {
    model: &'a str,
    set: &'a str,
    image_size: &'a str,
    aspect_ratio: &'a str,
    transparent_thinking: Option<&'a str>,
    max_generations: u32,
    ledger: &'a Path,
    out_dir: &'a Path,
}

/// The prompts of `elements`, read from the JSON file `path` (an object of name to text).
///
/// # Errors
/// [`BakerError::Io`] for an unreadable file, a boxed parse error for malformed JSON, and a
/// message for an element with no prompt or an empty one, or a repeated element.
fn load_prompts(
    path: &Path,
    elements: &[String],
) -> Result<Vec<(String, ComposedPrompt)>, Box<dyn Error>> {
    let text = std::fs::read_to_string(path).map_err(|source| BakerError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let table: BTreeMap<String, String> = serde_json::from_str(&text)
        .map_err(|error| format!("{}: not an object of strings: {error}", path.display()))?;
    let mut chosen: Vec<(String, ComposedPrompt)> = Vec::with_capacity(elements.len());
    for element in elements {
        if chosen.iter().any(|(name, _)| name == element) {
            return Err(format!("element '{element}' is named twice").into());
        }
        let prompt = table
            .get(element)
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| format!("{}: no prompt for element '{element}'", path.display()))?;
        chosen.push((
            element.clone(),
            ComposedPrompt {
                text: prompt.to_string(),
                authored: true,
            },
        ));
    }
    Ok(chosen)
}

/// `map-art`: price and budget checks, then one request per element.
fn run_generate(
    assets: Option<&Path>,
    run: &GenerateRun<'_>,
    prompts: &[(String, ComposedPrompt)],
    connection: &MapArtConnection,
) -> RunResult {
    let root = asset_baker::resolve_assets_root(assets)?;
    let budget = BudgetConfig::load(&root.join(BUDGET_FILE))?;
    let price_cents = budget.price_cents(run.model)?;
    let spent_cents = budget.spent_cents(&LedgerHistory::load(run.ledger)?)?;
    let needed = u32::try_from(prompts.len()).map_err(|_| "too many elements".to_string())?;
    check_spend(
        &budget,
        SpendRequest {
            needed,
            max_generations: Some(run.max_generations),
            spent_cents,
            price_cents,
        },
    )?;
    println!("Budget: {}", budget.spend_line(spent_cents));
    let mut client = ImageClient::new(
        transport(run.model, connection)?,
        &connection.location,
        run.image_size,
    )?
    .with_aspect_ratio(run.aspect_ratio)?;
    if let Some(level) = run.transparent_thinking {
        client = client.with_transparent_png(level)?;
    }
    let mut ledger = Ledger::open(run.ledger, new_run_id())?;
    for (element, prompt) in prompts {
        let job = ImageJob {
            set: run.set,
            element,
            prompt,
            edit_prompt: None,
            out_dir: run.out_dir,
        };
        for saved in run_image_job(&client, &mut ledger, &job)? {
            println!(
                "{element}: {} (SHA-256 {})",
                saved.path.display(),
                saved.sha256
            );
        }
    }
    Ok(())
}

/// `bake-decals`: bakes one theme's decal layers from the media checkout.
fn run_bake_decals(
    assets: Option<&Path>,
    theme: &str,
    media_source: &str,
    catalog: Option<PathBuf>,
) -> RunResult {
    let assets = asset_baker::resolve_assets_root(assets)?;
    let catalog = catalog.unwrap_or_else(|| assets.join(DOODAD_CATALOG_FILE));
    let media = MediaSource::parse(media_source)?;
    let report = bake_decals(&catalog, theme, &assets, &media)?;
    println!("==> Decals of theme '{theme}' baked:\n{report}");
    Ok(())
}

/// `bake-doodads`: bakes one theme's sprite layers from the media checkout.
fn run_bake_doodads(
    assets: Option<&Path>,
    theme: &str,
    media_source: &str,
    catalog: Option<PathBuf>,
) -> RunResult {
    let assets = asset_baker::resolve_assets_root(assets)?;
    let catalog = catalog.unwrap_or_else(|| assets.join(DOODAD_CATALOG_FILE));
    let media = MediaSource::parse(media_source)?;
    let report = bake_sprites(&catalog, theme, &assets, &media)?;
    println!("==> Doodad sprites of theme '{theme}' baked:\n{report}");
    Ok(())
}

/// `scatter-decor`: re-scatters one map's sidecar and writes it.
fn run_scatter_decor(assets: Option<&Path>, map: &Path, seed: u64, rules: &str) -> RunResult {
    let assets = asset_baker::resolve_assets_root(assets)?;
    let doc = sim_map::map_format::MapFile::load(map)?.decode()?;
    let catalog = DoodadCatalog::load_from_assets(&assets)?;
    let theme_slug = doc.metadata.theme.clone();
    let theme = catalog.theme(&theme_slug)?;
    let existing = load_sidecar(map)?;
    let request = ScatterRequest {
        theme_slug: &theme_slug,
        rules,
        seed,
    };
    let file = scatter(
        existing.as_ref(),
        &request,
        theme,
        &DecorSite::from_document(&doc),
    )?;
    let out = sidecar_path(map).ok_or("the map path does not end in .scmap.ron")?;
    std::fs::write(&out, file.to_ron()?)?;
    let locked = file.placements.iter().filter(|p| p.locked).count();
    println!(
        "==> {} placements ({locked} locked) written to {}",
        file.placements.len(),
        out.display()
    );
    Ok(())
}

/// `map-art-texture-check`: the free measures of one returned texture.
fn run_texture_check(
    image: &Path,
    size: u32,
    cells: Option<u32>,
    tiled_out: Option<&Path>,
) -> RunResult {
    let source = load_and_resize(image, size)?;
    let tileable = make_tileable(&source);
    println!(
        "seam score: {:.3} before, {:.3} after the tileable pass",
        seam_score(&source),
        seam_score(&tileable)
    );
    if let Some(cells) = cells {
        let report = lattice_check(&source, cells);
        for line in &report.lines {
            println!(
                "lattice {:?} {}: offset {} px, peak ratio {:.2}, coverage {:.2}: {}",
                line.axis,
                line.index,
                line.offset_px,
                line.peak_ratio,
                line.coverage,
                if line.passes() { "ok" } else { "FAIL" }
            );
        }
        println!(
            "lattice {cells}x{cells}: {}",
            if report.passes() { "PASS" } else { "FAIL" }
        );
    }
    if let Some(out) = tiled_out {
        let tile = linear_to_srgb_image(&tileable);
        let (w, h) = tile.dimensions();
        let mut sheet = Rgba8Image::new(w * 3, h * 3);
        for (x, y, pixel) in sheet.enumerate_pixels_mut() {
            *pixel = *tile.get_pixel(x % w, y % h);
        }
        sheet
            .save(out)
            .map_err(|error| format!("{}: {error}", out.display()))?;
        println!("tiled 3x3: {}", out.display());
    }
    Ok(())
}

/// `map-art-preflight`: one free request per model.
fn run_preflight(models: &[String], connection: &MapArtConnection) -> RunResult {
    let mut callable = 0_usize;
    for model in models {
        let client = ImageClient::new(
            transport(model, connection)?,
            &connection.location,
            DEFAULT_IMAGE_SIZE,
        )?;
        let report = client.preflight()?;
        let status = report
            .error_status
            .as_deref()
            .map_or(String::new(), |status| format!(" ({status})"));
        println!(
            "{model} @ {}: HTTP {}{status}: callable: {}",
            connection.location,
            report.http_status,
            if report.callable() { "yes" } else { "no" }
        );
        callable += usize::from(report.callable());
    }
    if callable == 0 {
        return Err(format!(
            "the key can call none of the {} model(s) at '{}' (default location {DEFAULT_IMAGE_LOCATION})",
            models.len(),
            connection.location
        )
        .into());
    }
    Ok(())
}

/// The shared transport for `model`.
fn transport(
    model: &str,
    connection: &MapArtConnection,
) -> Result<asset_baker::VeoClient, BakerError> {
    image_transport(
        model,
        connection.credentials_dir.as_deref(),
        connection.curl_path.as_deref(),
    )
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests unwrap fixtures")]
mod tests {
    use super::*;

    fn prompts_file(dir: &Path, json: &str) -> PathBuf {
        let path = dir.join("prompts.json");
        std::fs::write(&path, json).expect("write prompts");
        path
    }

    #[test]
    fn named_elements_get_their_trimmed_prompts_in_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = prompts_file(dir.path(), r#"{"a": " one ", "b": "two"}"#);
        let chosen = load_prompts(&path, &["b".to_string(), "a".to_string()]).expect("load");
        let texts: Vec<_> = chosen
            .iter()
            .map(|(name, prompt)| (name.as_str(), prompt.text.as_str()))
            .collect();
        assert_eq!(texts, vec![("b", "two"), ("a", "one")]);
    }

    #[test]
    fn a_missing_empty_or_repeated_element_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = prompts_file(dir.path(), r#"{"a": "one", "blank": "  "}"#);
        for elements in [
            vec!["missing".to_string()],
            vec!["blank".to_string()],
            vec!["a".to_string(), "a".to_string()],
        ] {
            assert!(load_prompts(&path, &elements).is_err(), "{elements:?}");
        }
    }

    #[test]
    fn a_file_that_is_not_an_object_of_strings_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = prompts_file(dir.path(), r#"["a"]"#);
        assert!(load_prompts(&path, &["a".to_string()]).is_err());
    }
}
