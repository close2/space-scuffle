//! The effect renderer's blocks on a real GPU (plan `2026-11-09-effect-visualization` WP4,
//! §10.2, D-9).
//!
//! # Responsibility
//! One parent test re-executes this binary through `support/gpu_run.rs` (radv with the shared
//! lock, or lavapipe; charter C21). The child runs Bevy's real renderer with the production
//! `client::effects::EffectsPlugin`, the shipped effect shaders and a test-only vocabulary over
//! the fixture texture set written into a temporary directory (charter §1.2: never under
//! `assets/`). It renders offscreen into a canvas of the capture size (`client::offscreen`; no
//! window, no display) and captures it once per shot, once the shot has settled and the render
//! world has had no pipeline waiting to compile for as many frames (the lab's
//! `track_render_idle`); the parent measures the captures:
//! - **soft depth**: a camera-facing card crossing the ground fades into it: no step above
//!   [`MAX_SOFT_STEP`] levels between vertically adjacent pixels along the intersection, where
//!   the same card with no soft depth shows a hard step (the control);
//! - **decal footprint**: every lit pixel of a projected disc decal lies on the ground inside
//!   its box's footprint plus 2 px, the disc covers most of its area, and no pixel of a
//!   vertical wall inside the box is lit (grazing fade);
//! - **ring radius**: a ground ring's outer and inner edges are within 2 px of their bound
//!   radii;
//! - **premultiplied mix**: an additive card (opacity 0) keeps the background under it, an
//!   alpha card (opacity 1) covers it, in one pass;
//! - **bubble ordering**: a card behind a blended sphere (the bubbles' phase and depth
//!   behaviour) is hidden by it while a card in front of it in the same frame is drawn over it;
//!   the control without the sphere shows the hidden card.
//! - **ribbon** (WP7): a camera-facing and a ground ribbon along lines of known ends: each
//!   strip's lit ends lie within 2 px of its projected line ends and its width within 2 px of
//!   twice its bound half width; a ribbon whose line is seen only from its third point on draws
//!   nothing before the cell edge half a spacing before that point.
//! - **distortion** (WP7): a disc over a striped ground bends the stripes inside it (many
//!   pixels change against the control without the disc) and changes no pixel more than 2 px
//!   outside its projected radius.
//! - **draped cards**: over a ramp a ground ring and a ground ribbon, and across a cliff edge a
//!   ring, lie on the terrain over their whole area: every pixel whose terrain point is inside the
//!   mark is lit and no other, within 2 px; the cliff's wall stays bare. The anchors lie on a map
//!   whose other ground is level, so every other shot also proves that level ground changes nothing.
//!
//! # Invariants verified
//! As listed; each shot's statistics are printed for the driver comparison.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

#[path = "support/effect_fixtures.rs"]
mod effect_fixtures;

use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use bevy::render::camera::CameraProjection;
use bevy::render::view::screenshot::ScreenshotCaptured;
use bevy::render::RenderApp;
use client::effects::binding::BoundValues;
use client::effects::catalog::schema::Binding;
use client::effects::catalog::EffectCatalog;
use client::effects::lab::driver::track_render_idle;
use client::effects::lab::LabRenderIdle;
use client::effects::placement::WorldLine;
use client::effects::runtime::{EffectRuntime, SpawnRequest};
use client::effects::systems::EffectCatalogSource;
use client::effects::EffectsPlugin;
use client::offscreen::{windowless_plugins, CaptureTarget, OffscreenCanvas};
use client::render_compatibility::{run_render_app, RenderCompatibilityPlugin};
use client::terrain::TerrainState;
use client::ResolvedAssetsRoot;
use sim_map::{CliffLevel, GameMap, MapCell, RampDir};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_EFFECT_GPU_CHILD_OUT";
/// The child test.
const CHILD_TEST: &str = "effect_gpu_child";
/// Capture size.
const WIDTH: u32 = 640;
/// Capture size.
const HEIGHT: u32 = 360;
/// Frames between setting a shot up and capturing it, and render frames in a row with no
/// pipeline waiting to compile before the capture. Each shot may bring a block whose pipeline
/// the render world has not compiled yet (decal, ring, ribbon, distortion, the blended sphere),
/// and Bevy compiles pipelines asynchronously: on a loaded lavapipe runner a fixed frame count
/// alone captured a shot before its block was drawn (CI run 45968604081).
const SETTLE_FRAMES: u32 = 6;
/// Frames one shot may wait for its pipelines before the child fails.
const MAX_SETTLE_FRAMES: u32 = 3000;
/// Captures of the first shot allowed while the pipelines compile.
const MAX_FIRST_ATTEMPTS: u32 = 200;
/// Largest step in the red channel between vertically adjacent pixels of a soft card.
const MAX_SOFT_STEP: i32 = 24;
/// Pixel tolerance of footprints and radii.
const TOLERANCE_PX: f32 = 2.0;
/// Radius of the decal, world units.
const DECAL_RADIUS: f32 = 1.5;
/// Radius of the ring, world units.
const RING_RADIUS: f32 = 2.0;
/// Ring thickness as a fraction of the radius.
const RING_THICKNESS: f32 = 0.2;
/// Half width of the ribbons, world units.
const RIBBON_HALF_WIDTH: f32 = 0.25;
/// The ribbons' lines: x from, x to, z (camera-facing, ground, partly seen).
const RIBBON_LINES: [(f32, f32, f32); 3] = [(-2.0, 2.0, -1.6), (-2.5, 1.5, 0.0), (-2.0, 2.0, 1.6)];
/// Search spacing of the ribbons' lines, world units.
const RIBBON_SPACING: f32 = 0.5;
/// The first search point the viewer sees on the partly seen ribbon's line.
const RIBBON_FIRST_SEEN: u32 = 3;
/// World units over which a card clipped at the fog fades in (`CLIP_EDGE` of `sprite.wgsl`).
const RIBBON_CLIP_EDGE: f32 = 0.1;
/// Rows (world z) over which the draped shots' terrain rises by [`STEP_HEIGHT`].
const RAMP_ROWS: (f32, f32) = (20.0, 23.0);
/// World x over which it rises as a ramp; beside it the step at the ramp's head is a cliff.
const RAMP_COLUMNS: (f32, f32) = (10.0, 30.0);
/// Height of one cliff level, world units.
const STEP_HEIGHT: f32 = 3.0;
/// The ring draped over the ramp and the one across the cliff.
const DRAPED_RINGS: [[f32; 3]; 2] = [[18.0, 1.5, 21.5], [35.0, 0.0, 22.5]];
/// The ends of the ribbon draped over the ramp.
const DRAPED_LINE: (Vec3, Vec3) = (Vec3::new(22.0, 0.0, 19.0), Vec3::new(22.0, 3.0, 24.0));
/// Radius of the distortion disc, world units.
const WARP_RADIUS: f32 = 1.5;
/// Fewest pixels the distortion must change inside its disc.
const WARP_MIN_CHANGED: usize = 300;
/// Levels by which a pixel outside the disc may differ from the control.
const WARP_OUTSIDE_LEVELS: i32 = 2;

