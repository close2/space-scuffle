//! End-to-end GPU pixel verification for natural soap-film glass (plan
//! `docs/plans/2026-11-28-natural-soap-film-glass.md` §6.3, G-1 and G-3).
//!
//! # Responsibility
//! Re-executes this binary as an offscreen GPU child through [`gpu_run`], booting the production
//! client on real terrain, real `BubbleOpticsPlugin`, real `BubbleDomeMaterialPlugin` and real
//! `bubble_dome.wgsl`:
//! - **G-1 (`clear_glass`):** Bakes an in-memory 512x512 fixture atlas with `asset_baker::matte`
//!   using `assets/catalog/media_style.ron` (zero assets under `assets/`), places it over a
//!   bright flat terrain patch, and verifies that pixels inside the disc where `alpha = 0` show
//!   the terrain (high correlation with an empty-terrain capture, no dark studio disc) while the
//!   opaque unit core covers the terrain.
//! - **G-3 (`film_color_spread_and_slow_movement`):** Verifies that the rim band shows
//!   wavelength-dependent interference colour (`FLAG_FRESNEL` vs plain Schlick) and that the
//!   3D swirl pattern moves slowly (`0.4 s` shots differ measurably; `8` frames at 60 Hz differ
//!   little).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_battle.rs"]
mod gpu_battle;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

use std::path::{Path, PathBuf};
use std::time::Duration;

use asset_baker::matte::{matte_state, MatteOutcome};
use asset_baker::prompts::MediaStyle;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::time::TimeUpdateStrategy;
use client::bubble_shader::{
    BubbleDomeMaterial, BubbleInstance, BubbleSharedMeshes, BubbleUniformGpu,
    DEFAULT_FEATURE_FLAGS, FLAG_FRESNEL,
};
use client::flipbook_clock::FlipbookLanes;
use client::indicators::{
    GlassShadowMarker, GlassShadowMaterial, GlassShadowPose, IndicatorAssets, SHADOW_LIFT,
};
use client::player_presentation::PlayerPalette;
use client::runtime_battle::DEFAULT_BATTLE_SCENARIO;
use client::{LabState, RtsCamera};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use sim_core::SimWorld;
use sim_map::grid::{CellFlags, TerrainKind};
use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
use sim_types::{BubbleRenderInstance, EntityId, PlayerId, UnitTypeId};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SIZE: UVec2 = UVec2::new(800, 600);
const CAMERA_DISTANCE: f32 = 7.5;
const CAMERA_SETTLE_FRAMES: usize = 24;
const SCENE_SETTLE_FRAMES: usize = 4;
const PROBE_RADIUS: f32 = 1.0;

