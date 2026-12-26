//! Runtime asset-root discovery and real binary startup failure contracts.
//!
//! Temporary trees test path selection only; the repository integration reads the real
//! shader marker, and the subprocess test proves invalid configuration fails before GPU setup.

use client::assets::{
    discover_assets_dir, packaged_assets_dir, texture_assets_dir, AssetsDirError,
    InvalidAssetsRoot, ResolvedAssetsRoot,
};
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn make_root(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(path.join("shaders"))?;
    // Only the marker's filesystem identity is under test, not shader compilation.
    std::fs::write(path.join("shaders/bubble_dome.wgsl"), [])?;
    std::fs::canonicalize(path)
}

#[test]
fn explicit_valid_root_is_canonical_and_authoritative() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let explicit = make_root(&temporary.path().join("chosen"))?;
    let discovered = temporary.path().join("automatic");
    make_root(&discovered.join("assets"))?;
    let resolved = discover_assets_dir(Some(&explicit.join(".")), &[discovered])?;
    assert_eq!(resolved, explicit);
    assert!(resolved.is_absolute());
    Ok(())
}

#[test]
fn invalid_override_never_falls_back_to_valid_search_root() -> TestResult {
    let temporary = tempfile::tempdir()?;
    make_root(&temporary.path().join("assets"))?;
    let missing = temporary.path().join("missing");
    assert!(matches!(
        discover_assets_dir(Some(&missing), &[temporary.path().to_path_buf()]),
        Err(AssetsDirError::InvalidRoot {
            reason: InvalidAssetsRoot::MissingDirectory,
            path,
        }) if path == missing
    ));
    Ok(())
}

#[test]
fn invalid_root_and_marker_types_are_rejected() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let file = temporary.path().join("file");
    std::fs::write(&file, [])?;
    let empty = temporary.path().join("empty");
    std::fs::create_dir(&empty)?;
    let directory_marker = temporary.path().join("directory_marker");
    std::fs::create_dir_all(directory_marker.join("shaders/bubble_dome.wgsl"))?;
    for (path, expected) in [
        (file, InvalidAssetsRoot::NotDirectory),
        (empty, InvalidAssetsRoot::MissingMarker),
        (directory_marker, InvalidAssetsRoot::MarkerNotFile),
    ] {
        assert!(matches!(
            discover_assets_dir(Some(&path), &[]),
            Err(AssetsDirError::InvalidRoot { reason, .. }) if reason == expected
        ));
    }
    Ok(())
}

#[test]
fn discovery_skips_stale_nearby_assets_and_texture_loader_keeps_checked_root() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let valid = make_root(&temporary.path().join("assets"))?;
    let nested = temporary.path().join("nested/client");
    std::fs::create_dir_all(nested.join("assets"))?;

    let discovered = discover_assets_dir(None, std::slice::from_ref(&nested))?;
    assert_eq!(discovered, valid);
    let resource = ResolvedAssetsRoot::from_directory(&discovered)?;
    assert_eq!(Path::new(resource.bevy_file_path()?), resource.as_path());
    assert_eq!(texture_assets_dir(Some(&resource)), valid.join("textures"));
    assert_ne!(
        texture_assets_dir(Some(&resource)),
        nested.join("assets/textures")
    );
    Ok(())
}

#[test]
fn search_root_precedence_and_ancestry_are_deterministic() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let first = temporary.path().join("first");
    let second = temporary.path().join("second");
    let first_assets = make_root(&first.join("assets"))?;
    let second_assets = make_root(&second.join("assets"))?;
    assert_eq!(
        discover_assets_dir(None, &[first.join("crate"), second.clone()])?,
        first_assets
    );
    assert_eq!(
        discover_assets_dir(None, &[second.join("nested/working/directory")])?,
        second_assets
    );
    Ok(())
}

#[test]
fn a_package_is_the_assets_directory_directly_beside_the_program() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let assets = make_root(&temporary.path().join("assets"))?;
    let program = temporary.path().join("program");
    std::fs::write(&program, [])?;
    assert_eq!(packaged_assets_dir(&program)?, Some(assets));

    // As `cargo run` starts it: directories below the one that holds `assets`.
    let built = temporary.path().join("target/release");
    std::fs::create_dir_all(&built)?;
    std::fs::write(built.join("client"), [])?;
    assert_eq!(packaged_assets_dir(&built.join("client"))?, None);
    assert_eq!(packaged_assets_dir(&built.join("gone"))?, None);
    Ok(())
}

