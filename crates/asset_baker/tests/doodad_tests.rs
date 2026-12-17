//! The doodad catalog, the decal layers and the decoration sidecars as shipped (plan
//! `docs/plans/2026-12-16-map-look.md` T-3, T-11; WP4: decals).
//!
//! # Invariants verified
//! - `catalog/doodads.ron` loads from the asset bundle and validates; every theme it names is a
//!   terrain theme of `terrain_themes.ron`.
//! - Every decal look's two baked layers exist at the runtime paths, decode, are
//!   `DECAL_TEXTURE_SIZE`², and the albedo has a real matte: alpha not constant, coverage (alpha
//!   above one half) within [2 %, 85 %], and its covered texels not all one colour; the normal
//!   is not flat everywhere.
//! - The decal provenance record names every decal look with the catalog's origin, the baked
//!   bytes hash as recorded, and the money ledger's download of each origin request has the
//!   recorded source hash (T-11, without the media checkout: Q0245's default keeps the sources
//!   in the media repository only).
//! - A catalog injected at run time with a new decal look gives that look a layer without any
//!   recompilation (the C6 pattern), and a sidecar may place it.
//! - Every shipped `*.decor.ron` validates against its map and the catalog; a sidecar placing
//!   every shipped decal look on a shipped map validates and lays out.

#![allow(clippy::expect_used, clippy::panic, clippy::doc_markdown)]

use asset_baker::doodads::decal_bake::{coverage, verify_decal_provenance, DECAL_TEXTURE_SIZE};
use asset_baker::doodads::decor::{
    load_sidecar, resolve_decals, surface_letter, DecorFile, Placement, DECOR_FORMAT_VERSION,
};
use asset_baker::doodads::{DoodadCatalog, DOODAD_CATALOG_FILE};
use asset_baker::ledger::read_ledger;
use asset_baker::TerrainThemeCatalog;
use sim_map::map_format::MapFile;
use sim_map::GameMap;
use std::path::{Path, PathBuf};

/// The workspace's `assets/` directory, the bundle the binaries resolve.
fn assets_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    assert!(
        dir.join(DOODAD_CATALOG_FILE).is_file(),
        "no doodad catalog under {}",
        dir.display()
    );
    dir
}

fn shipped_catalog() -> DoodadCatalog {
    DoodadCatalog::load_from_assets(&assets_dir()).expect("the shipped doodad catalog loads")
}

fn load_map(path: &Path) -> GameMap {
    MapFile::load(path)
        .and_then(|file| file.decode())
        .and_then(|doc| doc.to_game_map())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every shipped map file, sorted.
fn shipped_maps() -> Vec<PathBuf> {
    let mut maps: Vec<PathBuf> = std::fs::read_dir(assets_dir().join("maps"))
        .expect("the maps directory reads")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".scmap.ron"))
        .collect();
    maps.sort();
    assert!(!maps.is_empty(), "no shipped map");
    maps
}

#[test]
fn the_catalog_names_only_terrain_themes_and_has_decals() {
    let assets = assets_dir();
    let catalog = shipped_catalog();
    let themes = TerrainThemeCatalog::load(&assets.join("catalog/terrain_themes.ron"))
        .expect("the terrain themes load");
    assert!(!catalog.themes.is_empty());
    for (slug, theme) in &catalog.themes {
        assert!(
            themes.get(slug).is_some(),
            "doodad theme '{slug}' is no terrain theme"
        );
        assert!(
            !theme.decal_layers().is_empty(),
            "theme '{slug}' has no decal"
        );
    }
}

#[test]
fn every_decal_layer_is_baked_with_a_real_matte() {
    let assets = assets_dir();
    for (slug, theme) in &shipped_catalog().themes {
        for layer in theme.decal_layers() {
            let look = &layer.look.slug;
            let paths = theme.decal_paths(look);
            let albedo = image::open(assets.join(&paths.albedo))
                .unwrap_or_else(|e| panic!("{slug}/{look}: {}: {e}", paths.albedo.display()))
                .to_rgba8();
            let normal = image::open(assets.join(&paths.normal))
                .unwrap_or_else(|e| panic!("{slug}/{look}: {}: {e}", paths.normal.display()))
                .to_rgba8();
            let size = (DECAL_TEXTURE_SIZE, DECAL_TEXTURE_SIZE);
            assert_eq!(albedo.dimensions(), size, "{look} albedo");
            assert_eq!(normal.dimensions(), size, "{look} normal");
            let alphas: Vec<u8> = albedo.pixels().map(|p| p[3]).collect();
            let (lo, hi) = alphas
                .iter()
                .fold((u8::MAX, 0), |(lo, hi), &a| (lo.min(a), hi.max(a)));
            assert!(lo == 0 && hi > 200, "{look}: alpha {lo}..{hi} is no matte");
            let share = coverage(&albedo);
            assert!(
                (0.02..=0.85).contains(&share),
                "{look}: coverage {share} outside [0.02, 0.85]"
            );
            let first = albedo
                .pixels()
                .find(|p| p[3] > 128)
                .map(|p| [p[0], p[1], p[2]]);
            assert!(
                albedo
                    .pixels()
                    .filter(|p| p[3] > 128)
                    .any(|p| Some([p[0], p[1], p[2]]) != first),
                "{look}: every covered texel is one colour"
            );
            assert!(
                normal.pixels().any(|p| p[0] != 128 || p[1] != 128),
                "{look}: the normal is flat everywhere"
            );
        }
    }
}

