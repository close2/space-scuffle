//! The glass shadow on the real renderer (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`
//! Amendment 4, tests G-GS1 and G-GS2).
//!
//! # Responsibility
//! Proves that `glass_shadow.wgsl`, drawn with the production material, quad and pose
//! ([`GlassShadowPose::of`]) and the shipped optics (`bubble_optics.ron`), casts the shadow of a
//! glass sphere: a faint darkening at its centre, bounded by `glass_darkening`, a caustic ring
//! brighter than the bare ground, nothing outside the shadow, and nothing at all at zero strength;
//! and that the ground under a structure's dome reads as lit ground, darkened at most by the disc.
//!
//! # How it fits
//! The parent re-executes this test binary on the virtual GPU through `support/gpu_run.rs`
//! (charter §7, check C21). The child is the real graphical client in Visual Lab mode. It spawns,
//! behind the Lab lineup, a parent standing where a bubble would (centre, radius scale) with one
//! decal child, and no bubble: the decal is the subject, and a bubble would cover the shadow it
//! is judged on. Four shots of one still scene:
//! - `empty`: the decal hidden, the ground alone;
//! - `sphere`: the shadow of a unit sphere resting on the ground, under a light straight above,
//!   so the shadow's share `q` of the radius is the ground distance from the centre in radii;
//! - `zero`: the same decal at zero strength;
//! - `dome`: the shadow of a dome (a sphere centred on the ground) under a slanted light.
//!
//! The production wiring (every bubble gets one decal, the decal follows the shell) is tested
//! headless in `render_pool_tests.rs` and `battle_fog_tests.rs`.
//!
//! # Invariants verified
//! - G-GS1: at the sphere shadow's centre the ground keeps between `1 − glass_darkening − 0.03`
//!   and `1 − glass_darkening / 2` of its linear light; the caustic ring's band is brighter than
//!   the bare ground; beyond the shadow no light changes; at zero strength no pixel changes.
//! - G-GS2: no ground pixel round the dome keeps less than `1 − glass_darkening − 0.03` of its
//!   light, and the shadow is there to see.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use client::bubble_optics::{BubbleOptics, GlassShadowOptics};
use client::bubble_shader::ShellUniformGpu;
use client::glass_shadow::{GlassShadowAssets, GlassShadowMaterial, GlassShadowPose};
use client::runtime_battle::{BattleRenderStatus, DEFAULT_BATTLE_SCENARIO};
use client::{ClientMode, RtsCamera};
use serde::{Deserialize, Serialize};
use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
use sim_types::ids::{EntityId, PlayerId, UnitTypeId};
use sim_types::snapshot::BubbleRenderInstance;
use sim_types::FootprintShape;
use std::path::{Path, PathBuf};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_GLASS_SHADOW_CHILD_OUT";
/// Name of the libtest entry that the pixel test launches as its child.
const CHILD_TEST: &str = "windowed_glass_shadow_child";
/// File the child writes the camera and the shipped profile to.
const VIEW_FILE: &str = "view.ron";
/// Frame cap that makes the media policy strict. The GPU run's own deadline ends a stuck child.
const CHILD_FRAME_LIMIT: u64 = 100_000;
/// Consecutive ready frames between staging a shot and capturing it.
const SETTLE_FRAMES: u32 = 8;
/// The shots, in order.
const SHOTS: [&str; 4] = ["empty", "sphere", "zero", "dome"];
/// Ground point under the subject, behind the Lab lineup, as `media_alpha_gpu_tests.rs`.
const GROUND: Vec3 = Vec3::new(-2.4, 0.0, -3.5);

/// The sphere's radius, world units.
const SPHERE_RADIUS: f32 = 0.85;
/// The dome's radius, world units.
const DOME_RADIUS: f32 = 1.2;
/// The dome shot's light, towards the light.
const DOME_LIGHT: Vec3 = Vec3::new(-0.4, 0.8, -0.2);
/// Slack on the disc's darkening, as a share of the ground's light (plan A4, G-GS1).
const DARKENING_SLACK: f32 = 0.03;
/// Levels a pixel may move and still count as unchanged.
const UNCHANGED_LEVELS: u8 = 2;
/// Side of the light card the shadow falls on, world units.
const CARD_SIDE: f32 = 9.0;
/// Height of the card over the Lab's floor, world units: below the decal's lift (0.02).
const CARD_LIFT: f32 = 0.002;
/// Ground too dark to measure a ratio of, in linear luminance.
const DARK_GROUND: f32 = 0.02;