#[test]
fn missing_root_reports_search_context() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let error = discover_assets_dir(None, &[temporary.path().to_path_buf()]);
    assert!(matches!(
        error,
        Err(AssetsDirError::NotFound { searched })
            if searched.first() == Some(&temporary.path().join("assets"))
    ));
    Ok(())
}

#[test]
fn real_repository_root_contains_readable_runtime_shader() -> TestResult {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let resolved = discover_assets_dir(None, std::slice::from_ref(&manifest))?;
    let expected = std::fs::canonicalize(manifest.join("../../assets"))?;
    assert_eq!(resolved, expected);
    let shader = std::fs::read_to_string(resolved.join("shaders/bubble_dome.wgsl"))?;
    assert_ne!(shader, "");
    Ok(())
}

#[test]
fn actual_game_rejects_invalid_override_before_graphics_startup() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let invalid = temporary.path().join("absent-assets");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_client"))
        .args(["--battle", "--max-frames", "1"])
        .env("SPACE_SCUFFLE_ASSETS", &invalid)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()?;
    assert!(!output.status.success());
    let diagnostic = String::from_utf8(output.stderr)?;
    let expected = client::ClientStartupError::Assets(AssetsDirError::InvalidRoot {
        path: invalid,
        reason: InvalidAssetsRoot::MissingDirectory,
    });
    assert_eq!(
        diagnostic.trim(),
        format!("Client startup failed: {expected}")
    );
    assert!(diagnostic.contains("absent-assets"), "{diagnostic}");
    assert!(diagnostic.contains("does not exist"), "{diagnostic}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_root_resolves_to_canonical_directory() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let expected = make_root(&temporary.path().join("real"))?;
    let link = temporary.path().join("linked");
    std::os::unix::fs::symlink(&expected, &link)?;
    assert_eq!(discover_assets_dir(Some(&link), &[])?, expected);
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_unicode_root_is_preserved_and_never_lossily_passed_to_bevy() -> TestResult {
    use std::os::unix::ffi::OsStringExt;

    let temporary = tempfile::tempdir()?;
    let path = temporary
        .path()
        .join(std::ffi::OsString::from_vec(vec![0xff]));
    let expected = make_root(&path)?;
    let resolved = ResolvedAssetsRoot::from_directory(&path)?;
    assert_eq!(resolved.as_path(), expected);
    assert!(matches!(
        resolved.bevy_file_path(),
        Err(AssetsDirError::NonUnicodePath { .. })
    ));
    Ok(())
}

/// The test-only raised-body fixture of `tests/data/raised_body_fixture.ron`.
#[derive(serde::Deserialize)]
struct RaisedBodyFixture {
    /// The archetype the block is authored on in the temporary catalog copy.
    host_slug: String,
    /// The owner-tuned block (plan `2026-11-28-raised-bubble-mist-pillar` D-1).
    raised_body: sim_core::catalog::RaisedBody,
}

/// Copies every catalog file of `catalog_dir` into `target` and authors `body` on `host_slug`'s
/// entry of the copy's `units.ron`.
fn stage_raised_catalog(
    catalog_dir: &Path,
    target: &Path,
    host_slug: &str,
    body: &sim_core::catalog::RaisedBody,
) -> TestResult {
    for entry in std::fs::read_dir(catalog_dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), target.join(entry.file_name()))?;
        }
    }
    let units_copy = target.join("units.ron");
    let raw = std::fs::read_to_string(&units_copy)?;
    let marker = format!("slug: \"{host_slug}\",");
    let block = ron::to_string(body)?;
    let edited = raw.replacen(
        &marker,
        &format!("{marker}\n raised_body: Some({block}),"),
        1,
    );
    assert_ne!(edited, raw, "{host_slug} must have an entry in units.ron");
    std::fs::write(&units_copy, edited)?;
    Ok(())
}