#[test]
fn the_decal_provenance_vouches_for_every_layer() {
    let assets = assets_dir();
    let ledger = assets.join("../docs/evidence/veo/ledger.jsonl");
    let records = read_ledger(&ledger).expect("the ledger parses");
    for (slug, theme) in &shipped_catalog().themes {
        let problems = verify_decal_provenance(slug, theme, &assets, &records);
        assert!(problems.is_empty(), "{slug}: {problems:#?}");
    }
}

#[test]
fn a_look_injected_at_run_time_gets_a_layer_without_recompiling() {
    let assets = assets_dir();
    let text = std::fs::read_to_string(assets.join(DOODAD_CATALOG_FILE)).expect("reads");
    let mut catalog: DoodadCatalog = ron::from_str(&text).expect("parses");
    let (theme_slug, theme) = catalog
        .themes
        .iter_mut()
        .next()
        .expect("the catalog has a theme");
    let theme_slug = theme_slug.clone();
    let mut injected = theme.looks[0].clone();
    injected.slug = "injected_test_look".to_string();
    injected.surfaces = "GMD".to_string();
    theme.looks.push(injected);
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("doodads.ron");
    std::fs::write(
        &path,
        ron::ser::to_string_pretty(&catalog, ron::ser::PrettyConfig::new()).expect("writes"),
    )
    .expect("temp dir is writable");
    let reloaded = DoodadCatalog::load(&path).expect("the injected catalog loads");
    let theme = reloaded.theme(&theme_slug).expect("theme kept");
    let layers = theme.decal_layers();
    let last = layers.last().expect("layers");
    assert_eq!(last.look.slug, "injected_test_look");
    assert_eq!(last.layer as usize, layers.len() - 1);

    let map = load_map(&shipped_maps()[0]);
    let cell = first_cell_of(&map, "GMD").expect("a shipped map has ground");
    let file = DecorFile {
        format_version: DECOR_FORMAT_VERSION,
        theme: theme_slug.clone(),
        scatter: None,
        placements: vec![placement("injected_test_look", cell)],
    };
    let layout = resolve_decals(&file, &theme_slug, theme, &map).expect("the injected look places");
    assert_eq!(layout.decals[0].layer, last.layer);
}

#[test]
fn every_shipped_sidecar_validates_against_its_map() {
    let catalog = shipped_catalog();
    let themes = TerrainThemeCatalog::load(&assets_dir().join("catalog/terrain_themes.ron"))
        .expect("the terrain themes load");
    for map_path in shipped_maps() {
        let Some(file) =
            load_sidecar(&map_path).unwrap_or_else(|e| panic!("{}: {e}", map_path.display()))
        else {
            continue;
        };
        let map = load_map(&map_path);
        assert!(themes.get(&file.theme).is_some(), "{}", map_path.display());
        let theme = catalog
            .theme(&file.theme)
            .expect("the sidecar's theme has doodads");
        resolve_decals(&file, &file.theme, theme, &map)
            .unwrap_or_else(|e| panic!("{}: {e}", map_path.display()));
    }
}

#[test]
fn every_shipped_decal_places_on_a_shipped_map() {
    let catalog = shipped_catalog();
    for map_path in shipped_maps() {
        let map = load_map(&map_path);
        for (slug, theme) in &catalog.themes {
            let mut used = Vec::new();
            let placements: Vec<Placement> = theme
                .decal_layers()
                .iter()
                .filter_map(|layer| {
                    let cell = free_cell(&map, &layer.look.surfaces, &used)?;
                    used.push(cell);
                    Some(placement(&layer.look.slug, cell))
                })
                .collect();
            assert_eq!(
                placements.len(),
                theme.decal_layers().len(),
                "{}",
                map_path.display()
            );
            let file = DecorFile {
                format_version: DECOR_FORMAT_VERSION,
                theme: slug.clone(),
                scatter: None,
                placements,
            };
            let layout = resolve_decals(&file, slug, theme, &map)
                .unwrap_or_else(|e| panic!("{}: {e}", map_path.display()));
            assert_eq!(layout.decals.len(), theme.decal_layers().len());
        }
    }
}

/// A placement of `look` at the centre of `cell`, unrotated, at 100 %.
fn placement(look: &str, (x, y): (u32, u32)) -> Placement {
    Placement {
        look: look.to_string(),
        x_64ths: i32::try_from(x * 64 + 32).expect("small"),
        z_64ths: i32::try_from(y * 64 + 32).expect("small"),
        yaw_deg: 0,
        scale_pct: 100,
        locked: false,
    }
}

/// The first cell whose terrain letter is in `surfaces`.
fn first_cell_of(map: &GameMap, surfaces: &str) -> Option<(u32, u32)> {
    free_cell(map, surfaces, &[])
}

/// The first cell whose terrain letter is in `surfaces` and that lies at least 3 cells away
/// along some axis from every cell of `used`, so decals of up to 2 units centred in their
/// cells never reach a common cell.
fn free_cell(map: &GameMap, surfaces: &str, used: &[(u32, u32)]) -> Option<(u32, u32)> {
    (1..map.height().saturating_sub(1))
        .flat_map(|y| (1..map.width().saturating_sub(1)).map(move |x| (x, y)))
        .find(|&(x, y)| {
            let kind = map.cell(x, y).expect("in bounds").terrain_kind;
            surfaces.contains(surface_letter(kind))
                && used
                    .iter()
                    .all(|&(ux, uy)| ux.abs_diff(x) >= 3 || uy.abs_diff(y) >= 3)
        })
}