const CHILD_TEST: &str = "soap_film_gpu_child";
const SHADOW_CHILD_TEST: &str = "glass_shadow_gpu_child";
const OUT_VAR: &str = "SPACE_SCUFFLE_SOAP_FILM_OUT";
const REPORT_FILE: &str = "soap_film_report.ron";
const SHADOW_REPORT_FILE: &str = "glass_shadow_report.ron";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Report {
    centre_px: [f32; 2],
    radius_px: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ShadowReport {
    shadow_centre_px: [f32; 2],
    shadow_radius_px: f32,
}

#[test]
fn clear_glass_and_soap_film_swirl_match_spec() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(OUT_VAR, directory.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("soap film gpu");

    let report: Report = ron::from_str(&std::fs::read_to_string(
        directory.path().join(REPORT_FILE),
    )?)?;
    let load = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let empty = load("empty")?;
    let matted = load("matted_t0")?;
    let short = load("matted_short")?;
    let later = load("matted_04s")?;
    let plain = load("matted_no_fresnel")?;

    let clear_pixels = annulus_pixels(&empty, report.centre_px, report.radius_px, 0.64, 0.80);
    let core_pixels = annulus_pixels(&empty, report.centre_px, report.radius_px, 0.0, 0.22);
    let rim_pixels = annulus_pixels(&empty, report.centre_px, report.radius_px, 0.85, 0.96);
    eprintln!(
        "report={report:?}, empty_size=({}, {}), clear={}, core={}, rim={}, empty_center={:?}, matted_center={:?}",
        empty.width(),
        empty.height(),
        clear_pixels.len(),
        core_pixels.len(),
        rim_pixels.len(),
        empty.get_pixel(
            (report.centre_px[0] as u32).min(empty.width() - 1),
            (report.centre_px[1] as u32).min(empty.height() - 1),
        ).0,
        matted.get_pixel(
            (report.centre_px[0] as u32).min(matted.width() - 1),
            (report.centre_px[1] as u32).min(matted.height() - 1),
        ).0,
    );
    assert!(clear_pixels.len() > 200, "clear annulus on screen");
    assert!(core_pixels.len() > 80, "opaque core on screen");
    assert!(rim_pixels.len() > 200, "film rim on screen");

    // G-1: clear glass transmits the bright terrain with high correlation and no dark disc.
    let corr = luma_correlation(&empty, &matted, &clear_pixels);
    let luma_ratio = mean_luma(&matted, &clear_pixels) / mean_luma(&empty, &clear_pixels).max(1.0);
    let core_diff = mean_abs_diff(&empty, &matted, &core_pixels);
    eprintln!(
        "G-1 clear glass: corr={corr:.3}, luma_ratio={luma_ratio:.3}, core_diff={core_diff:.2}"
    );
    assert!(
        corr >= 0.85,
        "G-1 clear-glass annulus must follow underlying terrain (corr={corr:.3})"
    );
    assert!(
        luma_ratio >= 0.80,
        "G-1 clear-glass annulus must not dim into a dark disc (ratio={luma_ratio:.3})"
    );
    assert!(
        core_diff >= 15.0,
        "G-1 opaque unit core must cover terrain (core_diff={core_diff:.2})"
    );

    // G-3: thin-film interference shows RGB wavelength spread above plain Schlick and moves slowly.
    let film_spread = mean_delta_spread(&matted, &empty, &rim_pixels);
    let schlick_spread = mean_delta_spread(&plain, &empty, &rim_pixels);
    let diff_short = mean_abs_diff(&matted, &short, &rim_pixels);
    let diff_04s = mean_abs_diff(&matted, &later, &rim_pixels);
    eprintln!(
        "G-3 soap film: film_spread={film_spread:.2}, schlick_spread={schlick_spread:.2}, \
         diff_8frames={diff_short:.2}, diff_0.4s={diff_04s:.2}"
    );
    assert!(
        film_spread >= 4.0,
        "G-3 rim must exhibit wavelength-dependent channel spread (got {film_spread:.2})"
    );
    assert!(
        film_spread > schlick_spread + 1.5,
        "G-3 film spread ({film_spread:.2}) must exceed plain Schlick ({schlick_spread:.2})"
    );
    assert!(
        diff_04s > 0.15,
        "G-3 soap-film swirl must evolve over 0.4 s (diff={diff_04s:.3})"
    );
    assert!(
        diff_short < 10.0 && diff_short <= diff_04s * 1.35 + 0.5,
        "G-3 swirl movement must be slow (8 frames={diff_short:.2}, 0.4 s={diff_04s:.2})"
    );
    Ok(())
}

/// Bakes a 512x512 test-only fixture atlas with `asset_baker::matte` using `media_style.ron`.
fn bake_matted_fixture_atlas(assets_dir: &Path) -> Image {
    let style = MediaStyle::load(assets_dir).expect("invariant: shipped media_style.ron loads");
    let edge = 512_u32;
    let mut frames: Vec<RgbaImage> = (0..3)
        .map(|_| {
            let mut img = RgbaImage::from_pixel(edge, edge, Rgba([11, 16, 27, 255]));
            let half = edge as f32 * 0.5;
            for y in 0..edge {
                for x in 0..edge {
                    let dx = (x as f32 + 0.5 - half) / half;
                    let dy = (y as f32 + 0.5 - half) / half;
                    let r = dx.hypot(dy);
                    if (0.08..=0.28).contains(&r) {
                        img.put_pixel(x, y, Rgba([235, 175, 80, 255]));
                    }
                }
            }
            img
        })
        .collect();

    let record = matte_state(&mut frames, &style.matte, "soap_film_fixture", "Idle", true)
        .expect("invariant: fixture matte succeeds");
    assert!(
        matches!(record.outcome, MatteOutcome::Matted { .. }),
        "fixture must pass matte quality gate: {record:?}"
    );
    assert_eq!(
        frames[0].get_pixel(32, 32).0[3],
        0,
        "outer backdrop must be α = 0"
    );
    assert_eq!(
        frames[0].get_pixel(256, 256).0[3],
        255,
        "enclosed dark core must remain α = 255"
    );

    let mut atlas = Image::new(
        Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        frames[0].as_raw().clone(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    atlas.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    atlas
}

fn find_flat_plateau(world: &SimWorld) -> Vec2 {
    let p0_anchor = world
        .entities
        .values()
        .find(|e| e.owner == PlayerId(0))
        .map(|e| Vec2::new(e.position.x.to_f32(), e.position.y.to_f32()))
        .expect("player 0 has a starting unit");
    let map = &world.map;
    let mut best: Option<(f32, Vec2)> = None;
    for cy in 10..map.height().saturating_sub(10) {
        for cx in 10..map.width().saturating_sub(10) {
            let Ok(origin) = map.cell(cx, cy) else {
                continue;
            };
            let level = origin.cliff_level;
            let flat = (-3..=3_i32).all(|dy| {
                (-3..=3_i32).all(|dx| {
                    let x = (cx as i32 + dx) as u32;
                    let y = (cy as i32 + dy) as u32;
                    map.cell(x, y).is_ok_and(|c| {
                        c.terrain_kind != TerrainKind::Abyss
                            && c.cliff_level == level
                            && map.ramp_profile(x, y).is_none()
                            && c.flags.contains(CellFlags::GROUND_PATHABLE)
                            && !c.flags.intersects(
                                CellFlags::OCCUPIED_BY_STRUCTURE
                                    | CellFlags::OCCUPIED_BY_RESOURCE
                                    | CellFlags::UNPASSABLE_CLIFF,
                            )
                    })
                })
            });
            if !flat {
                continue;
            }
            let pos = Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5);
            let clear = world.entities.values().all(|entity| {
                let p = Vec2::new(entity.position.x.to_f32(), entity.position.y.to_f32());
                p.distance(pos) > 4.5
            });
            if clear {
                let dist = pos.distance(p0_anchor);
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, pos));
                }
            }
        }
    }
    best.map(|(_, pos)| pos)
        .expect("invariant: map has a clear 7x7 plateau near player 0")
}

