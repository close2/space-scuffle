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
//! - WP5 (T-3): every sprite look's baked layer exists, decodes, is `SPRITE_TEXTURE_SIZE`², has
//!   a real matte with coverage in [2 %, 85 %] and covered texels of more than one colour; the
//!   sprite provenance vouches for every layer; an injected sprite look gets a layer and is
//!   scattered without recompiling.
//! - WP5 (T-7): the scatter is deterministic (the same seed gives byte-identical files, other
//!   seeds differ), every result passes `validate`, the placements of one draw kind keep the
//!   larger footprint of each pair apart, a re-scatter keeps every locked entry unchanged, and
//!   every committed sidecar with a scatter record equals the scatter of its seed plus its
//!   locked entries; on both shipped maps and three fixture maps.
//! - WP6 (the editor's "scatter in brush region"): a region scatter is deterministic, adds only
//!   locked placements anchored in its region, leaves every existing placement as it was, keeps
//!   its new placements spaced from the old ones, and the combined file validates; a second
//!   scatter of a filled region adds little.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::cast_precision_loss
)]

use asset_baker::doodads::decal_bake::{coverage, verify_decal_provenance, DECAL_TEXTURE_SIZE};
use asset_baker::doodads::decor::{
    load_sidecar, resolve_decals, surface_letter, validate, DecorFile, Placement,
    DECOR_FORMAT_VERSION,
};
use asset_baker::doodads::scatter::{scatter, scatter_region, ScatterRegion, ScatterRequest};
use asset_baker::doodads::site::{DecorSite, KeepOut, KeepOutKind, SiteCell};
use asset_baker::doodads::sprite_bake::{
    alpha_bounds, verify_sprite_provenance, SPRITE_TEXTURE_SIZE,
};
use asset_baker::doodads::{DoodadCatalog, DoodadTheme, LookKind, DOODAD_CATALOG_FILE};
use asset_baker::ledger::read_ledger;
use asset_baker::TerrainThemeCatalog;
use sim_map::map_format::MapFile;
use sim_map::TerrainKind;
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

