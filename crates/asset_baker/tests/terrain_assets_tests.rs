//! Integration and quality gate tests for baked production terrain assets.
//!
//! # Architectural Charter
//! In accordance with `AGENTS.md` and
//! Section 4.3 of `docs/plans/21b-plan-map-editor.md`, this test suite validates that real,
//! production-grade terrain assets exist at the exact runtime paths expected by the client,
//! maintain valid texture dimensions, and satisfy strict wrap-around seam continuity metrics.
//!
//! # Invariants Maintained
//! - Every layer in the production theme (`orbital_foundry`) has baked albedo, normal,
//!   and ORM maps of dimension exactly `texture_size x texture_size`.
//! - Tiled preview textures have dimension exactly `2·texture_size x 2·texture_size`.
//! - Backdrop texture `void_nebula.png` exists at `texture_size x texture_size`.
//! - Raw source art files exist, decode cleanly, and are square.
//! - Seam discontinuity scores satisfy per-layer thresholds:
//!   - `MinCutBlend` layers: `seam_score < 1.5`.
//!   - `SourceSeamless` layers: `seam_score <= max_seam_score`.
//! - If any file is missing, the test fails loudly with the exact path rather than skipping.
//! - Re-baking the shipped theme from its committed sources reproduces every committed baked
//!   byte (plan `2026-12-16-map-look` D-5, T-11), and every baked albedo carries a height field,
//!   not a constant, in its alpha channel.
//! - Every layer of a kind that declares a lattice, its variants included, passes that lattice
//!   check on its committed source (D-1; WP0 found the old mixed-panel `deck_plating` fails
//!   it, so WP3 replaced it with the generated `deck_plating_grid`).
//! - Every material variant (D-2), the macro map (D-3) and the detail map (D-4) are baked, and
//!   the theme's provenance record names each generated source's ledger request and media
//!   commit and matches the committed bytes (T-11).

#![allow(
    clippy::doc_markdown,
    clippy::panic,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::too_many_lines
)]

use asset_baker::ledger::read_ledger;
use asset_baker::terrain_provenance::verify_terrain_provenance;
use asset_baker::{
    bake_theme, lattice_check, load_and_resize, seam_score, TerrainTheme, TerrainThemeCatalog,
    ThemeBackdrop, ThemeLayer, TilingMode,
};
use image::GenericImageView;
use std::path::{Path, PathBuf};

/// Resolves the absolute path to the workspace root `assets/` directory.
///
/// # Panics
/// Panics with a descriptive diagnostic message if the `assets/` directory cannot be located.
fn find_assets_dir() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest_dir.join("../../assets"),
        manifest_dir.join("../assets"),
        PathBuf::from("assets"),
        PathBuf::from("../../assets"),
    ];

    for candidate in &candidates {
        if candidate.is_dir() && candidate.join("catalog/terrain_themes.ron").is_file() {
            return candidate
                .canonicalize()
                .expect("Failed to canonicalize valid assets directory path");
        }
    }

    panic!(
        "CRITICAL: assets directory not found. Searched candidates: {:?}",
        candidates
    );
}

/// Every bakeable texture-array layer of `theme`: the four base layers, then each variant as a
/// layer of its kind.
fn bakeable_layers(theme: &TerrainTheme) -> Vec<ThemeLayer> {
    let mut layers: Vec<ThemeLayer> = theme.ordered_layers().into_iter().cloned().collect();
    for base in theme.ordered_layers() {
        layers.extend(base.variants.iter().map(|v| v.as_layer(base)));
    }
    layers
}

/// Verifies presence, dimensions, and aspect ratio of backdrop source and baked textures.
fn verify_backdrop(
    assets_dir: &Path,
    backdrop: &ThemeBackdrop,
    baked_dir: &str,
    expected_size: u32,
) {
    let backdrop_src = assets_dir.join(&backdrop.source);
    assert!(
        backdrop_src.is_file(),
        "Backdrop source art missing at exact path: {}",
        backdrop_src.display()
    );
    let backdrop_src_dyn = image::open(&backdrop_src).unwrap_or_else(|e| {
        panic!(
            "Failed to decode backdrop source art at {}: {e}",
            backdrop_src.display()
        )
    });
    let (b_src_w, b_src_h) = backdrop_src_dyn.dimensions();
    assert_eq!(
        b_src_w,
        b_src_h,
        "Backdrop source art at {} must be square, found {b_src_w}x{b_src_h}",
        backdrop_src.display()
    );

    let baked_backdrop = assets_dir.join(baked_dir).join("void_nebula.png");
    assert!(
        baked_backdrop.is_file(),
        "Baked backdrop texture missing at exact path: {}",
        baked_backdrop.display()
    );
    let backdrop_dyn = image::open(&baked_backdrop).unwrap_or_else(|e| {
        panic!(
            "Failed to decode baked backdrop at {}: {e}",
            baked_backdrop.display()
        )
    });
    assert_eq!(
        backdrop_dyn.dimensions(),
        (expected_size, expected_size),
        "Baked backdrop at {} must be {expected_size}x{expected_size}, found {:?}",
        baked_backdrop.display(),
        backdrop_dyn.dimensions()
    );
}

