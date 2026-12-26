//! Terrain decals on a real GPU (plan `docs/plans/2026-12-16-map-look.md` D-7, WP4's GPU test).
//!
//! # Responsibility
//! Proves on the production `terrain.wgsl`, the shipped baked decal layers and the shipped
//! map, drawn by the real `terrain_preview` binary, that a decal
//! - **keeps its shape on a ramp:** the same decal look, unrotated and at the same scale, lies
//!   once on flat ground and once on a ramp of `showcase_canyon`. Seen straight down
//!   (orthographic, 64 px per unit), the pixels it changes have the same area within
//!   [`AREA_TOLERANCE`] and the same spread along both image axes within [`SPREAD_TOLERANCE`]:
//!   it is projected on world `xz`, so the slope does not stretch it;
//! - **is fogged like the ground:** with every cell shaded at the fog look's fogged level (haze
//!   off, so brightness is measurable), the decal's pixels darken by the same ratio as the same
//!   pixels without the decal, within [`FOG_RATIO_TOLERANCE`], and the decal still shows;
//! - **does not mirror the sun:** seen in perspective from where flat ground reflects the sun into
//!   the camera, no shipped decal is brighter than the ground it lies on by more than
//!   [`GLINT_TOLERANCE`]. A glossy one was a white splat there (playtest 10, T4), and only there,
//!   so it came and went as the camera moved.
//!
//! # How
//! Four child runs, each one GPU child under the harness lock (`support/gpu_run.rs`): decals
//! with and without fog, and the same frames with `--no-decor`. The decal sidecar is written
//! by the test from data: the look is the shipped decal with the crispest matte (most covered
//! texels, fewest partial ones), the ramp cell is a cell whose 3×3 block is all ramp, and the
//! flat cell a cell of the same terrain kind whose 5×5 block is flat ground at one level. No
//! look, map cell or colour is named in code. The sun's test takes two more runs, one close-up of
//! every decal look with and without the decals.
//!
//! # Bars (pre-registered, plan §8 WP4)
//! Area within 2 %; spread within 2 %; fog ratio within 0.02 of the ground's.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

use asset_baker::doodads::decal_bake::coverage;
use asset_baker::doodads::decor::{surface_letter, DecorFile, Placement, DECOR_FORMAT_VERSION};
use asset_baker::doodads::{DoodadCatalog, DoodadLook, DoodadTheme};
use asset_baker::TerrainThemeCatalog;
use bevy::math::{Mat3, Vec2, Vec3};
use client::fog_of_war::look::FogOfWarLook;
use client::resolve_assets_dir;
use image::RgbaImage;
use sim_map::grid::{CellFlags, GameMap};
use sim_map::map_format::MapFile;
use std::path::Path;

/// The map drawn (the preview's default).
const MAP: &str = "maps/showcase_canyon.scmap.ron";
/// Top-down scale of the captures.
const PX_PER_UNIT: f32 = 64.0;
/// Window size of the preview.
const WINDOW: (u32, u32) = (1600, 900);
/// Half side of the measured square around each decal centre, in world units.
const ROI_HALF_UNITS: f32 = 1.4;
/// A pixel belongs to the decal where its luminance change exceeds this share of the 99th
/// percentile change in its region.
const MASK_SHARE: f32 = 0.2;
/// Pre-registered bar: the ramp decal's area within 2 % of the flat one's.
const AREA_TOLERANCE: f32 = 0.02;
/// Pre-registered bar: the spread along each image axis within 2 %.
const SPREAD_TOLERANCE: f32 = 0.02;
/// Pre-registered bar: the decal's fog ratio within this of the ground's.
const FOG_RATIO_TOLERANCE: f32 = 0.02;
/// A decal's mean luminance in the sun's mirror image, over that of the ground it covers: the oil
/// stain that was a white splat had 1.39, the palest matte look (tracks in dust) has 1.17.
const GLINT_TOLERANCE: f32 = 1.25;
/// The preview's close-up camera: its distance from the point it looks at (world units), its pitch
/// below the horizon and half its vertical field of view (degrees).
const CLOSEUP_DISTANCE: f32 = 6.0;
const CLOSEUP_PITCH_DEG: f32 = 55.0;
const CLOSEUP_HALF_FOV_DEG: f32 = 22.5;