fn load_map(path: &Path) -> DecorSite {
    MapFile::load(path)
        .and_then(|file| file.decode())
        .map_or_else(
            |e| panic!("{}: {e}", path.display()),
            |doc| DecorSite::from_document(&doc),
        )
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
        // Decals and sprites: the check the client makes before it draws the map.
        validate(&file, &file.theme, theme, &map)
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
fn first_cell_of(map: &DecorSite, surfaces: &str) -> Option<(u32, u32)> {
    free_cell(map, surfaces, &[])
}

/// The first cell whose terrain letter is in `surfaces` and that lies at least 3 cells away
/// along some axis from every cell of `used`, so decals of up to 2 units centred in their
/// cells never reach a common cell.
fn free_cell(map: &DecorSite, surfaces: &str, used: &[(u32, u32)]) -> Option<(u32, u32)> {
    (1..map.height().saturating_sub(1))
        .flat_map(|y| (1..map.width().saturating_sub(1)).map(move |x| (x, y)))
        .find(|&(x, y)| {
            let kind = map.cell(x, y).expect("in bounds").kind;
            surfaces.contains(surface_letter(kind))
                && used
                    .iter()
                    .all(|&(ux, uy)| ux.abs_diff(x) >= 3 || uy.abs_diff(y) >= 3)
        })
}

#[test]
fn every_sprite_layer_is_baked_with_a_real_matte() {
    let assets = assets_dir();
    let mut sprites = 0;
    for (slug, theme) in &shipped_catalog().themes {
        for layer in theme.sprite_layers() {
            sprites += 1;
            let look = &layer.look.slug;
            let path = theme.sprite_path(look);
            let img = image::open(assets.join(&path))
                .unwrap_or_else(|e| panic!("{slug}/{look}: {}: {e}", path.display()))
                .to_rgba8();
            assert_eq!(
                img.dimensions(),
                (SPRITE_TEXTURE_SIZE, SPRITE_TEXTURE_SIZE),
                "{look}"
            );
            let (lo, hi) = img
                .pixels()
                .fold((u8::MAX, 0), |(lo, hi), p| (lo.min(p[3]), hi.max(p[3])));
            assert!(lo == 0 && hi > 200, "{look}: alpha {lo}..{hi} is no matte");
            let share = coverage(&img);
            assert!(
                (0.02..=0.85).contains(&share),
                "{look}: coverage {share} outside [0.02, 0.85]"
            );
            let first = img
                .pixels()
                .find(|p| p[3] > 128)
                .map(|p| [p[0], p[1], p[2]]);
            assert!(
                img.pixels()
                    .filter(|p| p[3] > 128)
                    .any(|p| Some([p[0], p[1], p[2]]) != first),
                "{look}: every covered texel is one colour"
            );
            let bounds = alpha_bounds(&img).expect("a matte with coverage has bounds");
            assert!(
                bounds.v1 < 1.0 && bounds.v0 > 0.0 && bounds.u0 > 0.0 && bounds.u1 < 1.0,
                "{look}: the object touches the border ({bounds:?})"
            );
        }
    }
    assert!(sprites > 0, "the shipped catalog has no sprite look");
}

#[test]
fn the_sprite_provenance_vouches_for_every_layer() {
    let assets = assets_dir();
    let ledger = assets.join("../docs/evidence/veo/ledger.jsonl");
    let records = read_ledger(&ledger).expect("the ledger parses");
    for (slug, theme) in &shipped_catalog().themes {
        let problems = verify_sprite_provenance(slug, theme, &assets, &records);
        assert!(problems.is_empty(), "{slug}: {problems:#?}");
    }
}

#[test]
fn a_sprite_look_injected_at_run_time_gets_a_layer_and_is_scattered() {
    let text = std::fs::read_to_string(assets_dir().join(DOODAD_CATALOG_FILE)).expect("reads");
    let mut catalog: DoodadCatalog = ron::from_str(&text).expect("parses");
    let (theme_slug, theme) = catalog.themes.iter_mut().next().expect("a theme");
    let theme_slug = theme_slug.clone();
    let mut injected = theme
        .looks
        .iter()
        .find(|l| matches!(l.kind, LookKind::Sprite { .. }))
        .expect("the shipped theme has a sprite")
        .clone();
    injected.slug = "injected_test_sprite".to_string();
    // The only look of its kind with a density, so the scatter must place it.
    theme
        .looks
        .retain(|l| matches!(l.kind, LookKind::Decal { .. }));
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
    let layers = theme.sprite_layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].look.slug, "injected_test_sprite");
    assert_eq!(layers[0].layer, 0);
    // The banded fixture has unwalkable and sight-blocking cells, where any class may stand.
    let site = fixture_sites().remove(1).1;
    let rules = theme
        .scatter_rules
        .keys()
        .next()
        .expect("a rule set")
        .clone();
    let file = scatter(
        None,
        &ScatterRequest {
            theme_slug: &theme_slug,
            rules: &rules,
            seed: 5,
        },
        theme,
        &site,
    )
    .expect("the injected look scatters");
    let layout = validate(&file, &theme_slug, theme, &site).expect("valid");
    assert!(
        !layout.sprites.sprites.is_empty(),
        "the injected sprite was never placed"
    );
}

/// An open cell of `kind`.
fn open_cell(kind: TerrainKind) -> SiteCell {
    SiteCell {
        kind,
        ground_pathable: true,
        los_blocker: false,
        ramp: false,
    }
}

/// Three fixture maps for the scatter (test fixtures, not assets): open grass and dirt with a
/// resource and a start location; a dirt field crossed by an unwalkable band, a sight-blocking
/// band and a ramp row; a plating strip inside an abyss frame.
fn fixture_sites() -> Vec<(&'static str, DecorSite)> {
    let mut mixed: Vec<SiteCell> = (0..32 * 32)
        .map(|i| {
            open_cell(if (i % 32) < 16 {
                TerrainKind::Grass
            } else {
                TerrainKind::Dirt
            })
        })
        .collect();
    for cell in &mut mixed[..32] {
        cell.ramp = true;
    }
    let mut open = DecorSite::from_cells(32, 32, mixed).expect("32x32");
    open.add_keep_out(KeepOut::around_cells(KeepOutKind::Resource, (8, 8), (1, 1)));
    open.add_keep_out(KeepOut::around_cells(
        KeepOutKind::StartLocation,
        (20, 20),
        (5, 5),
    ));

    let mut banded: Vec<SiteCell> = (0..24 * 40).map(|_| open_cell(TerrainKind::Dirt)).collect();
    for (i, cell) in banded.iter_mut().enumerate() {
        let (x, y) = (i % 24, i / 24);
        if (10..14).contains(&y) {
            cell.ground_pathable = false;
        }
        if (20..23).contains(&x) {
            cell.los_blocker = true;
            cell.kind = TerrainKind::Grass;
        }
        if y == 30 {
            cell.ramp = true;
        }
    }
    let banded = DecorSite::from_cells(24, 40, banded).expect("24x40");

    let framed: Vec<SiteCell> = (0..20 * 20)
        .map(|i| {
            let (x, y) = (i % 20, i / 20);
            if (2..18).contains(&x) && (2..18).contains(&y) {
                open_cell(TerrainKind::MetalPlate)
            } else {
                open_cell(TerrainKind::Abyss)
            }
        })
        .collect();
    let framed = DecorSite::from_cells(20, 20, framed).expect("20x20");
    vec![("open", open), ("banded", banded), ("framed", framed)]
}