/// Verifies source art and all baked textures (albedo, normal, ORM, preview) for a single layer.
fn verify_layer(assets_dir: &Path, layer: &ThemeLayer, baked_dir: &str, expected_size: u32) {
    // 1. Source art validation
    let src_path = assets_dir.join(&layer.source);
    assert!(
        src_path.is_file(),
        "Source art for layer '{}' missing at exact path: {}",
        layer.name,
        src_path.display()
    );

    let src_dyn = image::open(&src_path).unwrap_or_else(|e| {
        panic!(
            "Failed to decode source art for layer '{}' at {}: {e}",
            layer.name,
            src_path.display()
        )
    });
    let (src_w, src_h) = src_dyn.dimensions();
    assert_eq!(
        src_w,
        src_h,
        "Source art for layer '{}' at {} must be square, found {src_w}x{src_h}",
        layer.name,
        src_path.display()
    );

    let layer_dir = assets_dir.join(baked_dir);
    let albedo_path = layer_dir.join(format!("{}_albedo.png", layer.name));
    let normal_path = layer_dir.join(format!("{}_normal.png", layer.name));
    let orm_path = layer_dir.join(format!("{}_orm.png", layer.name));
    let preview_path = layer_dir.join(format!("{}_tiled_preview.png", layer.name));

    // 2. Albedo map and seam score
    assert!(
        albedo_path.is_file(),
        "Baked albedo texture for layer '{}' missing at exact path: {}",
        layer.name,
        albedo_path.display()
    );
    let albedo_dyn = image::open(&albedo_path).unwrap_or_else(|e| {
        panic!(
            "Failed to decode baked albedo for layer '{}' at {}: {e}",
            layer.name,
            albedo_path.display()
        )
    });
    assert_eq!(
        albedo_dyn.dimensions(),
        (expected_size, expected_size),
        "Baked albedo for layer '{}' must be {expected_size}x{expected_size}, found {:?}",
        layer.name,
        albedo_dyn.dimensions()
    );

    let albedo_linear = load_and_resize(&albedo_path, expected_size).unwrap_or_else(|e| {
        panic!(
            "Failed to load baked albedo into linear space for layer '{}' at {}: {e}",
            layer.name,
            albedo_path.display()
        )
    });
    let score = seam_score(&albedo_linear);
    println!(
        "Layer '{}' [Mode: {}] baked albedo seam score: {score:.3}",
        layer.name, layer.tiling
    );

    match layer.tiling {
        TilingMode::MinCutBlend => {
            assert!(
                score < 1.5,
                "Albedo seam score for MinCutBlend layer '{}' must be < 1.5, found {score:.3} at {}",
                layer.name,
                albedo_path.display()
            );
        }
        TilingMode::SourceSeamless { max_seam_score } => {
            assert!(
                score <= max_seam_score,
                "Albedo seam score for SourceSeamless layer '{}' must be <= {max_seam_score:.3}, found {score:.3} at {}",
                layer.name,
                albedo_path.display()
            );
        }
    }

    // 3. Normal map
    assert!(
        normal_path.is_file(),
        "Baked normal texture for layer '{}' missing at exact path: {}",
        layer.name,
        normal_path.display()
    );
    let normal_dyn = image::open(&normal_path).unwrap_or_else(|e| {
        panic!(
            "Failed to decode baked normal for layer '{}' at {}: {e}",
            layer.name,
            normal_path.display()
        )
    });
    assert_eq!(
        normal_dyn.dimensions(),
        (expected_size, expected_size),
        "Baked normal for layer '{}' must be {expected_size}x{expected_size}, found {:?}",
        layer.name,
        normal_dyn.dimensions()
    );

    // 4. ORM map
    assert!(
        orm_path.is_file(),
        "Baked ORM texture for layer '{}' missing at exact path: {}",
        layer.name,
        orm_path.display()
    );
    let orm_dyn = image::open(&orm_path).unwrap_or_else(|e| {
        panic!(
            "Failed to decode baked ORM for layer '{}' at {}: {e}",
            layer.name,
            orm_path.display()
        )
    });
    assert_eq!(
        orm_dyn.dimensions(),
        (expected_size, expected_size),
        "Baked ORM for layer '{}' must be {expected_size}x{expected_size}, found {:?}",
        layer.name,
        orm_dyn.dimensions()
    );

    // 5. Tiled preview
    let expected_preview_size = expected_size * 2;
    assert!(
        preview_path.is_file(),
        "Baked tiled preview for layer '{}' missing at exact path: {}",
        layer.name,
        preview_path.display()
    );
    let preview_dyn = image::open(&preview_path).unwrap_or_else(|e| {
        panic!(
            "Failed to decode baked tiled preview for layer '{}' at {}: {e}",
            layer.name,
            preview_path.display()
        )
    });
    assert_eq!(
        preview_dyn.dimensions(),
        (expected_preview_size, expected_preview_size),
        "Baked tiled preview for layer '{}' must be {expected_preview_size}x{expected_preview_size}, found {:?}",
        layer.name,
        preview_dyn.dimensions()
    );
}