/// What the parent needs to place world points on the shots.
#[derive(Debug, Serialize, Deserialize)]
struct View {
    /// Column-major `clip_from_world`.
    clip_from_world: [f32; 16],
    /// Physical viewport `[x, y, width, height]`.
    viewport: [f32; 4],
    /// `glass_darkening` of the shipped optics.
    glass_darkening: f32,
    /// `ring_radius` of the shipped optics.
    ring_radius: f32,
}

impl View {
    /// Window pixel of world `point`, if it lies in the viewport.
    fn project(&self, point: Vec3) -> Option<(u32, u32)> {
        let ndc = Mat4::from_cols_array(&self.clip_from_world).project_point3(point);
        let [left, top, width, height] = self.viewport;
        let (x, y) = (
            left + f32::midpoint(ndc.x, 1.0) * width,
            top + f32::midpoint(1.0, -ndc.y) * height,
        );
        let inside = (left..left + width).contains(&x) && (top..top + height).contains(&y);
        inside.then_some((x as u32, y as u32))
    }

    /// The window pixels of a grid of ground points within `reach` world units of [`GROUND`]
    /// (a square), with their offset from it, each pixel once.
    fn ground_pixels(&self, reach: f32) -> Vec<(Vec2, (u32, u32))> {
        let mut seen = std::collections::BTreeSet::new();
        let mut pixels = Vec::new();
        for step_x in 0..=120 {
            for step_z in 0..=120 {
                let offset = (Vec2::new(step_x as f32, step_z as f32) / 60.0 - Vec2::ONE) * reach;
                if let Some(pixel) = self.project(GROUND + Vec3::new(offset.x, 0.0, offset.y)) {
                    if seen.insert(pixel) {
                        pixels.push((offset, pixel));
                    }
                }
            }
        }
        pixels
    }
}

/// Progress of the child through [`SHOTS`].
#[derive(Resource, Default)]
struct Stage {
    /// Output directory.
    directory: PathBuf,
    /// The subject's parent, its decal and the decal's material.
    staged: Option<(Entity, Entity, Handle<GlassShadowMaterial>)>,
    /// Index into [`SHOTS`].
    shot: usize,
    /// Ready frames rendered since the shot was staged.
    settled_frames: u32,
    /// Whether a screenshot was requested and has not arrived.
    capture_pending: bool,
}

/// A snapshot record of `shape` and `radius` resting on the ground at [`GROUND`].
fn record(shape: ShapeKind, radius: f32) -> BubbleRenderInstance {
    BubbleRenderInstance {
        entity_id: EntityId(1),
        shape,
        silhouette: SilhouetteClass::LightProngs,
        unit_type: UnitTypeId(1),
        owner: PlayerId(0),
        world_pos: [GROUND.x, GROUND.z, GROUND.y],
        ground_z: GROUND.y,
        radius,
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
        raises_itself: false,
        barrier_ratio: 0.0,
        housed: false,
        mode_zone: None,
        cliff_jump: None,
        carried: None,
    }
}

/// The dome record of the `dome` shot.
fn dome() -> BubbleRenderInstance {
    record(
        ShapeKind::BuildingDome {
            footprint_w: 2,
            footprint_h: 2,
            shape: FootprintShape::full(2, 2),
        },
        DOME_RADIUS,
    )
}