/// Every map the scatter is tested on: the shipped maps and the fixtures.
fn scatter_sites() -> Vec<(String, DecorSite)> {
    let mut sites: Vec<(String, DecorSite)> = shipped_maps()
        .iter()
        .map(|p| (p.display().to_string(), load_map(p)))
        .collect();
    sites.extend(
        fixture_sites()
            .into_iter()
            .map(|(name, site)| (name.to_string(), site)),
    );
    sites
}

/// Asserts that placements of one draw kind keep the larger scaled footprint of each pair
/// apart, for every pair with at least one unlocked entry.
fn assert_spaced(name: &str, theme: &DoodadTheme, file: &DecorFile) {
    let info: Vec<(bool, f32, f32, f32, bool)> = file
        .placements
        .iter()
        .map(|p| {
            let look = theme.look(&p.look).expect("validated");
            (
                matches!(look.kind, LookKind::Sprite { .. }),
                p.x_64ths as f32 / 64.0,
                p.z_64ths as f32 / 64.0,
                look.footprint_units * f32::from(p.scale_pct) / 100.0,
                p.locked,
            )
        })
        .collect();
    for (i, a) in info.iter().enumerate() {
        for b in &info[i + 1..] {
            if a.0 != b.0 || (a.4 && b.4) {
                continue;
            }
            let d = ((a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt();
            assert!(
                d + 1e-4 >= a.3.max(b.3),
                "{name}: placements at ({}, {}) and ({}, {}) are {d} apart, under {}",
                a.1,
                a.2,
                b.1,
                b.2,
                a.3.max(b.3)
            );
        }
    }
}

#[test]
fn the_scatter_is_deterministic_valid_and_spaced_on_every_map() {
    let catalog = shipped_catalog();
    for (slug, theme) in &catalog.themes {
        for rules in theme.scatter_rules.keys() {
            for (name, site) in scatter_sites() {
                for seed in [1_u64, 2, 17, 4_000_000_007] {
                    let request = ScatterRequest {
                        theme_slug: slug,
                        rules,
                        seed,
                    };
                    let a = scatter(None, &request, theme, &site)
                        .unwrap_or_else(|e| panic!("{name} seed {seed}: {e}"));
                    let b = scatter(None, &request, theme, &site).expect("as before");
                    assert_eq!(
                        a.to_ron().expect("serialises"),
                        b.to_ron().expect("serialises"),
                        "{name} seed {seed}: not byte-identical"
                    );
                    assert!(!a.placements.is_empty(), "{name} seed {seed}: empty");
                    validate(&a, slug, theme, &site)
                        .unwrap_or_else(|e| panic!("{name} seed {seed}: {e}"));
                    assert_spaced(&name, theme, &a);
                    let other = scatter(
                        None,
                        &ScatterRequest {
                            seed: seed + 1,
                            ..request
                        },
                        theme,
                        &site,
                    )
                    .expect("scatters");
                    assert_ne!(a, other, "{name}: seeds {seed} and {} agree", seed + 1);
                }
            }
        }
    }
}

#[test]
fn a_rescatter_keeps_every_locked_entry() {
    let catalog = shipped_catalog();
    let (slug, theme) = catalog.themes.iter().next().expect("a theme");
    let rules = theme.scatter_rules.keys().next().expect("a rule set");
    for (name, site) in scatter_sites() {
        let request = ScatterRequest {
            theme_slug: slug,
            rules,
            seed: 3,
        };
        let mut first = scatter(None, &request, theme, &site).expect("scatters");
        // Lock every third entry, then re-scatter with another seed.
        for (i, p) in first.placements.iter_mut().enumerate() {
            p.locked = i % 3 == 0;
        }
        let locked: Vec<Placement> = first
            .placements
            .iter()
            .filter(|p| p.locked)
            .cloned()
            .collect();
        let again = scatter(
            Some(&first),
            &ScatterRequest {
                seed: 11,
                ..request
            },
            theme,
            &site,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&again.placements[..locked.len()], &locked[..], "{name}");
        assert!(again.placements[locked.len()..].iter().all(|p| !p.locked));
        validate(&again, slug, theme, &site).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_spaced(&name, theme, &again);
    }
}

#[test]
fn every_committed_sidecar_is_the_scatter_of_its_seed_plus_its_locked_entries() {
    let catalog = shipped_catalog();
    for map_path in shipped_maps() {
        let Some(file) = load_sidecar(&map_path).expect("a sidecar reads") else {
            continue;
        };
        let Some(record) = &file.scatter else {
            continue;
        };
        let theme = catalog.theme(&file.theme).expect("the sidecar's theme");
        let site = load_map(&map_path);
        let again = scatter(
            Some(&file),
            &ScatterRequest {
                theme_slug: &file.theme,
                rules: &record.rules,
                seed: record.seed,
            },
            theme,
            &site,
        )
        .unwrap_or_else(|e| panic!("{}: {e}", map_path.display()));
        assert_eq!(again, file, "{}", map_path.display());
    }
}

#[test]
fn a_region_scatter_fills_only_its_region_around_the_existing_entries() {
    let catalog = shipped_catalog();
    let (slug, theme) = catalog.themes.iter().next().expect("a theme");
    let rules = theme.scatter_rules.keys().next().expect("a rule set");
    for (name, site) in scatter_sites() {
        let request = ScatterRequest {
            theme_slug: slug,
            rules,
            seed: 5,
        };
        // An existing file: the whole-map scatter of another seed with every entry inside the
        // region's square removed, so the region has room.
        let (w, h) = (site.width(), site.height());
        let (cx, cy) = (w / 2, h / 2);
        let cells: Vec<(u32, u32)> = (cy.saturating_sub(6)..(cy + 6).min(h))
            .flat_map(|y| (cx.saturating_sub(6)..(cx + 6).min(w)).map(move |x| (x, y)))
            .collect();
        let region = ScatterRegion::from_cells(&site, &cells).expect("cells inside the map");
        let mut existing =
            scatter(None, &ScatterRequest { seed: 9, ..request }, theme, &site).expect("scatters");
        existing.placements.retain(|p| {
            !region.contains_cell(
                u32::try_from(p.x_64ths / 64).expect("inside"),
                u32::try_from(p.z_64ths / 64).expect("inside"),
            )
        });
        let added = scatter_region(&existing, &request, theme, &site, &region)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let again = scatter_region(&existing, &request, theme, &site, &region).expect("as before");
        assert_eq!(added, again, "{name}: not deterministic");
        assert!(!added.is_empty(), "{name}: the region got nothing");
        for p in &added {
            assert!(p.locked, "{name}: a region placement must be locked");
            let cell = site.cell_of(p.x_64ths, p.z_64ths).expect("inside the map");
            assert!(
                region.contains_cell(cell.0, cell.1),
                "{name}: {p:?} left the region"
            );
        }
        let mut combined = existing.clone();
        combined.placements.extend(added.iter().cloned());
        validate(&combined, slug, theme, &site).unwrap_or_else(|e| panic!("{name}: {e}"));
        // Spacing between every pair of one draw kind (assert_spaced skips locked pairs).
        let mut unlocked = combined.clone();
        for p in &mut unlocked.placements {
            p.locked = false;
        }
        assert_spaced(&name, theme, &unlocked);
        // The region is filled: a second region scatter of another seed adds little.
        let refill = scatter_region(
            &combined,
            &ScatterRequest { seed: 6, ..request },
            theme,
            &site,
            &region,
        )
        .expect("scatters");
        assert!(
            refill.len() <= added.len() / 4,
            "{name}: a full region took {} more after {}",
            refill.len(),
            added.len()
        );
    }
}

#[test]
fn a_region_outside_the_map_is_none() {
    let site = load_map(&shipped_maps()[0]);
    assert!(ScatterRegion::from_cells(&site, &[(site.width(), 0), (0, site.height())]).is_none());
    assert!(ScatterRegion::from_cells(&site, &[]).is_none());
}