#[test]
fn baked_real_assets_exist_and_are_tileable() {
    let assets_dir = find_assets_dir();
    let catalog_path = assets_dir.join("catalog/terrain_themes.ron");

    assert!(
        catalog_path.is_file(),
        "Catalog file missing at exact path: {}",
        catalog_path.display()
    );

    let catalog = TerrainThemeCatalog::load(&catalog_path).expect(
        "Production terrain_themes.ron must parse successfully according to declarative schema",
    );

    let theme = catalog
        .get("orbital_foundry")
        .expect("Theme 'orbital_foundry' must exist in production catalog");

    theme
        .validate()
        .expect("Theme 'orbital_foundry' must satisfy all semantic and numeric invariants");

    let expected_size = theme.texture_size;

    // 1. Verify backdrop
    verify_backdrop(
        &assets_dir,
        &theme.backdrop,
        &theme.baked_dir,
        expected_size,
    );

    // 2. Verify every layer, variants included
    for layer in bakeable_layers(theme) {
        verify_layer(&assets_dir, &layer, &theme.baked_dir, expected_size);
    }
}

/// Copies `relative` from `from` to `to`, creating parent directories.
fn copy_relative(from: &Path, to: &Path, relative: &str) {
    let destination = to.join(relative);
    std::fs::create_dir_all(destination.parent().expect("a file path has a parent"))
        .expect("the temporary assets tree is writable");
    std::fs::copy(from.join(relative), &destination)
        .unwrap_or_else(|e| panic!("copying {relative}: {e}"));
}

#[test]
fn rebaking_the_shipped_theme_reproduces_every_committed_byte() {
    let assets_dir = find_assets_dir();
    let catalog_path = assets_dir.join("catalog/terrain_themes.ron");
    let catalog = TerrainThemeCatalog::load(&catalog_path).expect("the shipped catalog parses");
    let theme = catalog
        .get("orbital_foundry")
        .expect("the shipped catalog has orbital_foundry");

    let scratch = tempfile::tempdir().expect("a temporary directory");
    let root = scratch.path();
    for layer in bakeable_layers(theme) {
        copy_relative(&assets_dir, root, &layer.source);
    }
    copy_relative(&assets_dir, root, &theme.backdrop.source);
    let macro_map = theme
        .macro_map
        .as_ref()
        .expect("the shipped theme has a macro map");
    let detail = theme
        .detail
        .as_ref()
        .expect("the shipped theme has a detail map");
    copy_relative(&assets_dir, root, &macro_map.source);
    copy_relative(&assets_dir, root, &detail.source);
    bake_theme(&catalog_path, &theme.slug, root).expect("the shipped theme bakes");

    let mut baked = Vec::new();
    for layer in bakeable_layers(theme) {
        let paths = theme.baked_paths(&layer);
        baked.extend([paths.albedo, paths.normal, paths.orm, paths.tiled_preview]);
    }
    baked.push(PathBuf::from(&theme.baked_dir).join("void_nebula.png"));
    baked.push(theme.baked_macro_path(macro_map));
    baked.push(theme.baked_detail_path(detail));
    baked.push(theme.provenance_path());
    for relative in baked {
        let committed = std::fs::read(assets_dir.join(&relative))
            .unwrap_or_else(|e| panic!("reading the committed {}: {e}", relative.display()));
        let rebaked = std::fs::read(root.join(&relative))
            .unwrap_or_else(|e| panic!("reading the re-baked {}: {e}", relative.display()));
        assert!(
            committed == rebaked,
            "re-baking {} from its committed source changed its bytes; re-bake the theme with \
             `asset_baker bake-terrain-theme --theme {}` and commit the result",
            relative.display(),
            theme.slug
        );
    }
}