/// I-1 (plan `2026-11-28-raised-bubble-mist-pillar` §6, landed by plan
/// `2026-11-30-unit-matte-v2-and-glass-landing` §7 (a)): the shipped catalog raises no archetype,
/// and `RaisedLooks` follows a `raised_body` authored in a catalog copy, and an edit of it, with
/// no recompilation.
#[test]
fn i1_raised_looks_follow_catalog_files_and_shipped_catalog_raises_nothing() -> TestResult {
    use client::raised::RaisedLooks;
    use sim_core::catalog::RuntimeCatalogs;

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let catalog_dir = std::fs::canonicalize(manifest.join("../../assets/catalog"))?;
    let shipped = RuntimeCatalogs::load_from_directory(&catalog_dir)?;
    let shipped_looks = RaisedLooks::from_catalog(&shipped.units);
    for arch in shipped.units.archetypes() {
        assert!(arch.raised_body.is_none(), "{} is raised", arch.slug);
        assert!(!shipped_looks.is_raised(arch.unit_type_id), "{}", arch.slug);
    }

    let fixture: RaisedBodyFixture = ron::from_str(&std::fs::read_to_string(
        manifest.join("tests/data/raised_body_fixture.ron"),
    )?)?;
    let temporary = tempfile::tempdir()?;
    stage_raised_catalog(
        &catalog_dir,
        temporary.path(),
        &fixture.host_slug,
        &fixture.raised_body,
    )?;
    let staged = RuntimeCatalogs::load_from_directory(temporary.path())?;
    let looks = RaisedLooks::from_catalog(&staged.units);
    let host = staged
        .units
        .archetypes()
        .find(|arch| arch.slug == fixture.host_slug)
        .ok_or("fixture host missing from the staged units.ron")?;
    let look = looks
        .get(host.unit_type_id)
        .ok_or("fixture host missing its RaisedLook")?;

    let body = fixture.raised_body;
    let close =
        |actual: f32, authored: sim_types::SimScalar| (actual - authored.to_f32()).abs() < 1e-6;
    assert!(close(look.hover_height, body.hover_height));
    assert!(close(look.glide_radius, body.glide_radius));
    assert!(close(look.drawn_radius, host.drawn_radius()));
    assert!(close(look.pillar.top_radius, body.pillar.top_radius));
    assert!(close(look.pillar.foot_radius, body.pillar.foot_radius));
    assert!(close(look.pillar.spread, body.pillar.spread));
    assert!(close(look.pillar.flow_speed, body.pillar.flow_speed));
    assert!(close(look.pillar.density, body.pillar.density));
    assert!(close(look.pillar.noise_scale, body.pillar.noise_scale));
    assert!(close(look.pillar.lean_seconds, body.pillar.lean_seconds));
    assert!(close(look.pillar.lean_limit, body.pillar.lean_limit));
    assert!(close(look.pillar.ripple_speed, body.pillar.ripple_speed));
    assert!(close(look.muzzle.drop, body.muzzle.drop));
    assert!(close(look.muzzle.reach, body.muzzle.reach));
    let sheet = body.pillar.foot_radius.to_f32() * body.pillar.spread.to_f32();
    assert!((look.sheet_radius - sheet).abs() < 1e-5);

    // Only the archetype that authors the block is raised.
    for arch in staged.units.archetypes() {
        assert_eq!(
            looks.is_raised(arch.unit_type_id),
            arch.raised_body.is_some()
        );
    }

    // Editing the copy's `units.ron` changes RaisedLooks with no recompilation.
    let mut edited_body = body;
    edited_body.hover_height = body.hover_height + body.hover_height / 2;
    let edited = tempfile::tempdir()?;
    stage_raised_catalog(
        &catalog_dir,
        edited.path(),
        &fixture.host_slug,
        &edited_body,
    )?;
    let reloaded = RuntimeCatalogs::load_from_directory(edited.path())?;
    let reloaded_looks = RaisedLooks::from_catalog(&reloaded.units);
    let reloaded_look = reloaded_looks
        .get(host.unit_type_id)
        .ok_or("reloaded fixture host missing its RaisedLook")?;
    assert!(close(reloaded_look.hover_height, edited_body.hover_height));
    assert!(reloaded_look.hover_height > look.hover_height);
    Ok(())
}