/// The test vocabulary's effects.
const EFFECTS: &str = r#"
    "soft_card": (class: Major, event: Point, layers: [(block: Sprite(texture: "solid",
        ramp: "red_add", soft_depth: 1.5), size: (scale: 1.0), duration: 100.0, priority: Critical)]),
    "hard_card": (class: Major, event: Point, layers: [(block: Sprite(texture: "solid",
        ramp: "red_add"), size: (scale: 1.0), duration: 100.0, priority: Critical)]),
    "stain": (class: Major, event: Point, layers: [(block: Decal(texture: "soft_disc",
        ramp: "blue", depth: 1.0, grazing: 0.35), size: (scale: 1.5), duration: 100.0,
        priority: Critical)]),
    "halo": (class: Major, event: Point, layers: [(block: Ring(texture: "solid", ramp: "green",
        orient: Ground, thickness: 0.2), radius: (from: (scale: 2.0), to: (scale: 2.0)),
        duration: 100.0, priority: Critical)]),
    "cover": (class: Major, event: Point, layers: [(block: Sprite(texture: "solid",
        ramp: "white"), size: (scale: 0.8), duration: 100.0, priority: Critical)]),
    "glow": (class: Major, event: Point, layers: [(block: Sprite(texture: "solid",
        ramp: "red_add"), size: (scale: 0.8), duration: 100.0, priority: Critical)]),
    "behind": (class: Major, event: Point, layers: [(block: Sprite(texture: "solid",
        ramp: "red_add"), size: (scale: 0.5), duration: 100.0, priority: Critical)]),
    "front": (class: Major, event: Point, layers: [(block: Sprite(texture: "solid",
        ramp: "green"), size: (scale: 0.4), duration: 100.0, priority: Critical)]),
    "strip": (class: Major, event: Line, layers: [(block: Ribbon(texture: "solid", ramp: "green",
        taper: (0.0, 0.0)), size: (scale: 0.25), duration: 100.0, priority: Critical)]),
    "ground_strip": (class: Major, event: Line, layers: [(block: Ribbon(texture: "solid",
        ramp: "green", orient: Ground, taper: (0.0, 0.0)), size: (scale: 0.25), duration: 100.0,
        priority: Critical)]),
    "warp": (class: Major, event: Point, layers: [(block: Distortion(noise: "grain",
        strength: 0.25), size: (scale: 1.5), duration: 100.0, priority: Critical)])
"#;

/// One capture: its camera, scene and effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shot {
    Soft,
    Hard,
    Decal,
    WallOnly,
    Ring,
    Mix,
    Bubble,
    BubbleHidden,
    Ribbon,
    Warp,
    WarpControl,
    Ramp,
    Cliff,
}

const SHOTS: [Shot; 13] = [
    Shot::Soft,
    Shot::Hard,
    Shot::Decal,
    Shot::WallOnly,
    Shot::Ring,
    Shot::Mix,
    Shot::Bubble,
    Shot::BubbleHidden,
    Shot::Ribbon,
    Shot::Warp,
    Shot::WarpControl,
    Shot::Ramp,
    Shot::Cliff,
];