fn annulus_pixels(
    img: &image::RgbImage,
    centre: [f32; 2],
    radius: f32,
    r_min: f32,
    r_max: f32,
) -> Vec<(u32, u32)> {
    let min_x = (centre[0] - radius * r_max).floor().max(0.0) as u32;
    let max_x = ((centre[0] + radius * r_max).ceil() as u32).min(img.width().saturating_sub(1));
    let min_y = (centre[1] - radius * r_max).floor().max(0.0) as u32;
    let max_y = ((centre[1] + radius * r_max).ceil() as u32).min(img.height().saturating_sub(1));
    let mut out = Vec::new();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let r = (x as f32 + 0.5 - centre[0]).hypot(y as f32 + 0.5 - centre[1]) / radius;
            if r >= r_min && r <= r_max {
                out.push((x, y));
            }
        }
    }
    out
}

fn pixel_luma(rgb: [u8; 3]) -> f64 {
    0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])
}

fn mean_luma(img: &image::RgbImage, pixels: &[(u32, u32)]) -> f64 {
    let sum: f64 = pixels
        .iter()
        .map(|&(x, y)| pixel_luma(img.get_pixel(x, y).0))
        .sum();
    sum / pixels.len() as f64
}

fn luma_correlation(a: &image::RgbImage, b: &image::RgbImage, pixels: &[(u32, u32)]) -> f64 {
    let mean_a = mean_luma(a, pixels);
    let mean_b = mean_luma(b, pixels);
    let (mut cross, mut var_a, mut var_b) = (0.0, 0.0, 0.0);
    for &(x, y) in pixels {
        let da = pixel_luma(a.get_pixel(x, y).0) - mean_a;
        let db = pixel_luma(b.get_pixel(x, y).0) - mean_b;
        cross += da * db;
        var_a += da * da;
        var_b += db * db;
    }
    cross / (var_a * var_b).sqrt().max(f64::EPSILON)
}