/// The decal look with the crispest matte: most texels above half alpha, after removing
/// looks whose partial-alpha share exceeds 3 %.
fn crispest_decal<'a>(theme: &'a DoodadTheme, assets: &Path) -> &'a DoodadLook {
    theme
        .decal_layers()
        .into_iter()
        .filter_map(|layer| {
            let albedo = image::open(assets.join(theme.decal_paths(&layer.look.slug).albedo))
                .expect("the baked decal decodes")
                .to_rgba8();
            let partial = albedo.pixels().filter(|p| p[3] > 25 && p[3] < 230).count() as f32
                / (albedo.width() * albedo.height()) as f32;
            (partial <= 0.03).then(|| (layer.look, coverage(&albedo)))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(look, _)| look)
        .expect("a shipped decal has a crisp matte")
}

/// A cell whose 3×3 block is all ramp and whose kind the look allows.
fn ramp_cell(map: &GameMap, look: &DoodadLook) -> (u32, u32) {
    let is_ramp = |x: u32, y: u32| {
        map.cell(x, y)
            .is_ok_and(|c| c.flags.contains(CellFlags::RAMP))
    };
    (1..map.height() - 1)
        .flat_map(|y| (1..map.width() - 1).map(move |x| (x, y)))
        .find(|&(x, y)| {
            (0..3).all(|dy| (0..3).all(|dx| is_ramp(x + dx - 1, y + dy - 1)))
                && look.surfaces.contains(surface_letter(
                    map.cell(x, y).expect("in bounds").terrain_kind,
                ))
        })
        .expect("the shipped map has a ramp three cells wide the decal may lie on")
}

/// A cell that `allowed` takes (by its place and its surface letter) whose 5×5 block is flat, non-ramp
/// ground of that kind at one level.
fn flat_cell(map: &GameMap, allowed: impl Fn((u32, u32), char) -> bool) -> (u32, u32) {
    (2..map.height() - 2)
        .flat_map(|y| (2..map.width() - 2).map(move |x| (x, y)))
        .find(|&(x, y)| {
            let centre = map.cell(x, y).expect("in bounds");
            let kind = centre.terrain_kind;
            allowed((x, y), surface_letter(kind))
                && (0..5).all(|dy| {
                    (0..5).all(|dx| {
                        map.cell(x + dx - 2, y + dy - 2).is_ok_and(|c| {
                            c.ramp.is_none()
                                && c.cliff_level == centre.cliff_level
                                && c.terrain_kind == kind
                        })
                    })
                })
        })
        .expect("the shipped map has flat ground of an allowed kind")
}

fn placement(look: &str, (x, y): (u32, u32)) -> Placement {
    Placement {
        look: look.to_string(),
        x_64ths: (x * 64 + 32) as i32,
        z_64ths: (y * 64 + 32) as i32,
        yaw_deg: 0,
        scale_pct: 100,
        locked: false,
    }
}