impl Shot {
    fn name(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Hard => "hard",
            Self::Decal => "decal",
            Self::WallOnly => "wall_only",
            Self::Ring => "ring",
            Self::Mix => "mix",
            Self::Bubble => "bubble",
            Self::BubbleHidden => "bubble_hidden",
            Self::Ribbon => "ribbon",
            Self::Warp => "warp",
            Self::WarpControl => "warp_control",
            Self::Ramp => "ramp",
            Self::Cliff => "cliff",
        }
    }

    /// The camera transform of the shot.
    fn camera(self) -> Transform {
        match self {
            Self::Soft | Self::Hard => {
                Transform::from_xyz(0.0, 3.0, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y)
            }
            Self::Decal | Self::WallOnly => {
                Transform::from_xyz(0.0, 6.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y)
            }
            Self::Ring | Self::Ribbon | Self::Warp | Self::WarpControl => {
                Transform::from_xyz(0.0, 10.0, 0.0).looking_at(Vec3::ZERO, Vec3::NEG_Z)
            }
            Self::Ramp => Transform::from_xyz(20.0, 13.0, 13.0)
                .looking_at(Vec3::new(20.0, 1.5, 21.5), Vec3::Y),
            Self::Cliff => Transform::from_xyz(35.0, 13.0, 13.0)
                .looking_at(Vec3::new(35.0, 1.5, 22.5), Vec3::Y),
            Self::Mix | Self::Bubble | Self::BubbleHidden => {
                Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y)
            }
        }
    }

    /// Effects of the shot: name and anchor.
    fn effects(self) -> &'static [(&'static str, [f32; 3])] {
        match self {
            Self::Soft => &[("soft_card", [0.0, 0.5, 0.0])],
            Self::Hard => &[("hard_card", [0.0, 0.5, 0.0])],
            Self::Decal => &[("stain", [0.0, 0.0, 0.0])],
            Self::WallOnly | Self::WarpControl => &[],
            Self::Ring => &[("halo", [0.0, 0.0, 0.0])],
            Self::Mix => &[("cover", [-0.5, 0.0, 0.0]), ("glow", [0.5, 0.0, 0.5])],
            Self::Bubble | Self::BubbleHidden => {
                &[("behind", [0.0, 0.0, -2.0]), ("front", [0.9, 0.0, 2.0])]
            }
            Self::Ribbon => &[
                ("strip", [0.0; 3]),
                ("ground_strip", [0.0; 3]),
                ("strip", [0.0; 3]),
            ],
            Self::Warp => &[("warp", [0.0; 3])],
            Self::Ramp => &[("halo", DRAPED_RINGS[0]), ("ground_strip", [0.0; 3])],
            Self::Cliff => &[("halo", DRAPED_RINGS[1])],
        }
    }
}

/// Camera projection of every shot.
fn projection() -> PerspectiveProjection {
    PerspectiveProjection {
        aspect_ratio: WIDTH as f32 / HEIGHT as f32,
        ..default()
    }
}

/// Screen position (pixels, origin top left) of world point `point` seen from `camera`.
fn project(camera: &Transform, point: Vec3) -> Vec2 {
    let clip = projection().get_clip_from_view() * camera.compute_matrix().inverse();
    let ndc = clip.project_point3(point);
    Vec2::new(
        (ndc.x * 0.5 + 0.5) * WIDTH as f32,
        (0.5 - ndc.y * 0.5) * HEIGHT as f32,
    )
}

/// Where the ray through pixel centre `pixel` meets the ground plane y = 0.
fn ground_hit(camera: &Transform, pixel: Vec2) -> Option<Vec3> {
    let world_from_clip =
        (projection().get_clip_from_view() * camera.compute_matrix().inverse()).inverse();
    let ndc = Vec2::new(
        pixel.x / WIDTH as f32 * 2.0 - 1.0,
        1.0 - pixel.y / HEIGHT as f32 * 2.0,
    );
    let near = world_from_clip.project_point3(ndc.extend(1.0));
    let far = world_from_clip.project_point3(ndc.extend(0.001));
    let direction = far - near;
    if direction.y.abs() < 1e-6 {
        return None;
    }
    let t = -near.y / direction.y;
    (t > 0.0).then(|| near + direction * t)
}

// --- Child ---------------------------------------------------------------------------------

/// Marks the entities of the current shot.
#[derive(Component)]
struct ShotEntity;

/// The child's progress.
#[derive(Resource)]
struct Stage {
    directory: PathBuf,
    shot: usize,
    settled: u32,
    first_attempts: u32,
    capture_pending: bool,
    captured: Option<bool>,
    set_up: bool,
}

/// Spawns the scene of `shot`.
fn spawn_scene(
    shot: Shot,
    commands: &mut Commands<'_, '_>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let unlit = |materials: &mut Assets<StandardMaterial>, color: Color, alpha_mode: AlphaMode| {
        materials.add(StandardMaterial {
            base_color: color,
            unlit: true,
            alpha_mode,
            ..default()
        })
    };
    let ground = matches!(shot, Shot::Soft | Shot::Hard | Shot::Decal | Shot::WallOnly);
    if ground {
        let material = unlit(
            materials,
            Color::linear_rgb(0.1, 0.1, 0.1),
            AlphaMode::Opaque,
        );
        commands.spawn((
            ShotEntity,
            Mesh3d(meshes.add(Plane3d::default().mesh().size(30.0, 30.0))),
            MeshMaterial3d(material),
        ));
    }
    if matches!(shot, Shot::Decal | Shot::WallOnly) {
        let material = unlit(
            materials,
            Color::linear_rgb(0.0, 0.6, 0.0),
            AlphaMode::Opaque,
        );
        commands.spawn((
            ShotEntity,
            Mesh3d(meshes.add(Cuboid::new(0.3, 1.5, 2.6))),
            MeshMaterial3d(material),
            Transform::from_xyz(0.75, 0.75, 0.0),
        ));
    }
    if shot == Shot::Mix {
        let material = unlit(
            materials,
            Color::linear_rgb(0.0, 0.0, 0.5),
            AlphaMode::Opaque,
        );
        commands.spawn((
            ShotEntity,
            Mesh3d(meshes.add(Rectangle::new(40.0, 40.0))),
            MeshMaterial3d(material),
            Transform::from_xyz(0.0, 0.0, -3.0),
        ));
    }
    if matches!(shot, Shot::Warp | Shot::WarpControl) {
        // Alternating stripes across x, so a bend shows as a moved edge.
        let light = unlit(
            materials,
            Color::linear_rgb(0.8, 0.8, 0.8),
            AlphaMode::Opaque,
        );
        let dark = unlit(
            materials,
            Color::linear_rgb(0.05, 0.05, 0.3),
            AlphaMode::Opaque,
        );
        let stripe = meshes.add(Cuboid::new(0.25, 0.02, 8.0));
        for index in -16_i32..16 {
            let material = if index % 2 == 0 { &light } else { &dark };
            commands.spawn((
                ShotEntity,
                Mesh3d(stripe.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_xyz(index as f32 * 0.25 + 0.125, -0.01, 0.0),
            ));
        }
    }
    if matches!(shot, Shot::Ramp | Shot::Cliff) {
        let material = unlit(
            materials,
            Color::linear_rgb(0.1, 0.1, 0.1),
            AlphaMode::Opaque,
        );
        // The low ground, the block of high ground and the ramp between them: the drawn terrain
        // of `stepped_map`.
        let run = RAMP_ROWS.1 - RAMP_ROWS.0;
        let across = RAMP_COLUMNS.1 - RAMP_COLUMNS.0;
        let parts = [
            (
                Mesh::from(Plane3d::default().mesh().size(40.0, 40.0)),
                Transform::from_xyz(20.0, 0.0, 20.0),
            ),
            (
                Mesh::from(Cuboid::new(40.0, STEP_HEIGHT, 40.0 - RAMP_ROWS.1)),
                Transform::from_xyz(20.0, STEP_HEIGHT * 0.5, 20.0 + RAMP_ROWS.1 * 0.5),
            ),
            (
                Mesh::from(
                    Plane3d::default()
                        .mesh()
                        .size(across, run.hypot(STEP_HEIGHT)),
                ),
                Transform::from_xyz(20.0, STEP_HEIGHT * 0.5, RAMP_ROWS.0 + run * 0.5)
                    .with_rotation(Quat::from_rotation_x(-STEP_HEIGHT.atan2(run))),
            ),
        ];
        for (mesh, transform) in parts {
            commands.spawn((
                ShotEntity,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material.clone()),
                transform,
            ));
        }
    }
    if shot == Shot::Bubble {
        let material = unlit(
            materials,
            Color::linear_rgba(0.0, 0.0, 1.0, 1.0),
            AlphaMode::Blend,
        );
        commands.spawn((
            ShotEntity,
            Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(64, 32))),
            MeshMaterial3d(material),
        ));
    }
}