fn mean_abs_diff(a: &image::RgbImage, b: &image::RgbImage, pixels: &[(u32, u32)]) -> f64 {
    let sum: f64 = pixels
        .iter()
        .map(|&(x, y)| {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            (f64::from(p[0].abs_diff(q[0]))
                + f64::from(p[1].abs_diff(q[1]))
                + f64::from(p[2].abs_diff(q[2])))
                / 3.0
        })
        .sum();
    sum / pixels.len() as f64
}

fn mean_delta_spread(a: &image::RgbImage, base: &image::RgbImage, pixels: &[(u32, u32)]) -> f64 {
    let sum: f64 = pixels
        .iter()
        .map(|&(x, y)| {
            let (p, q) = (a.get_pixel(x, y).0, base.get_pixel(x, y).0);
            let dr = f64::from(p[0].abs_diff(q[0]));
            let dg = f64::from(p[1].abs_diff(q[1]));
            let db = f64::from(p[2].abs_diff(q[2]));
            dr.max(dg).max(db) - dr.min(dg).min(db)
        })
        .sum();
    sum / pixels.len() as f64
}

#[test]
#[ignore = "launched by the parent test through gpu_run, offscreen"]
fn soap_film_gpu_child() {
    let directory = PathBuf::from(std::env::var_os(OUT_VAR).expect("OUT_VAR must be set"));
    let mut harness = gpu_battle::boot_on_gpu(DEFAULT_BATTLE_SCENARIO, SIZE);
    gpu_battle::ready(&mut harness);
    gpu_battle::run_ticks(&mut harness, 2);

    let spot = find_flat_plateau(harness.world());
    let ground_y = harness
        .world()
        .map
        .cell(spot.x as u32, spot.y as u32)
        .expect("flat plateau cell")
        .cliff_level
        .height_f32();
    {
        let world = harness.app.world_mut();
        let mut cam = world.query::<&mut RtsCamera>().single_mut(world);
        cam.target = spot;
        cam.distance = CAMERA_DISTANCE;
        world.resource_mut::<LabState>().opt_smog_volume = false;
    }
    harness.step(CAMERA_SETTLE_FRAMES);
    gpu_battle::capture(&mut harness, &directory, "empty");

    let fixture = bake_matted_fixture_atlas(&battle_harness::assets());
    let centre = Vec3::new(spot.x, ground_y + PROBE_RADIUS, spot.y);
    let (mat_handle, cam_right) = {
        let world = harness.app.world_mut();
        let team_color = world
            .resource::<PlayerPalette>()
            .preview_style(PlayerId(0))
            .expect("player 0 palette")
            .linear;
        let mesh = world.resource::<BubbleSharedMeshes>().sphere_mesh.clone();
        let tex = world.resource_mut::<Assets<Image>>().add(fixture);
        let uniform = BubbleUniformGpu {
            team_color,
            radius: PROBE_RADIUS,
            feature_flags: DEFAULT_FEATURE_FLAGS,
            ..default()
        }
        .with_flipbook_lanes(FlipbookLanes::fixed(0));
        let mat = world
            .resource_mut::<Assets<BubbleDomeMaterial>>()
            .add(BubbleDomeMaterial::new(uniform, Some(tex)));
        world.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(centre).with_scale(Vec3::splat(PROBE_RADIUS)),
            NotShadowCaster,
        ));
        let mut cam_q = world.query_filtered::<&GlobalTransform, With<RtsCamera>>();
        let cam_right = *cam_q.single(world).right();
        (mat, cam_right)
    };
    let c_px = harness.screen_position(centre);
    let e_px = harness.screen_position(centre + cam_right * PROBE_RADIUS);
    let centre_px = [c_px.x, c_px.y];
    let radius_px = c_px.distance(e_px);

    harness.step(SCENE_SETTLE_FRAMES);
    gpu_battle::capture(&mut harness, &directory, "matted_t0");

    // Advance 8 frames at 60 Hz (~0.133 s) and then to 0.40 s total from t0.
    harness
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
            16_666_667,
        )));
    harness.step(8);
    gpu_battle::capture(&mut harness, &directory, "matted_short");

    harness.step(16);
    gpu_battle::capture(&mut harness, &directory, "matted_04s");

    {
        let mut materials = harness
            .app
            .world_mut()
            .resource_mut::<Assets<BubbleDomeMaterial>>();
        if let Some(mat) = materials.get_mut(&mat_handle) {
            mat.uniform.feature_flags &= !FLAG_FRESNEL;
        }
    }
    harness.step(SCENE_SETTLE_FRAMES);
    gpu_battle::capture(&mut harness, &directory, "matted_no_fresnel");

    let report = Report {
        centre_px,
        radius_px,
    };
    std::fs::write(
        directory.join(REPORT_FILE),
        ron::to_string(&report).expect("serialize report"),
    )
    .expect("write report");
}