/// One preview run in `pose` (`topdown` or `closeup`) at `centres`, with the shared arguments and
/// `extra`; returns its captures.
fn capture(out: &Path, pose: &str, centres: &[(f32, f32)], extra: &[&str]) -> Vec<RgbaImage> {
    let mut cmd = gpu_run::virtual_gpu_command_on_screen(
        Path::new(env!("CARGO_BIN_EXE_terrain_preview")),
        Some("1600x900x24"),
    );
    cmd.window(WINDOW.0, WINDOW.1);
    cmd.arg("--out").arg(out);
    cmd.arg("--map").arg(MAP);
    cmd.arg("--pose").arg(pose);
    cmd.arg("--topdown-px-per-unit")
        .arg(PX_PER_UNIT.to_string());
    for (x, z) in centres {
        cmd.arg(format!("--{pose}-at")).arg(format!("{x},{z}"));
    }
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.allow_for_hex_tiling_driver_defect();
    cmd.assert_passes_validation("terrain_preview");
    (0..centres.len())
        .map(|i| {
            let path = out.join(format!("{pose}_{i}.png"));
            image::open(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
                .to_rgba8()
        })
        .collect()
}

/// Linear luminance of an sRGB pixel.
fn luminance(p: image::Rgba<u8>) -> f32 {
    let lin = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(p[0]) + 0.7152 * lin(p[1]) + 0.0722 * lin(p[2])
}

/// The pixels of the measured region: a square of `half` pixels to each side of `(cx, cy)`.
fn region((cx, cy): (u32, u32), half: u32) -> Vec<(u32, u32)> {
    (cy - half..cy + half)
        .flat_map(|y| (cx - half..cx + half).map(move |x| (x, y)))
        .collect()
}

/// The decal's pixels: where the luminance change from `without` to `with` exceeds
/// [`MASK_SHARE`] of the 99th percentile change in the region `pixels`.
fn decal_mask(with: &RgbaImage, without: &RgbaImage, pixels: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let change = |&(x, y): &(u32, u32)| {
        (luminance(*with.get_pixel(x, y)) - luminance(*without.get_pixel(x, y))).abs()
    };
    let mut changes: Vec<f32> = pixels.iter().map(change).collect();
    changes.sort_by(f32::total_cmp);
    let p99 = changes[changes.len() * 99 / 100];
    assert!(p99 > 0.01, "the decal changes nothing (p99 {p99})");
    pixels
        .into_iter()
        .filter(|p| change(p) > MASK_SHARE * p99)
        .collect()
}

/// Area (pixels) and the standard deviation of the mask along x and y.
fn shape(mask: &[(u32, u32)]) -> (f32, f32, f32) {
    let n = mask.len() as f32;
    let mean = |f: fn(&(u32, u32)) -> f32| mask.iter().map(f).sum::<f32>() / n;
    let (mx, my) = (mean(|p| p.0 as f32), mean(|p| p.1 as f32));
    let sx = (mask.iter().map(|p| (p.0 as f32 - mx).powi(2)).sum::<f32>() / n).sqrt();
    let sy = (mask.iter().map(|p| (p.1 as f32 - my).powi(2)).sum::<f32>() / n).sqrt();
    (n, sx, sy)
}

/// Mean linear luminance of `img` over `mask`.
fn mean_luminance(img: &RgbaImage, mask: &[(u32, u32)]) -> f32 {
    mask.iter()
        .map(|&(x, y)| luminance(*img.get_pixel(x, y)))
        .sum::<f32>()
        / mask.len() as f32
}

#[test]
fn a_decal_keeps_its_shape_on_a_ramp_and_takes_the_fog_like_the_ground() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let assets = resolve_assets_dir();
    let doc = MapFile::load(&assets.join(MAP))
        .and_then(|f| f.decode())
        .expect("the shipped map decodes");
    let map = doc.to_game_map().expect("the shipped map converts");
    let catalog = DoodadCatalog::load_from_assets(&assets).expect("the doodad catalog loads");
    let theme_slug = doc.metadata.theme.clone();
    let theme = catalog
        .theme(&theme_slug)
        .expect("the map's theme has doodads");
    let look = crispest_decal(theme, &assets);
    let ramp = ramp_cell(&map, look);
    let ramp_kind = surface_letter(map.cell(ramp.0, ramp.1).expect("in bounds").terrain_kind);
    let flat = flat_cell(&map, |_, kind| kind == ramp_kind);

    let dir = tempfile::tempdir().expect("temp dir");
    let decor = dir.path().join("decals.decor.ron");
    let file = DecorFile {
        format_version: DECOR_FORMAT_VERSION,
        theme: theme_slug,
        scatter: None,
        placements: vec![placement(&look.slug, flat), placement(&look.slug, ramp)],
    };
    std::fs::write(&decor, file.to_ron().expect("serialises")).expect("writes");
    let centre = |(x, y): (u32, u32)| (x as f32 + 0.5, y as f32 + 0.5);
    let centres = [centre(flat), centre(ramp)];
    let decor_arg = decor.to_string_lossy().into_owned();
    let fogged = FogOfWarLook::load(&assets)
        .expect("the fog look loads")
        .params()
        .fogged
        .x;
    let level = ((fogged * 255.0).round() as u8).to_string();

    let run = |name: &str, extra: &[&str]| {
        let out = dir.path().join(name);
        std::fs::create_dir_all(&out).expect("creates");
        let shots = capture(&out, "topdown", &centres, extra);
        <[RgbaImage; 2]>::try_from(shots).expect("one capture a centre")
    };
    let [flat_on, ramp_on] = run("on", &["--decor", &decor_arg]);
    let [flat_off, ramp_off] = run("off", &["--no-decor"]);
    let [flat_fog_on, _] = run("fog_on", &["--decor", &decor_arg, "--fog-level", &level]);
    let [flat_fog_off, _] = run("fog_off", &["--no-decor", "--fog-level", &level]);

    let measured = || {
        let half = (ROI_HALF_UNITS * PX_PER_UNIT) as u32;
        region((WINDOW.0 / 2, WINDOW.1 / 2), half)
    };
    let flat_mask = decal_mask(&flat_on, &flat_off, measured());
    let ramp_mask = decal_mask(&ramp_on, &ramp_off, measured());
    let (flat_area, flat_sx, flat_sy) = shape(&flat_mask);
    let (ramp_area, ramp_sx, ramp_sy) = shape(&ramp_mask);
    eprintln!(
        "decal '{}' flat cell {flat:?}: area {flat_area} px, spread ({flat_sx:.2}, {flat_sy:.2}); \
         ramp cell {ramp:?}: area {ramp_area} px, spread ({ramp_sx:.2}, {ramp_sy:.2})",
        look.slug
    );
    let rel = |a: f32, b: f32| (a - b).abs() / b;
    assert!(
        rel(ramp_area, flat_area) <= AREA_TOLERANCE,
        "the ramp decal's area {ramp_area} differs from the flat one's {flat_area} by more than 2 %"
    );
    assert!(
        rel(ramp_sx, flat_sx) <= SPREAD_TOLERANCE && rel(ramp_sy, flat_sy) <= SPREAD_TOLERANCE,
        "the ramp decal is stretched: spread ({ramp_sx}, {ramp_sy}) vs ({flat_sx}, {flat_sy})"
    );

    let decal_ratio =
        mean_luminance(&flat_fog_on, &flat_mask) / mean_luminance(&flat_on, &flat_mask);
    let ground_ratio =
        mean_luminance(&flat_fog_off, &flat_mask) / mean_luminance(&flat_off, &flat_mask);
    eprintln!("fog ratio: decal {decal_ratio:.4}, ground {ground_ratio:.4} (level {level})");
    assert!(
        ground_ratio < 0.9,
        "the fog does not darken the ground ({ground_ratio})"
    );
    assert!(
        (decal_ratio - ground_ratio).abs() <= FOG_RATIO_TOLERANCE,
        "the decal is fogged by {decal_ratio}, the ground by {ground_ratio}"
    );
    let visible = mean_luminance(&flat_on, &flat_mask) - mean_luminance(&flat_off, &flat_mask);
    let fogged_visible =
        mean_luminance(&flat_fog_on, &flat_mask) - mean_luminance(&flat_fog_off, &flat_mask);
    assert!(
        fogged_visible.abs() >= 0.5 * ground_ratio * visible.abs(),
        "the decal vanishes in the fog: {fogged_visible} against {visible} unfogged"
    );
}