/// The map under every shot: level around the origin, with one step of ramp and cliff for the
/// draped shots.
fn stepped_map() -> TestResult<GameMap> {
    let mut map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..40 {
        for x in 0..40 {
            let (column, row) = (x as f32, y as f32);
            let cell = map.cell_mut(x, y)?;
            if row >= RAMP_ROWS.1 {
                cell.cliff_level = CliffLevel(1);
            } else if row >= RAMP_ROWS.0 && column >= RAMP_COLUMNS.0 && column < RAMP_COLUMNS.1 {
                cell.ramp = Some(RampDir::North);
            }
        }
    }
    Ok(map)
}

/// Height of the draped shots' terrain at world `(x, z)`.
fn stepped_height(x: f32, z: f32) -> f32 {
    if z >= RAMP_ROWS.1 {
        STEP_HEIGHT
    } else if x >= RAMP_COLUMNS.0 && x < RAMP_COLUMNS.1 {
        STEP_HEIGHT * ((z - RAMP_ROWS.0) / (RAMP_ROWS.1 - RAMP_ROWS.0)).max(0.0)
    } else {
        0.0
    }
}

/// The `index`th ribbon line of [`RIBBON_LINES`], with the viewer's seen mask.
fn ribbon_line(index: usize) -> WorldLine {
    let (from, to, z) = RIBBON_LINES[index];
    let mut line = WorldLine::whole(Vec3::new(from, 0.0, z), Vec3::new(to, 0.0, z));
    if index == 2 {
        line.seen = u64::MAX << RIBBON_FIRST_SEEN;
    }
    line
}

/// Spawns the effects of `shot`.
fn spawn_effects(shot: Shot, catalog: &EffectCatalog, runtime: &mut EffectRuntime, now: f64) {
    runtime.clear();
    for (index, (name, anchor)) in shot.effects().iter().enumerate() {
        let effect = catalog
            .effect_id(name)
            .expect("the vocabulary defines every shot's effect");
        let (anchor, bound, line) = if shot == Shot::Ribbon || *name == "ground_strip" {
            let line = if shot == Shot::Ribbon {
                ribbon_line(index)
            } else {
                WorldLine::whole(DRAPED_LINE.0, DRAPED_LINE.1)
            };
            let bound = BoundValues::default()
                .with(Binding::LineLength, line.from.distance(line.to))
                .with(Binding::LineSpacing, RIBBON_SPACING);
            (line.from, bound, Some(line))
        } else {
            (Vec3::from_array(*anchor), BoundValues::default(), None)
        };
        let request = SpawnRequest {
            effect,
            anchor,
            bound,
            line,
            delay: 0.0,
        };
        runtime
            .spawn(catalog, &request, now)
            .expect("the pool has room");
    }
}