/// Spawns the subject, hidden, once the decal's quad exists.
#[allow(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn spawn_subject(
    mut commands: Commands<'_, '_>,
    mut stage: ResMut<'_, Stage>,
    mut materials: ResMut<'_, Assets<GlassShadowMaterial>>,
    mut grounds: ResMut<'_, Assets<StandardMaterial>>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    assets: Option<Res<'_, GlassShadowAssets>>,
) {
    let (Some(assets), None) = (assets, stage.staged.as_ref()) else {
        return;
    };
    // The Lab's floor is too dark to measure a share of its light in 8-bit levels, so the shadow
    // falls on a light, unlit, opaque card lying on it (drawn in every shot alike).
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(CARD_SIDE, CARD_SIDE))),
        MeshMaterial3d(grounds.add(StandardMaterial {
            base_color: Color::srgb(0.6, 0.6, 0.6),
            unlit: true,
            ..default()
        })),
        Transform::from_translation(GROUND + Vec3::Y * CARD_LIFT),
    ));
    let material = materials.add(GlassShadowMaterial {
        uniform: client::glass_shadow::GlassShadowUniformGpu::default(),
    });
    let decal = commands
        .spawn((
            Mesh3d(assets.quad.clone()),
            MeshMaterial3d(material.clone()),
            Transform::IDENTITY,
            Visibility::Hidden,
            client::glass_shadow::GlassShadowMarker,
        ))
        .id();
    let parent = commands
        .spawn((Transform::IDENTITY, Visibility::Visible))
        .add_child(decal)
        .id();
    stage.staged = Some((parent, decal, material));
}

/// The parent's transform and the decal's pose for shot `name`, as the live synchroniser and
/// `update_glass_shadows` would write them.
fn shot_pose(name: &str, optics: &GlassShadowOptics) -> (Transform, GlassShadowPose) {
    let neutral = ShellUniformGpu::default();
    if name == "dome" {
        let pose = GlassShadowPose::of(&dome(), DOME_LIGHT, &neutral, optics);
        let parent = Transform::from_translation(GROUND).with_scale(Vec3::splat(DOME_RADIUS));
        return (parent, pose);
    }
    let sphere = record(ShapeKind::UnitSphere, SPHERE_RADIUS);
    let mut pose = GlassShadowPose::of(&sphere, Vec3::Y, &neutral, optics);
    if name == "zero" {
        pose.uniform.light.z = 0.0;
    }
    if name == "empty" {
        pose.visibility = Visibility::Hidden;
    }
    let parent = Transform::from_translation(GROUND + Vec3::Y * SPHERE_RADIUS)
        .with_scale(Vec3::splat(SPHERE_RADIUS));
    (parent, pose)
}

/// Stages each shot, waits for the renderer, and requests one screenshot per shot.
#[allow(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[allow(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
fn run_shots(
    mut commands: Commands<'_, '_>,
    mut stage: ResMut<'_, Stage>,
    mut materials: ResMut<'_, Assets<GlassShadowMaterial>>,
    mut subject: Query<'_, '_, (&mut Transform, &mut Visibility), Without<Camera>>,
    optics: Option<Res<'_, BubbleOptics>>,
    status: Res<'_, BattleRenderStatus>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<RtsCamera>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let (Some((parent, decal, material)), Some(optics)) = (stage.staged.clone(), optics) else {
        return;
    };
    if stage.capture_pending {
        return;
    }
    let Some(&name) = SHOTS.get(stage.shot) else {
        let (camera, transform) = cameras.single();
        let view = view_of(camera, transform, &optics.glass_shadow);
        let text = ron::to_string(&view).expect("invariant: the view is plain data");
        std::fs::write(stage.directory.join(VIEW_FILE), text).expect("view written");
        exit.send(AppExit::Success);
        return;
    };
    if !status.is_ready() {
        stage.settled_frames = 0;
        return;
    }
    if stage.settled_frames == 0 {
        let (parent_transform, pose) = shot_pose(name, &optics.glass_shadow);
        if let Ok((mut transform, _)) = subject.get_mut(parent) {
            *transform = parent_transform;
        }
        if let Ok((mut transform, mut visibility)) = subject.get_mut(decal) {
            *transform = pose.transform;
            *visibility = pose.visibility;
        }
        if let Some(current) = materials.get_mut(&material) {
            current.uniform = pose.uniform;
        }
    }
    stage.settled_frames += 1;
    if stage.settled_frames < SETTLE_FRAMES {
        return;
    }
    stage.capture_pending = true;
    let path = stage.directory.join(format!("{name}.png"));
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>, mut stage: ResMut<'_, Stage>| {
            trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8()
                .save(&path)
                .expect("a screenshot must be written");
            stage.shot += 1;
            stage.settled_frames = 0;
            stage.capture_pending = false;
        },
    );
}