/// T-3 of plan `2026-12-16-map-look` (WP4): the client loads the doodad catalog and every
/// baked decal layer from the runtime assets root, as a battle does, into its decal arrays;
/// and every shipped map's decals (its sidecar, if any) load and validate.
#[test]
fn every_decal_layer_loads_into_the_client_arrays_from_the_runtime_root() -> TestResult {
    use asset_baker::doodads::decor::{DecalInstance, DecalLayout, DECAL_SLOTS_PER_CELL};
    use asset_baker::doodads::DoodadCatalog;
    use client::terrain::decals::load_decal_textures;
    use client::terrain::{load_map_decals, TerrainDecals};

    let root = client::resolve_assets_dir();
    let catalog = DoodadCatalog::load_from_assets(&root)?;
    for theme in catalog.themes.values() {
        let layers = theme.decal_layers();
        let decals = layers
            .iter()
            .map(|layer| DecalInstance {
                layer: layer.layer,
                centre: [0.5, 0.5],
                yaw_rad: 0.0,
                side: 1.0,
                opacity: layer.opacity,
                roughness: layer.roughness,
            })
            .collect();
        let input = TerrainDecals {
            theme: theme.clone(),
            layout: DecalLayout {
                width: 1,
                height: 1,
                decals,
                cells: vec![[0; DECAL_SLOTS_PER_CELL]],
            },
        };
        let gpu = load_decal_textures(Some(&input), &root)?;
        let depth = u32::try_from(layers.len())?;
        assert_eq!(
            gpu.albedo.texture_descriptor.size.depth_or_array_layers,
            depth
        );
        assert_eq!(
            gpu.normal.texture_descriptor.size.depth_or_array_layers,
            depth
        );
        assert!(gpu.albedo.texture_descriptor.mip_level_count > 1);
        assert_eq!(gpu.table.texture_descriptor.size.width, depth);
    }
    for entry in std::fs::read_dir(root.join("maps"))? {
        let path = entry?.path();
        if !path.to_string_lossy().ends_with(".scmap.ron") {
            continue;
        }
        let doc = sim_map::map_format::MapFile::load(&path)?.decode()?;
        let site = asset_baker::doodads::site::DecorSite::from_document(&doc);
        load_map_decals(&root, &path, &doc.metadata.theme, &site)?;
    }
    Ok(())
}

/// T-3 of plan `2026-12-16-map-look` (WP5): the client loads every baked sprite layer from the
/// runtime assets root, as a battle does, into one array with a full coverage-preserving mip
/// chain and a covered rectangle per layer; and every shipped map's sprites (its sidecar, if
/// any) load and validate.
#[test]
fn every_sprite_layer_loads_into_the_client_array_from_the_runtime_root() -> TestResult {
    use asset_baker::doodads::sprite_bake::SPRITE_TEXTURE_SIZE;
    use asset_baker::doodads::DoodadCatalog;
    use client::doodads::{load_map_doodads, load_sprite_array};

    let root = client::resolve_assets_dir();
    let catalog = DoodadCatalog::load_from_assets(&root)?;
    for theme in catalog.themes.values() {
        let layers = u32::try_from(theme.sprite_layers().len())?;
        assert!(layers > 0, "a shipped theme has no sprite look");
        let (array, bounds) = load_sprite_array(theme, &root)?;
        let size = array.texture_descriptor.size;
        assert_eq!(
            (size.width, size.height, size.depth_or_array_layers),
            (SPRITE_TEXTURE_SIZE, SPRITE_TEXTURE_SIZE, layers)
        );
        assert_eq!(
            array.texture_descriptor.mip_level_count,
            SPRITE_TEXTURE_SIZE.ilog2() + 1
        );
        // Every mip of every layer is packed: 4 bytes a texel, sides halving to 1.
        let per_layer: usize = (0..array.texture_descriptor.mip_level_count)
            .map(|k| ((SPRITE_TEXTURE_SIZE >> k).max(1) as usize).pow(2) * 4)
            .sum();
        assert_eq!(array.data.len(), per_layer * layers as usize);
        assert_eq!(bounds.len(), layers as usize);
        for b in &bounds {
            assert!(b.u0 < b.u1 && b.v0 < b.v1, "{b:?}");
        }
    }
    for entry in std::fs::read_dir(root.join("maps"))? {
        let path = entry?.path();
        if !path.to_string_lossy().ends_with(".scmap.ron") {
            continue;
        }
        let doc = sim_map::map_format::MapFile::load(&path)?.decode()?;
        let site = asset_baker::doodads::site::DecorSite::from_document(&doc);
        load_map_doodads(&root, &path, &doc.metadata.theme, &site)?;
    }
    Ok(())
}