/// Advances the shots: sets one up, waits, captures it, and exits after the last.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn run_shots(
    mut commands: Commands<'_, '_>,
    mut stage: ResMut<'_, Stage>,
    catalog: Option<Res<'_, EffectCatalog>>,
    runtime: Option<ResMut<'_, EffectRuntime>>,
    time: Res<'_, Time<Virtual>>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    shot_entities: Query<'_, '_, Entity, With<ShotEntity>>,
    mut cameras: Query<'_, '_, &mut Transform, With<Camera3d>>,
    (mut exit, capture, idle): (
        EventWriter<'_, AppExit>,
        Res<'_, CaptureTarget>,
        Res<'_, LabRenderIdle>,
    ),
) {
    let (Some(catalog), Some(mut runtime)) = (catalog, runtime) else {
        return;
    };
    if stage.capture_pending {
        return;
    }
    if let Some(lit) = stage.captured.take() {
        stage.settled = 0;
        if stage.shot == 0 && !lit {
            stage.first_attempts += 1;
            assert!(
                stage.first_attempts < MAX_FIRST_ATTEMPTS,
                "the first shot never drew"
            );
            return;
        }
        stage.shot += 1;
        stage.set_up = false;
    }
    let Some(&shot) = SHOTS.get(stage.shot) else {
        exit.send(AppExit::Success);
        return;
    };
    if !stage.set_up {
        for entity in &shot_entities {
            commands.entity(entity).despawn_recursive();
        }
        spawn_scene(shot, &mut commands, &mut meshes, &mut materials);
        spawn_effects(shot, &catalog, &mut runtime, time.elapsed_secs_f64());
        for mut transform in &mut cameras {
            *transform = shot.camera();
        }
        stage.set_up = true;
    }
    stage.settled += 1;
    let compiled = idle.0.load(Ordering::Acquire) >= SETTLE_FRAMES;
    if stage.settled < SETTLE_FRAMES || !compiled {
        assert!(
            stage.settled < MAX_SETTLE_FRAMES,
            "shot {shot:?}: a pipeline was still compiling after {MAX_SETTLE_FRAMES} frames"
        );
        return;
    }
    stage.capture_pending = true;
    let path = stage.directory.join(format!("{}.png", shot.name()));
    commands.spawn(capture.screenshot()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>, mut stage: ResMut<'_, Stage>| {
            let image = trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8();
            image.save(&path).expect("a screenshot must be written");
            // The first shot's card adds pure red over grey: lit once the pipeline exists.
            stage.captured = Some(
                image
                    .pixels()
                    .any(|pixel| pixel.0[0] > 200 && pixel.0[1] < 100),
            );
            stage.capture_pending = false;
        },
    );
}

/// Spawns the camera, rendering into the capture target.
#[expect(
    clippy::needless_pass_by_value,
    reason = "a Bevy system takes its resources by value"
)]
fn setup_camera(mut commands: Commands<'_, '_>, capture: Res<'_, CaptureTarget>) {
    commands.spawn((
        Camera3d::default(),
        Camera {
            target: capture.camera_target(),
            ..default()
        },
        Projection::Perspective(projection()),
        Tonemapping::None,
        DepthPrepass,
        Shot::Soft.camera(),
    ));
}

/// The child app: the real renderer drawing into an offscreen canvas and the production effect
/// plugin.
fn child_app(directory: PathBuf) -> TestResult<App> {
    let root = ResolvedAssetsRoot::resolve()?;
    let manifest = effect_fixtures::write_fixture_set(&directory);
    let noise = effect_fixtures::write_noise_set(&directory);
    let vocabulary = directory.join("effects.ron");
    std::fs::write(
        &vocabulary,
        effect_fixtures::vocabulary_with_noise(&manifest, &noise, "", EFFECTS),
    )?;
    let mut app = App::new();
    app.add_plugins(windowless_plugins(
        client::presentation::GamePresentationPlugins.set(AssetPlugin {
            file_path: root.bevy_file_path()?.to_owned(),
            ..default()
        }),
    ));
    OffscreenCanvas::install(&mut app, UVec2::new(WIDTH, HEIGHT))?;
    let idle = LabRenderIdle::default();
    app.get_sub_app_mut(RenderApp)
        .ok_or("the child app has a render world")?
        .insert_resource(idle.clone())
        .add_systems(bevy::render::Render, track_render_idle);
    app.add_plugins((RenderCompatibilityPlugin, EffectsPlugin))
        .add_event::<client::CombatVisualEvent>()
        .insert_resource(root)
        .insert_resource(idle)
        .insert_resource(EffectCatalogSource(vocabulary))
        .insert_resource(ClearColor(Color::BLACK))
        .insert_resource(TerrainState::new(stepped_map()?))
        .insert_resource(Stage {
            directory,
            shot: 0,
            settled: 0,
            first_attempts: 0,
            capture_pending: false,
            captured: None,
            set_up: false,
        })
        .add_systems(Startup, setup_camera)
        .add_systems(Update, run_shots);
    Ok(app)
}

/// The child of [`effect_blocks_render_on_the_gpu`].
#[test]
#[ignore = "launched by effect_blocks_render_on_the_gpu through gpu_run, offscreen"]
fn effect_gpu_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names the directory");
    let mut app = child_app(directory.into()).expect("the child app builds");
    assert!(run_render_app(&mut app).is_success());
}

// --- Parent --------------------------------------------------------------------------------

/// A capture.
struct Capture(image::RgbImage);

impl Capture {
    fn load(directory: &Path, shot: Shot) -> TestResult<Self> {
        Ok(Self(
            image::open(directory.join(format!("{}.png", shot.name())))?.to_rgb8(),
        ))
    }

    fn at(&self, x: u32, y: u32) -> [i32; 3] {
        let pixel = self.0.get_pixel(x, y).0;
        [
            i32::from(pixel[0]),
            i32::from(pixel[1]),
            i32::from(pixel[2]),
        ]
    }

    fn pixels(&self) -> impl Iterator<Item = (u32, u32, [i32; 3])> + '_ {
        self.0
            .enumerate_pixels()
            .map(|(x, y, pixel)| (x, y, pixel.0.map(i32::from)))
    }
}

/// Largest red step between vertically adjacent pixels in the columns the card covers, from
/// below its top edge to the bottom of the image, and the number of columns measured.
fn largest_vertical_step(capture: &Capture) -> (i32, u32) {
    let camera = Shot::Soft.camera();
    let left = project(&camera, Vec3::new(-0.8, 0.5, 0.0)).x as u32;
    let right = project(&camera, Vec3::new(0.8, 0.5, 0.0)).x as u32;
    // Below the card's top edge (at 1.5), which is a real edge of the card, down to the ground.
    let top = project(&camera, Vec3::new(0.0, 1.2, 0.0)).y as u32;
    let mut largest = 0;
    let mut columns = 0;
    for x in left..=right {
        let mut column_max = 0;
        for y in top.max(1)..HEIGHT {
            let step = (capture.at(x, y)[0] - capture.at(x, y - 1)[0]).abs();
            column_max = column_max.max(step);
        }
        columns += 1;
        largest = largest.max(column_max);
    }
    (largest, columns)
}