/// The live camera's projection and the shipped profile.
fn view_of(camera: &Camera, transform: &GlobalTransform, optics: &GlassShadowOptics) -> View {
    let rectangle = camera
        .physical_viewport_rect()
        .expect("invariant: the shots above rendered through this viewport");
    let clip_from_world = camera.clip_from_view() * transform.compute_matrix().inverse();
    View {
        clip_from_world: clip_from_world.to_cols_array(),
        viewport: [
            rectangle.min.x as f32,
            rectangle.min.y as f32,
            rectangle.width() as f32,
            rectangle.height() as f32,
        ],
        glass_darkening: optics.glass_darkening,
        ring_radius: optics.ring_radius,
    }
}

/// Linear luminance of an sRGB pixel.
fn linear_luminance(pixel: image::Rgb<u8>) -> f32 {
    let linear = |level: u8| {
        let value = f32::from(level) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(pixel[0]) + 0.7152 * linear(pixel[1]) + 0.0722 * linear(pixel[2])
}

/// Summed linear luminance of `shot` and of `empty` over the ground points at the shares `q` of
/// the sphere's radius in `shares` (all round the centre), skipping too dark ground.
fn band(
    view: &View,
    empty: &image::RgbImage,
    shot: &image::RgbImage,
    shares: &[f32],
) -> (f32, f32, usize) {
    let (mut lit, mut bare, mut count) = (0.0, 0.0, 0);
    for &share in shares {
        for step in 0..72 {
            let angle = (step as f32) * std::f32::consts::TAU / 72.0;
            let point = GROUND + Vec3::new(angle.cos(), 0.0, angle.sin()) * share * SPHERE_RADIUS;
            let Some((x, y)) = view.project(point) else {
                continue;
            };
            let ground = linear_luminance(*empty.get_pixel(x, y));
            if ground < DARK_GROUND {
                continue;
            }
            lit += linear_luminance(*shot.get_pixel(x, y));
            bare += ground;
            count += 1;
        }
    }
    (lit, bare, count)
}

/// Runs the child and returns the directory holding its shots.
fn run_child() -> TestResult<tempfile::TempDir> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("windowed glass shadow child");
    Ok(directory)
}

/// Copies the shots to the evidence directory when one is named.
fn keep_evidence(directory: &Path) -> TestResult {
    let Some(evidence) = std::env::var_os("SPACE_SCUFFLE_GLASS_SHADOW_EVIDENCE_DIR") else {
        return Ok(());
    };
    std::fs::create_dir_all(&evidence)?;
    for name in SHOTS {
        let file = format!("{name}.png");
        std::fs::copy(directory.join(&file), Path::new(&evidence).join(&file))?;
    }
    Ok(())
}