fn srgb_to_linear_channel(u: u8) -> f64 {
    let c = f64::from(u) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_luma(rgb: [u8; 3]) -> f64 {
    0.2126 * srgb_to_linear_channel(rgb[0])
        + 0.7152 * srgb_to_linear_channel(rgb[1])
        + 0.0722 * srgb_to_linear_channel(rgb[2])
}

fn mean_linear_luma(img: &image::RgbImage, pixels: &[(u32, u32)]) -> f64 {
    let sum: f64 = pixels
        .iter()
        .map(|&(x, y)| linear_luma(img.get_pixel(x, y).0))
        .sum();
    sum / pixels.len() as f64
}

/// G-5 (plan `docs/plans/2026-11-28-natural-soap-film-glass.md` §6.3):
/// Verifies on the real GPU that the glass-shadow decal darkens at most 35% at its projected
/// centre, brightens a focusing ring at `0.6 R`, and fades monotonically with `driven.z`.
#[test]
fn glass_shadow_matches_spec() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", SHADOW_CHILD_TEST]);
    command.env(OUT_VAR, directory.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("glass shadow gpu");

    let report: ShadowReport = ron::from_str(&std::fs::read_to_string(
        directory.path().join(SHADOW_REPORT_FILE),
    )?)?;
    let load = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let empty = load("shadow_empty")?;
    let full = load("shadow_full")?;
    let half = load("shadow_half")?;
    let zero = load("shadow_zero")?;

    let centre_pixels = annulus_pixels(
        &empty,
        report.shadow_centre_px,
        report.shadow_radius_px,
        0.0,
        0.15,
    );
    let ring_pixels = annulus_pixels(
        &empty,
        report.shadow_centre_px,
        report.shadow_radius_px,
        0.52,
        0.68,
    );
    assert!(
        centre_pixels.len() > 30,
        "projected shadow centre on screen"
    );
    assert!(ring_pixels.len() > 120, "0.6 R caustic ring on screen");

    let empty_centre_lin = mean_linear_luma(&empty, &centre_pixels).max(1e-6);
    let full_centre_lin = mean_linear_luma(&full, &centre_pixels) / empty_centre_lin;
    let half_centre_lin = mean_linear_luma(&half, &centre_pixels) / empty_centre_lin;

    let empty_centre_srgb = mean_luma(&empty, &centre_pixels).max(1.0);
    let full_centre_srgb = mean_luma(&full, &centre_pixels) / empty_centre_srgb;

    let empty_ring_lin = mean_linear_luma(&empty, &ring_pixels).max(1e-6);
    let full_ring_lin = mean_linear_luma(&full, &ring_pixels) / empty_ring_lin;
    let half_ring_lin = mean_linear_luma(&half, &ring_pixels) / empty_ring_lin;

    let zero_centre_diff = mean_abs_diff(&empty, &zero, &centre_pixels);
    let zero_ring_diff = mean_abs_diff(&empty, &zero, &ring_pixels);
    eprintln!(
        "G-5 glass shadow: centre_lin_ratio(full={full_centre_lin:.3}, half={half_centre_lin:.3}), \
         centre_srgb_ratio={full_centre_srgb:.3}, \
         ring_lin_ratio(full={full_ring_lin:.3}, half={half_ring_lin:.3}), \
         zero_diff=(centre={zero_centre_diff:.2}, ring={zero_ring_diff:.2})"
    );

    assert!(
        full_centre_lin < 0.92,
        "G-5 shadow centre must darken terrain (lin_ratio={full_centre_lin:.3})"
    );
    assert!(
        full_centre_lin >= 0.63 && full_centre_srgb >= 0.65,
        "G-5 shadow centre must darken at most 35% (lin={full_centre_lin:.3}, srgb={full_centre_srgb:.3})"
    );
    assert!(
        full_ring_lin > 1.03,
        "G-5 caustic ring at 0.6 R must brighten terrain (lin_ratio={full_ring_lin:.3})"
    );
    assert!(
        half_centre_lin > full_centre_lin + 0.03 && half_centre_lin < 0.97,
        "G-5 centre darkening must fade at driven.z=0.5 (full={full_centre_lin:.3}, half={half_centre_lin:.3})"
    );
    assert!(
        half_ring_lin < full_ring_lin - 0.01 && half_ring_lin > 1.0,
        "G-5 caustic ring must fade at driven.z=0.5 (full={full_ring_lin:.3}, half={half_ring_lin:.3})"
    );
    assert!(
        zero_centre_diff < 2.0 && zero_ring_diff < 2.0,
        "G-5 driven.z=1.0 must fade decal away (centre={zero_centre_diff:.2}, ring={zero_ring_diff:.2})"
    );
    Ok(())
}

#[test]
#[ignore = "launched by the parent test through gpu_run, offscreen"]
fn glass_shadow_gpu_child() {
    let directory = PathBuf::from(std::env::var_os(OUT_VAR).expect("OUT_VAR must be set"));
    let mut harness = gpu_battle::boot_on_gpu(DEFAULT_BATTLE_SCENARIO, SIZE);
    gpu_battle::ready(&mut harness);
    gpu_battle::run_ticks(&mut harness, 2);

    let spot = find_flat_plateau(harness.world());
    let ground_y = harness
        .world()
        .map
        .cell(spot.x as u32, spot.y as u32)
        .expect("flat plateau cell")
        .cliff_level
        .height_f32();
    {
        let world = harness.app.world_mut();
        let mut cam = world.query::<&mut RtsCamera>().single_mut(world);
        cam.target = spot + Vec2::new(0.8, 0.8);
        cam.distance = 9.0;
        world.resource_mut::<LabState>().opt_smog_volume = false;
    }
    harness.step(CAMERA_SETTLE_FRAMES);
    gpu_battle::capture(&mut harness, &directory, "shadow_empty");

    let fixture = bake_matted_fixture_atlas(&battle_harness::assets());
    let elevation = 1.6_f32;
    let instance = BubbleRenderInstance {
        entity_id: EntityId(99_001),
        shape: ShapeKind::UnitSphere,
        silhouette: SilhouetteClass::LightProngs,
        unit_type: UnitTypeId(1),
        owner: PlayerId(0),
        world_pos: [spot.x, spot.y, ground_y + elevation],
        ground_z: ground_y,
        radius: PROBE_RADIUS,
        velocity: [0.0, 0.0],
        heading_angle_rad: 0.0,
        aim_angle_rad: 0.0,
        is_attacking: false,
        weapon_visual: WeaponVisualKind::Hitscan,
        attack_target_pos: None,
        anim_state: AnimState::Idle,
        attack_swing: None,
        hp_ratio: 1.0,
        shield_ratio: 1.0,
        shield_hit_flash: 0.0,
        hull_hit_angle_rad: 0.0,
        hull_hit_flash: 0.0,
        build_or_queue_progress: None,
        selected: false,
        concealment: sim_types::Concealment::None,
        speed_boosted: false,
        stance: sim_types::StanceView::default(),
        status: sim_types::StatusFlags::default(),
        construction_hp_ratio: None,
        barrier_ratio: 0.0,
        housed: false,
    };
    let centre = Vec3::new(spot.x, ground_y + elevation + PROBE_RADIUS, spot.y);
    let (mat_handle, shadow_child, cam_right) = {
        let world = harness.app.world_mut();
        let team_color = world
            .resource::<PlayerPalette>()
            .preview_style(PlayerId(0))
            .expect("player 0 palette")
            .linear;
        let mesh = world.resource::<BubbleSharedMeshes>().sphere_mesh.clone();
        let plane_mesh = world
            .resource::<IndicatorAssets>()
            .selection_plane_mesh
            .clone();
        let tex = world.resource_mut::<Assets<Image>>().add(fixture);
        let uniform = BubbleUniformGpu {
            team_color,
            radius: PROBE_RADIUS,
            feature_flags: DEFAULT_FEATURE_FLAGS,
            ..default()
        }
        .with_flipbook_lanes(FlipbookLanes::fixed(0));
        let mat = world
            .resource_mut::<Assets<BubbleDomeMaterial>>()
            .add(BubbleDomeMaterial::new(uniform, Some(tex)));
        let shadow_pose = GlassShadowPose::of(&instance, Vec3::Y, 1.0, true);
        let shadow_mat = world
            .resource_mut::<Assets<GlassShadowMaterial>>()
            .add(GlassShadowMaterial {
                uniform: shadow_pose.uniform,
            });
        let child = world
            .spawn((
                Mesh3d(plane_mesh),
                MeshMaterial3d(shadow_mat),
                shadow_pose.transform,
                shadow_pose.visibility,
                GlassShadowMarker,
            ))
            .id();
        let parent = world
            .spawn((
                Mesh3d(mesh),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(centre).with_scale(Vec3::splat(PROBE_RADIUS)),
                BubbleInstance(instance.clone()),
                NotShadowCaster,
            ))
            .id();
        world.entity_mut(parent).add_child(child);
        let mut cam_q = world.query_filtered::<&GlobalTransform, With<RtsCamera>>();
        let cam_right = *cam_q.single(world).right();
        (mat, child, cam_right)
    };

    harness.step(SCENE_SETTLE_FRAMES);
    let shadow_world = harness
        .app
        .world()
        .get::<GlobalTransform>(shadow_child)
        .expect("shadow child GlobalTransform")
        .translation();
    assert!(
        (shadow_world.y - (ground_y + SHADOW_LIFT)).abs() < 1e-4,
        "shadow child must sit on ground_z + SHADOW_LIFT"
    );
    let c_px = harness.screen_position(shadow_world);
    let e_px = harness.screen_position(shadow_world + cam_right * PROBE_RADIUS);
    let shadow_centre_px = [c_px.x, c_px.y];
    let shadow_radius_px = c_px.distance(e_px);

    gpu_battle::capture(&mut harness, &directory, "shadow_full");

    for (driven_z, shot_name) in [(0.5_f32, "shadow_half"), (1.0_f32, "shadow_zero")] {
        {
            let mut materials = harness
                .app
                .world_mut()
                .resource_mut::<Assets<BubbleDomeMaterial>>();
            if let Some(mat) = materials.get_mut(&mat_handle) {
                mat.shell.driven.z = driven_z;
            }
        }
        harness.step(SCENE_SETTLE_FRAMES);
        gpu_battle::capture(&mut harness, &directory, shot_name);
    }

    let report = ShadowReport {
        shadow_centre_px,
        shadow_radius_px,
    };
    std::fs::write(
        directory.join(SHADOW_REPORT_FILE),
        ron::to_string(&report).expect("serialize shadow report"),
    )
    .expect("write shadow report");
}