/// Checks the soft card against its hard control.
fn check_soft_depth(directory: &Path) -> TestResult<String> {
    let (soft, soft_columns) = largest_vertical_step(&Capture::load(directory, Shot::Soft)?);
    let (hard, _) = largest_vertical_step(&Capture::load(directory, Shot::Hard)?);
    assert!(
        soft_columns > 50,
        "the card spans too few columns: {soft_columns}"
    );
    assert!(
        hard > MAX_SOFT_STEP,
        "control: the hard card must show its intersection ({hard})"
    );
    assert!(
        soft <= MAX_SOFT_STEP,
        "the soft card steps {soft} levels where it meets the ground (limit {MAX_SOFT_STEP})"
    );
    Ok(format!(
        "soft depth: largest step soft {soft}, hard {hard} over {soft_columns} columns"
    ))
}

/// Whether pixel `(x, y)` of the wall mask has every 8-neighbour in the mask too.
fn interior(mask: &[bool], x: u32, y: u32) -> bool {
    if x == 0 || y == 0 || x + 1 >= WIDTH || y + 1 >= HEIGHT {
        return false;
    }
    (y - 1..=y + 1).all(|ny| (x - 1..=x + 1).all(|nx| mask[(ny * WIDTH + nx) as usize]))
}

/// Checks the decal's footprint and its absence on the wall.
fn check_decal(directory: &Path) -> TestResult<String> {
    let decal = Capture::load(directory, Shot::Decal)?;
    let control = Capture::load(directory, Shot::WallOnly)?;
    let camera = Shot::Decal.camera();
    let wall: Vec<bool> = control
        .pixels()
        .map(|(_, _, pixel)| pixel[1] > 100 && pixel[0] < 40)
        .collect();
    let mut lit = 0_u32;
    let mut outside = 0_u32;
    let mut on_wall = 0_u32;
    for (x, y, pixel) in decal.pixels() {
        let base = control.at(x, y);
        if pixel[2] - base[2] <= 24 {
            continue;
        }
        if wall[(y * WIDTH + x) as usize] {
            if interior(&wall, x, y) {
                on_wall += 1;
            }
            continue;
        }
        lit += 1;
        let centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        let Some(hit) = ground_hit(&camera, centre) else {
            outside += 1;
            continue;
        };
        let radial = Vec2::new(hit.x, hit.z);
        if radial.length() > DECAL_RADIUS {
            let edge = radial.normalize() * DECAL_RADIUS;
            let edge_px = project(&camera, Vec3::new(edge.x, 0.0, edge.y));
            if edge_px.distance(centre) > TOLERANCE_PX + 0.71 {
                outside += 1;
            }
        }
    }
    // The disc covers 0.9 of the box radius; part of it is hidden behind the wall.
    let rim: Vec<Vec2> = (0..64)
        .map(|i| {
            let angle = i as f32 / 64.0 * std::f32::consts::TAU;
            project(
                &camera,
                Vec3::new(angle.cos(), 0.0, angle.sin()) * DECAL_RADIUS * 0.9,
            )
        })
        .collect();
    let area = polygon_area(&rim);
    assert!(
        lit as f32 > area * 0.4,
        "the decal lit {lit} px of a {area:.0} px disc"
    );
    assert_eq!(
        outside, 0,
        "{outside} decal pixels outside the box footprint + {TOLERANCE_PX} px"
    );
    assert_eq!(on_wall, 0, "{on_wall} decal pixels on the vertical wall");
    Ok(format!(
        "decal: {lit} px lit of a {area:.0} px disc, {outside} outside the footprint, {on_wall} on the wall"
    ))
}

/// Area of a simple polygon, square pixels.
fn polygon_area(points: &[Vec2]) -> f32 {
    let mut twice = 0.0;
    for (index, point) in points.iter().enumerate() {
        let next = points[(index + 1) % points.len()];
        twice += point.x * next.y - next.x * point.y;
    }
    twice.abs() * 0.5
}

/// Checks the ring's outer and inner radius.
fn check_ring(directory: &Path) -> TestResult<String> {
    let capture = Capture::load(directory, Shot::Ring)?;
    let camera = Shot::Ring.camera();
    let centre = project(&camera, Vec3::ZERO);
    let outer_px = project(&camera, Vec3::new(RING_RADIUS, 0.0, 0.0)).distance(centre);
    let inner_px = outer_px * (1.0 - RING_THICKNESS);
    let (mut outer, mut inner, mut count) = (0.0_f32, f32::MAX, 0_u32);
    for (x, y, pixel) in capture.pixels() {
        if pixel[1] < 128 {
            continue;
        }
        count += 1;
        let distance = Vec2::new(x as f32 + 0.5, y as f32 + 0.5).distance(centre);
        outer = outer.max(distance);
        inner = inner.min(distance);
    }
    assert!(count > 500, "the ring lit only {count} px");
    assert!(
        (outer - outer_px).abs() <= TOLERANCE_PX,
        "outer radius {outer:.2} px, bound {outer_px:.2} px"
    );
    assert!(
        (inner - inner_px).abs() <= TOLERANCE_PX,
        "inner radius {inner:.2} px, bound {inner_px:.2} px"
    );
    Ok(format!(
        "ring: outer {outer:.2} px (bound {outer_px:.2}), inner {inner:.2} px (bound {inner_px:.2}), {count} px"
    ))
}