/// G-GS1 and G-GS2 on the real renderer (see the module docs).
#[test]
fn the_glass_shadow_is_a_faint_disc_and_a_caustic_ring_on_the_real_renderer() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let shots = run_child()?;
    keep_evidence(shots.path())?;
    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(shots.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let (empty, sphere, zero, dome_shot) = (
        shot("empty")?,
        shot("sphere")?,
        shot("zero")?,
        shot("dome")?,
    );
    let view: View = ron::from_str(&std::fs::read_to_string(shots.path().join(VIEW_FILE))?)?;
    let driver = gpu_run::selected_driver().driver;

    // G-GS1: the centre, the ring and beyond.
    let (lit, bare, count) = band(&view, &empty, &sphere, &[0.0, 0.03, 0.06]);
    assert!(
        count > 20,
        "the shadow's centre is on screen: {count} points"
    );
    let centre_kept = lit / bare;
    let ring = view.ring_radius;
    let (ring_lit, ring_bare, ring_count) =
        band(&view, &empty, &sphere, &[ring - 0.02, ring, ring + 0.02]);
    let (out_lit, out_bare, out_count) = band(&view, &empty, &sphere, &[1.15, 1.3, 1.5]);
    eprintln!(
        "driver {driver}: the sphere's shadow keeps {centre_kept:.3} of the light at its centre \
         (darkening {}), {:.3} on its ring ({ring_count} points), {:.3} beyond it",
        view.glass_darkening,
        ring_lit / ring_bare,
        out_lit / out_bare.max(f32::MIN_POSITIVE)
    );
    assert!(
        centre_kept >= 1.0 - view.glass_darkening - DARKENING_SLACK,
        "the centre is darker than the glass allows: {centre_kept}"
    );
    assert!(
        centre_kept <= 1.0 - view.glass_darkening / 2.0,
        "the centre is hardly darkened: {centre_kept}"
    );
    assert!(
        ring_count > 20 && ring_lit > ring_bare,
        "the caustic ring is not brighter than the ground"
    );
    assert!(out_count > 20, "the ground beyond the shadow is on screen");
    assert!(
        (out_lit / out_bare - 1.0).abs() < 0.01,
        "the decal changes the ground beyond the shadow: {}",
        out_lit / out_bare
    );
    // Judged over the decal's quad only: the Lab lineup beside it is animated between shots.
    let quad = view.ground_pixels(1.3 * SPHERE_RADIUS);
    let changed = quad
        .iter()
        .filter(|(_, (x, y))| {
            let (a, b) = (empty.get_pixel(*x, *y), zero.get_pixel(*x, *y));
            (0..3).any(|c| a[c].abs_diff(b[c]) > UNCHANGED_LEVELS)
        })
        .count();
    assert!(
        quad.len() > 500,
        "the quad is on screen: {} pixels",
        quad.len()
    );
    assert_eq!(changed, 0, "a zero-strength decal changes {changed} pixels");

    // G-GS2: under the dome and in its shadow (the ground points whose ray towards the light
    // passes through its sphere), no ground pixel is darker than the glass allows, and some are
    // darkened (the shadow is drawn).
    let floor = 1.0 - view.glass_darkening - DARKENING_SLACK;
    let light = DOME_LIGHT.normalize();
    let (mut darkest, mut darkened, mut judged) = (f32::MAX, 0_usize, 0_usize);
    for (offset, (x, y)) in view.ground_pixels(3.0 * DOME_RADIUS) {
        let to_point = Vec3::new(offset.x, 0.0, offset.y);
        let along = to_point.dot(light);
        let inside = to_point.length() < DOME_RADIUS;
        let through =
            along < 0.0 && to_point.length_squared() - along * along < DOME_RADIUS.powi(2);
        if !(inside || through) {
            continue;
        }
        let ground = linear_luminance(*empty.get_pixel(x, y));
        if ground < DARK_GROUND {
            continue;
        }
        let kept = linear_luminance(*dome_shot.get_pixel(x, y)) / ground;
        darkest = darkest.min(kept);
        darkened += usize::from(kept < 0.9);
        judged += 1;
    }
    eprintln!(
        "driver {driver}: round the dome, {judged} ground points judged, the darkest keeps \
         {darkest:.3} of its light, {darkened} keep less than 0.9"
    );
    assert!(judged > 500, "the dome's ground is on screen: {judged}");
    assert!(
        darkest >= floor,
        "the dome's shadow is darker than its glass: {darkest}"
    );
    assert!(
        darkened > 20,
        "the dome casts its shadow: {darkened} points darkened"
    );
    Ok(())
}

/// The child of [`the_glass_shadow_is_a_faint_disc_and_a_caustic_ring_on_the_real_renderer`].
#[test]
#[ignore = "launched by the test above on a virtual display"]
fn windowed_glass_shadow_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent test names the directory");
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::VisualLab,
        Some(CHILD_FRAME_LIMIT),
        DEFAULT_BATTLE_SCENARIO.as_ref(),
    )
    .expect("the shipped assets must start the client");
    app.insert_resource(Stage {
        directory: directory.into(),
        ..default()
    })
    .add_systems(Update, (spawn_subject, run_shots).chain());
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}