/// Where the close-up camera stands when flat ground at the origin mirrors the sun into it: the
/// offset of the point it looks at (world `x` and `z`), and the pixel the origin is drawn at with
/// the scale there, in pixels per world unit.
fn mirror_view(sun_azimuth_deg: f32, sun_elevation_deg: f32) -> (Vec2, (u32, u32), f32) {
    // The sun's light travels along -z turned by its elevation and azimuth; the ground turns the
    // height around and keeps the rest.
    let travels = Mat3::from_rotation_y(sun_azimuth_deg.to_radians())
        * Mat3::from_rotation_x(-sun_elevation_deg.to_radians())
        * Vec3::NEG_Z;
    let mirrored = travels * Vec3::new(1.0, -1.0, 1.0);
    let camera_from_target = Mat3::from_rotation_x(-CLOSEUP_PITCH_DEG.to_radians())
        * Vec3::new(0.0, 0.0, CLOSEUP_DISTANCE);
    let camera = mirrored * (camera_from_target.y / mirrored.y);
    let target = camera - camera_from_target;
    let forward = -camera_from_target.normalize();
    let up = Vec3::X.cross(forward);
    let depth = forward.dot(-camera);
    let scale = WINDOW.1 as f32 / 2.0 / CLOSEUP_HALF_FOV_DEG.to_radians().tan() / depth;
    let x = WINDOW.0 as f32 / 2.0 - camera.x * scale;
    let y = WINDOW.1 as f32 / 2.0 + up.dot(camera) * scale;
    (Vec2::new(target.x, target.z), (x as u32, y as u32), scale)
}