/// Checks every ribbon's ends and width, and the partly seen ribbon's clip.
fn check_ribbon(directory: &Path) -> TestResult<String> {
    let capture = Capture::load(directory, Shot::Ribbon)?;
    let camera = Shot::Ribbon.camera();
    let mut report = Vec::with_capacity(RIBBON_LINES.len());
    for (index, (from, to, z)) in RIBBON_LINES.into_iter().enumerate() {
        // Lit pixels whose ground point lies within a unit of this line, across.
        let (mut low, mut high, mut near, mut far, mut count) =
            (f32::MAX, f32::MIN, f32::MAX, f32::MIN, 0_u32);
        for (x, y, pixel) in capture.pixels() {
            if pixel[1] < 128 {
                continue;
            }
            let Some(point) = ground_hit(&camera, Vec2::new(x as f32 + 0.5, y as f32 + 0.5)) else {
                continue;
            };
            if (point.z - z).abs() > 1.0 {
                continue;
            }
            count += 1;
            let pixel = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            low = low.min(pixel.x);
            high = high.max(pixel.x);
            near = near.min(pixel.y);
            far = far.max(pixel.y);
        }
        assert!(count > 200, "ribbon {index} lit only {count} px");
        let line = ribbon_line(index);
        let start_x = if index == 2 {
            // Clipped half a spacing before the first seen point.
            from + (RIBBON_FIRST_SEEN as f32 - 0.5) * RIBBON_SPACING
        } else {
            line.from.x
        };
        let start = project(&camera, Vec3::new(start_x, 0.0, z)).x;
        let end = project(&camera, Vec3::new(to, 0.0, z)).x;
        let width = project(&camera, Vec3::new(0.0, 0.0, z + RIBBON_HALF_WIDTH)).y
            - project(&camera, Vec3::new(0.0, 0.0, z - RIBBON_HALF_WIDTH)).y;
        // Pixel centres: the outermost lit centres lie up to half a pixel inside each edge.
        let errors = [low - start, high - end, (far - near + 1.0) - width.abs()];
        // Where the fog cuts the strip it fades in over the sprite shader's clip edge (0.1
        // world units) from the cell edge on, never before it.
        let fade_px = if index == 2 {
            project(&camera, Vec3::new(start_x + RIBBON_CLIP_EDGE, 0.0, z)).x - start
        } else {
            0.0
        };
        assert!(
            errors[0] >= -TOLERANCE_PX
                && errors[0] <= TOLERANCE_PX + fade_px
                && errors[1..].iter().all(|error| error.abs() <= TOLERANCE_PX),
            "ribbon {index}: ends {low:.1}..{high:.1} px (line {start:.1}..{end:.1}), width {:.1} px (bound {:.1}); errors {errors:?}",
            far - near + 1.0,
            width.abs()
        );
        report.push(format!(
            "ribbon {index}: start {:+.2} px, end {:+.2} px, width {:+.2} px",
            errors[0], errors[1], errors[2]
        ));
    }
    Ok(report.join("; "))
}

/// Checks that the distortion disc bends the stripes inside it and nothing outside it.
fn check_warp(directory: &Path) -> TestResult<String> {
    let warp = Capture::load(directory, Shot::Warp)?;
    let control = Capture::load(directory, Shot::WarpControl)?;
    let camera = Shot::Warp.camera();
    let centre = project(&camera, Vec3::ZERO);
    let radius_px = project(&camera, Vec3::new(WARP_RADIUS, 0.0, 0.0)).distance(centre);
    let (mut inside, mut outside, mut worst_outside) = (0_usize, 0_usize, 0_i32);
    for (x, y, pixel) in warp.pixels() {
        let other = control.at(x, y);
        let largest = (0..3)
            .map(|channel| (pixel[channel] - other[channel]).abs())
            .max()
            .unwrap_or(0);
        let distance = Vec2::new(x as f32 + 0.5, y as f32 + 0.5).distance(centre);
        if distance > radius_px + TOLERANCE_PX {
            worst_outside = worst_outside.max(largest);
            outside += usize::from(largest > WARP_OUTSIDE_LEVELS);
        } else if largest > 40 {
            inside += 1;
        }
    }
    assert!(
        inside >= WARP_MIN_CHANGED,
        "the disc bent only {inside} px of the stripes inside it"
    );
    assert_eq!(
        outside, 0,
        "{outside} px changed outside the disc (largest {worst_outside} levels)"
    );
    Ok(format!(
        "distortion: {inside} px bent inside the disc (radius {radius_px:.1} px), none outside (largest {worst_outside} levels)"
    ))
}

/// The point of the draped shots' terrain seen through pixel centre `pixel`; `None` for the
/// cliff's wall and beyond the ground.
fn terrain_hit(camera: &Transform, pixel: Vec2) -> Option<Vec3> {
    let eye = camera.translation;
    let ray = (ground_hit(camera, pixel)? - eye) / eye.y;
    let height = |t: f32| {
        let point = eye + ray * t;
        point.y - stepped_height(point.x, point.z)
    };
    let step = 0.02;
    let mut far = 0.0;
    while height(far) > 0.0 {
        far += step;
    }
    let mut near = far - step;
    for _ in 0..20 {
        let middle = f32::midpoint(near, far);
        if height(middle) > 0.0 {
            near = middle;
        } else {
            far = middle;
        }
    }
    // On a wall the terrain jumps between two points this close.
    (height(near) < 0.01).then(|| eye + ray * near)
}