#[test]
fn every_shipped_albedo_carries_a_height_field_in_its_alpha() {
    let assets_dir = find_assets_dir();
    let catalog = TerrainThemeCatalog::load(&assets_dir.join("catalog/terrain_themes.ron"))
        .expect("the shipped catalog parses");
    let theme = catalog
        .get("orbital_foundry")
        .expect("the shipped catalog has orbital_foundry");
    for layer in bakeable_layers(theme) {
        let path = assets_dir.join(theme.baked_paths(&layer).albedo);
        let albedo = image::open(&path)
            .unwrap_or_else(|e| panic!("decoding {}: {e}", path.display()))
            .to_rgba8();
        let (low, high) = albedo.pixels().fold((u8::MAX, u8::MIN), |(lo, hi), p| {
            (lo.min(p[3]), hi.max(p[3]))
        });
        // derive_height normalises to the full [0, 1] range.
        assert_eq!(
            (low, high),
            (0, 255),
            "{}: the alpha must be the layer's normalised height field",
            path.display()
        );
    }
}

#[test]
fn every_lattice_layer_passes_its_declared_lattice() {
    let assets_dir = find_assets_dir();
    let catalog = TerrainThemeCatalog::load(&assets_dir.join("catalog/terrain_themes.ron"))
        .expect("the shipped catalog parses");
    let theme = catalog
        .get("orbital_foundry")
        .expect("the shipped catalog has orbital_foundry");
    let mut checked = 0;
    for layer in bakeable_layers(theme) {
        let Some(lattice) = layer.lattice else {
            continue;
        };
        let image = load_and_resize(&assets_dir.join(&layer.source), theme.texture_size)
            .expect("the source decodes");
        let report = lattice_check(&image, lattice.cells);
        for line in &report.lines {
            println!(
                "{} {}x{} lattice: {:?} line {}: offset {:+} px, energy peak {:.2}x median, \
                 seam along {:.0} %",
                layer.name,
                lattice.cells,
                lattice.cells,
                line.axis,
                line.index,
                line.offset_px,
                line.peak_ratio,
                line.coverage * 100.0,
            );
        }
        assert!(
            report.passes(),
            "{} declares a lattice its source does not have",
            layer.name
        );
        checked += 1;
    }
    // The plating grid and its worn variant (D-1, D-2).
    assert_eq!(
        checked, 2,
        "the metal plate kind and its variant declare the lattice"
    );
}

#[test]
fn the_theme_provenance_names_its_ledger_requests_and_matches_the_files() {
    let assets_dir = find_assets_dir();
    let catalog = TerrainThemeCatalog::load(&assets_dir.join("catalog/terrain_themes.ron"))
        .expect("the shipped catalog parses");
    let theme = catalog
        .get("orbital_foundry")
        .expect("the shipped catalog has orbital_foundry");
    let ledger = assets_dir.join("../docs/evidence/veo/ledger.jsonl");
    let records = read_ledger(&ledger).expect("the ledger parses");
    assert!(
        !records.is_empty(),
        "the ledger at {} is empty",
        ledger.display()
    );
    let problems = verify_terrain_provenance(theme, &assets_dir, &records);
    assert!(
        problems.is_empty(),
        "terrain provenance problems: {problems:#?}"
    );
    // The eight generated sources of WP2: five variants, the plating grid, macro and detail.
    let record =
        asset_baker::terrain_provenance::read_record(theme, &assets_dir).expect("the record reads");
    assert_eq!(record.sources.len(), 8, "{:#?}", record.sources);
}