#[test]
fn no_decal_outshines_its_ground_in_the_suns_mirror_image() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let assets = resolve_assets_dir();
    let doc = MapFile::load(&assets.join(MAP))
        .and_then(|f| f.decode())
        .expect("the shipped map decodes");
    let map = doc.to_game_map().expect("the shipped map converts");
    let theme_slug = doc.metadata.theme.clone();
    let lighting = TerrainThemeCatalog::load(&assets.join("catalog/terrain_themes.ron"))
        .expect("the terrain themes load")
        .get(&theme_slug)
        .expect("the map's theme exists")
        .lighting
        .clone();
    let catalog = DoodadCatalog::load_from_assets(&assets).expect("the doodad catalog loads");
    let theme = catalog
        .theme(&theme_slug)
        .expect("the map's theme has doodads");
    let (offset, pixel, scale) = mirror_view(lighting.sun_azimuth_deg, lighting.sun_elevation_deg);

    // Every look on flat ground of its own, away from the others.
    let looks: Vec<&DoodadLook> = theme.decal_layers().into_iter().map(|l| l.look).collect();
    let mut cells: Vec<(u32, u32)> = Vec::new();
    for look in &looks {
        let cell = flat_cell(&map, |(x, y), kind| {
            look.surfaces.contains(kind)
                && cells
                    .iter()
                    .all(|&(a, b)| a.abs_diff(x).max(b.abs_diff(y)) >= 5)
        });
        cells.push(cell);
    }
    let dir = tempfile::tempdir().expect("temp dir");
    let decor = dir.path().join("decals.decor.ron");
    let file = DecorFile {
        format_version: DECOR_FORMAT_VERSION,
        theme: theme_slug,
        scatter: None,
        placements: looks
            .iter()
            .zip(&cells)
            .map(|(look, &cell)| placement(&look.slug, cell))
            .collect(),
    };
    std::fs::write(&decor, file.to_ron().expect("serialises")).expect("writes");
    let targets: Vec<(f32, f32)> = cells
        .iter()
        .map(|&(x, y)| (x as f32 + 0.5 + offset.x, y as f32 + 0.5 + offset.y))
        .collect();
    let run = |name: &str, extra: &[&str]| {
        let out = dir.path().join(name);
        std::fs::create_dir_all(&out).expect("creates");
        capture(&out, "closeup", &targets, extra)
    };
    let with = run("on", &["--decor", &decor.to_string_lossy()]);
    let without = run("off", &["--no-decor"]);

    let mut outshining = Vec::new();
    for (i, look) in looks.iter().enumerate() {
        let half = (0.5 * look.footprint_units * scale) as u32;
        let mask = decal_mask(&with[i], &without[i], region(pixel, half));
        let decal = mean_luminance(&with[i], &mask);
        let ground = mean_luminance(&without[i], &mask);
        eprintln!(
            "'{}' at {:?}: luminance {decal:.3}, its ground {ground:.3}",
            look.slug, cells[i]
        );
        if decal > GLINT_TOLERANCE * ground {
            outshining.push((look.slug.as_str(), decal, ground));
        }
    }
    assert!(
        outshining.is_empty(),
        "brighter than the ground they lie on (look, luminance, ground): {outshining:?}"
    );
}