/// Checks that the marks of a draped shot cover exactly the terrain inside them.
fn check_draped(directory: &Path, shot: Shot) -> TestResult<String> {
    let capture = Capture::load(directory, shot)?;
    let camera = shot.camera();
    let marked = |point: Vec3| {
        let ring = Vec3::from_array(DRAPED_RINGS[usize::from(shot == Shot::Cliff)]);
        let radius = Vec2::new(point.x - ring.x, point.z - ring.z).length();
        let strip = shot == Shot::Ramp
            && (point.x - DRAPED_LINE.0.x).abs() <= RIBBON_HALF_WIDTH
            && (DRAPED_LINE.0.z..=DRAPED_LINE.1.z).contains(&point.z);
        strip || (RING_RADIUS * (1.0 - RING_THICKNESS)..=RING_RADIUS).contains(&radius)
    };
    let wanted: Vec<bool> = (0..WIDTH * HEIGHT)
        .map(|index| {
            let pixel = Vec2::new((index % WIDTH) as f32 + 0.5, (index / WIDTH) as f32 + 0.5);
            terrain_hit(&camera, pixel).is_some_and(marked)
        })
        .collect();
    // Whether every (or any) pixel within the tolerance of `(x, y)` is wanted.
    let reach = TOLERANCE_PX as i32;
    let around = |x: u32, y: u32| {
        let (mut all, mut any) = (true, false);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let near = x
                    .checked_add_signed(dx)
                    .zip(y.checked_add_signed(dy))
                    .filter(|(x, y)| *x < WIDTH && *y < HEIGHT)
                    .is_some_and(|(x, y)| wanted[(y * WIDTH + x) as usize]);
                all &= near;
                any |= near;
            }
        }
        (all, any)
    };
    let (mut lit, mut missing, mut stray) = (0_u32, 0_u32, 0_u32);
    for (x, y, pixel) in capture.pixels() {
        let drawn = pixel[1] - pixel[0] > 100;
        let (all, any) = around(x, y);
        lit += u32::from(drawn);
        missing += u32::from(all && !drawn);
        stray += u32::from(drawn && !any);
    }
    let area = wanted.iter().filter(|wanted| **wanted).count();
    assert!(area > 1500, "{shot:?}: the marks cover only {area} px");
    assert!(
        missing == 0 && stray == 0,
        "{shot:?}: {missing} px of the terrain in the marks bare, {stray} px lit elsewhere \
         ({lit} lit, {area} wanted)"
    );
    Ok(format!(
        "draped {shot:?}: {lit} px lit of {area}, none missing or astray"
    ))
}

/// Checks that additive and alpha cards mix in one premultiplied pass.
fn check_mix(directory: &Path) -> TestResult<String> {
    let capture = Capture::load(directory, Shot::Mix)?;
    let camera = Shot::Mix.camera();
    let sample = |point: Vec3| {
        let pixel = project(&camera, point);
        capture.at(pixel.x as u32, pixel.y as u32)
    };
    let background = sample(Vec3::new(0.0, 2.5, -3.0));
    let additive = sample(Vec3::new(1.1, 0.0, 0.5));
    let alpha = sample(Vec3::new(-1.1, 0.0, 0.0));
    assert!(
        background[2] > 100 && background[0] < 10,
        "background {background:?}"
    );
    assert!(
        additive[0] >= 250,
        "the additive card adds red: {additive:?}"
    );
    assert!(
        (additive[2] - background[2]).abs() <= 8,
        "the additive card keeps the background under it: {additive:?} over {background:?}"
    );
    assert!(
        alpha.iter().all(|level| *level >= 250),
        "the alpha card covers: {alpha:?}"
    );
    Ok(format!(
        "mix: background {background:?}, additive {additive:?}, alpha {alpha:?}"
    ))
}

/// Checks the ordering of cards against a blended sphere.
fn check_bubble(directory: &Path) -> TestResult<String> {
    let with = Capture::load(directory, Shot::Bubble)?;
    let without = Capture::load(directory, Shot::BubbleHidden)?;
    let camera = Shot::Bubble.camera();
    let centre = project(&camera, Vec3::ZERO);
    let radius_px = project(&camera, Vec3::new(1.0, 0.0, 0.0)).distance(centre) * 0.95;
    let red = |pixel: [i32; 3]| pixel[0] > 40 && pixel[1] < 40;
    let green = |pixel: [i32; 3]| pixel[1] > 128 && pixel[0] < 40;
    let hidden_red = with.pixels().filter(|(_, _, pixel)| red(*pixel)).count();
    let control_red = without.pixels().filter(|(_, _, pixel)| red(*pixel)).count();
    let front_over = with
        .pixels()
        .filter(|(x, y, pixel)| {
            green(*pixel)
                && Vec2::new(*x as f32 + 0.5, *y as f32 + 0.5).distance(centre) < radius_px
        })
        .count();
    assert!(
        control_red > 100,
        "control: the card behind draws without the sphere ({control_red} px)"
    );
    assert_eq!(
        hidden_red, 0,
        "{hidden_red} px of the card behind the sphere drawn over it"
    );
    assert!(
        front_over > 100,
        "the card in front must draw over the sphere ({front_over} px)"
    );
    Ok(format!(
        "bubble: behind card {hidden_red} px over the sphere (control {control_red} px), front card {front_over} px over it"
    ))
}

/// WP4: every block draws as specified on the selected driver.
#[test]
fn effect_blocks_render_on_the_gpu() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    let driver = command.driver();
    command.assert_passes_validation("effect block child");
    if let Some(keep) = std::env::var_os("SPACE_SCUFFLE_EFFECT_GPU_KEEP") {
        let keep = PathBuf::from(keep);
        std::fs::create_dir_all(&keep)?;
        for shot in SHOTS {
            let name = format!("{}.png", shot.name());
            std::fs::copy(directory.path().join(&name), keep.join(&name))?;
        }
    }
    let report = [
        check_soft_depth(directory.path())?,
        check_decal(directory.path())?,
        check_ring(directory.path())?,
        check_mix(directory.path())?,
        check_bubble(directory.path())?,
        check_ribbon(directory.path())?,
        check_warp(directory.path())?,
        check_draped(directory.path(), Shot::Ramp)?,
        check_draped(directory.path(), Shot::Cliff)?,
    ];
    eprintln!(
        "effect GPU statistics on {driver:?}:\n  {}",
        report.join("\n  ")
    );
    Ok(())
}
