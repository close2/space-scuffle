//! A matted atlas in today's glass bubble (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`,
//! D-8, tests G-2 and G-3).
//!
//! # Responsibility
//! Proves that the bubble shader honours an atlas with straight alpha (`alpha: Straight`, flag
//! `FLAG_MEDIA_ALPHA`): where the media is transparent the scene behind shows through the glass,
//! where it is opaque the bubble shows the media exactly as the opaque path would, and the edge
//! between them has no dark fringe (premultiplied correctness).
//!
//! # How it fits
//! The parent bakes the committed plates fixture of `asset_baker`
//! (`crates/asset_baker/tests/fixtures/plates/`, a real pilot clip and its real alpha plates)
//! through the production plated bake into a temporary directory, then re-executes this test
//! binary on the virtual GPU through `support/gpu_run.rs` (charter §7, check C21). The child is
//! the real graphical client in Visual Lab mode; it loads the baked atlas with the production
//! media loader (`asset_baker::media::load_unit_media`, `client::media::texture_array`), spawns
//! one unit sphere behind the Lab lineup with the shared mesh and the production material, and
//! takes three shots of one still frame:
//! - `empty`: the sphere hidden, the ground alone (the sphere casts no shadow, so this is the
//!   ground its transparent texels must show);
//! - `alpha`: the sphere with `FLAG_MEDIA_ALPHA` (the uniform the atlas's manifest gives);
//! - `opaque`: the same sphere with the flag cleared, the opaque path.
//!
//! The spherical lens warp is off for the shots, so a disc point maps to the atlas linearly and
//! the parent can tell which screen pixels show transparent, opaque and edge texels.
//!
//! # Invariants verified
//! - G-2: transparent texels show the ground through the glass; opaque texels show what the
//!   opaque path shows; no edge pixel is darker than both the subject and the ground.
//! - G-3: the shader composes and validates with the alpha path under every shipped variant, the
//!   fragment premultiplies through `media_term`, and the WGSL flag equals the Rust one.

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
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/shader_ir.rs"]
mod shader_ir;

use asset_baker::ffmpeg_importer::{bake_slices_with_plates, FrameSpec, PlatesInputs};
use asset_baker::manifest::AtlasAlpha;
use asset_baker::{BakeFraming, MediaStyle, SliceKey};
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use client::bubble_shader::{
    sync_bubble_material, BubbleSharedMeshes, BubbleUniformGpu, FLAG_INNER_WARP, FLAG_MEDIA_ALPHA,
};
use client::flipbook_clock::FlipbookLanes;
use client::player_presentation::PlayerPalette;
use client::runtime_battle::{BattleRenderStatus, DEFAULT_BATTLE_SCENARIO};
use client::{BubbleDomeMaterial, CatalogResource, ClientMode, RtsCamera};
use naga::ShaderStage;
use serde::{Deserialize, Serialize};
use sim_types::enums::{AnimState, ShapeKind, WeaponVisualKind};
use sim_types::ids::{EntityId, PlayerId};
use sim_types::snapshot::BubbleRenderInstance;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_MEDIA_ALPHA_CHILD_OUT";
/// Environment variable carrying the directory of the baked atlas.
const CHILD_ATLAS_VAR: &str = "SPACE_SCUFFLE_MEDIA_ALPHA_ATLAS";
/// Name of the libtest entry that the pixel test launches as its child.
const CHILD_TEST: &str = "windowed_media_alpha_child";
/// The baked atlas's name (a test name, not a catalog identity).
const ATLAS: &str = "plates_fixture";
/// Frame side of the bake, in pixels.
const FRAME_SIZE: u32 = 256;
/// File the child writes the sphere's screen geometry to.
const GEOMETRY_FILE: &str = "geometry.ron";
/// Frame cap that makes the media policy strict. The GPU run's own deadline ends a stuck child.
const CHILD_FRAME_LIMIT: u64 = 100_000;
/// Consecutive ready frames between writing a uniform and capturing it.
const SETTLE_FRAMES: u32 = 8;
/// The shots, in order.
const SHOTS: [&str; 3] = ["empty", "alpha", "opaque"];
/// Where the sphere stands and its radius: behind the Lab lineup, as `dome_fill_tests.rs`.
const CENTRE: Vec3 = Vec3::new(-2.4, 0.85, -3.5);
/// Shell radius in world units.
const RADIUS: f32 = 0.85;
/// The flat lens scale of `bubble_dome.wgsl` (`FLAG_INNER_WARP` off): `uv = 0.5 + disk · 0.48`.
const LENS_SCALE: f32 = 0.48;
/// Largest disc radius judged, in radii: inside the lens mask (0.88) and the Fresnel rim (0.93).
const JUDGED_RADIUS: f32 = 0.8;
/// Half side of the texel neighbourhood that classifies a pixel, in texels.
const NEIGHBOURHOOD: i64 = 3;
/// Largest share of transparent-texel pixels farther than [`GLASS_LEVELS`] from the ground.
const GLASS_OUTLIER_SHARE: f32 = 0.05;
/// The glass's own difference from the ground where the media is transparent, in levels of 255
/// (largest channel): the glare lobe and the signals, which stay drawn there by design.
const GLASS_LEVELS: u8 = 12;
/// Largest mean difference, in levels, between the alpha and opaque shots over opaque texels.
const OPAQUE_MEAN_LIMIT: f32 = 1.5;
/// How far below the darker of subject and ground an edge pixel may fall, in luma levels.
const EDGE_TOLERANCE: f32 = 6.0;
/// Largest share of edge pixels below that bound.
const EDGE_OUTLIER_SHARE: f32 = 0.01;

/// The warning windowed runs logged on lavapipe before Mesa 25 (see `dome_fill_tests.rs`).
const MISSING_COLORSPACE_EXTENSION: gpu_run::AllowedValidationId = gpu_run::AllowedValidationId {
    id: "Unable to find extension: VK_EXT_swapchain_colorspace",
    reason: "raised by wgpu_hal at swapchain setup; unrelated to the bubble material",
};

/// The sphere's screen geometry, in physical window pixels.
#[derive(Debug, Serialize, Deserialize)]
struct Geometry {
    /// Screen position of the sphere's centre.
    centre: (f32, f32),
    /// Screen length of one radius along the screen's right axis.
    radius: f32,
    /// Whether the shader mirrors the media (the heading points left on screen).
    mirrored: bool,
}

/// Progress of the child through [`SHOTS`].
#[derive(Resource, Default)]
struct Stage {
    /// Output directory.
    directory: PathBuf,
    /// Directory of the baked atlas.
    atlas_dir: PathBuf,
    /// The sphere's material, entity and uniforms with and without the alpha flag.
    staged: Option<(
        Handle<BubbleDomeMaterial>,
        Entity,
        BubbleUniformGpu,
        Handle<Image>,
    )>,
    /// Index into [`SHOTS`].
    shot: usize,
    /// Ready frames rendered since the shot was staged.
    settled_frames: u32,
    /// Whether a screenshot was requested and has not arrived.
    capture_pending: bool,
}

/// The fixture directory of `asset_baker`.
fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../asset_baker/tests/fixtures/plates")
}

/// Bakes the plates fixture through the production plated bake into `dir`.
fn bake_fixture(dir: &Path) -> TestResult {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let style = MediaStyle::load(&assets)?;
    let clip = fixture_dir().join("aether_automaton_idle.mp4");
    let sets = BTreeMap::from([(
        SliceKey::Action(AnimState::Idle),
        fixture_dir().join("400b43dc651d109b"),
    )]);
    let bake = bake_slices_with_plates(
        ATLAS,
        &[(SliceKey::Action(AnimState::Idle), clip.as_path())],
        dir,
        FrameSpec {
            size: FRAME_SIZE,
            fps: 12,
            framing: BakeFraming::CenterCrop,
            // Every frame of the fixture clip, as before the frame budget became data.
            budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
        },
        &BTreeMap::new(),
        (
            None,
            Some(PlatesInputs {
                spec: &style.plates,
                sets: &sets,
            }),
        ),
    )?;
    assert_eq!(bake.meta.alpha, AtlasAlpha::Straight);
    Ok(())
}

/// The snapshot record of an idle unit sphere at [`CENTRE`].
fn instance(archetype: &sim_core::catalog::UnitArchetype) -> BubbleRenderInstance {
    BubbleRenderInstance {
        entity_id: EntityId(1),
        shape: ShapeKind::UnitSphere,
        silhouette: archetype.silhouette,
        unit_type: archetype.unit_type_id,
        owner: PlayerId(0),
        world_pos: [CENTRE.x, CENTRE.z, CENTRE.y],
        ground_z: 0.0,
        radius: RADIUS,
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
    }
}

/// Loads the baked atlas and spawns the sphere, once the shared meshes exist.
#[allow(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn spawn_subject(
    mut commands: Commands<'_, '_>,
    mut stage: ResMut<'_, Stage>,
    mut materials: ResMut<'_, Assets<BubbleDomeMaterial>>,
    mut images: ResMut<'_, Assets<Image>>,
    shared: Option<Res<'_, BubbleSharedMeshes>>,
    palette: Res<'_, PlayerPalette>,
    catalog: Res<'_, CatalogResource>,
) {
    let (Some(shared), None) = (shared, stage.staged.as_ref()) else {
        return;
    };
    let media = asset_baker::media::load_unit_media(&stage.atlas_dir, ATLAS, None)
        .expect("the baked atlas loads");
    let meta = media.metadata.clone();
    let texture = images.add(client::media::texture_array(&meta, media.rgba));
    let archetype = catalog
        .0
        .archetypes()
        .find(|archetype| matches!(archetype.shape, ShapeKind::UnitSphere))
        .expect("the catalog has a unit sphere");
    let style = palette
        .preview_style(PlayerId(0))
        .expect("invariant: player 0 is in the shipped palette");
    let mut uniform =
        BubbleUniformGpu::from_instance(&instance(archetype), style, FlipbookLanes::fixed(0))
            .with_media_alpha(Some(&meta));
    uniform.feature_flags &= !FLAG_INNER_WARP;
    let material = materials.add(BubbleDomeMaterial::new(uniform, Some(texture.clone())));
    let entity = commands
        .spawn((
            Mesh3d(shared.sphere_mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(CENTRE).with_scale(Vec3::splat(RADIUS)),
            // The sphere casts no shadow, so the ground behind its transparent texels is the
            // ground of the `empty` shot; with a shadow, half the disc would show a shadowed
            // ground the reference has not got.
            NotShadowCaster,
            Visibility::Hidden,
        ))
        .id();
    stage.staged = Some((material, entity, uniform, texture));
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
    mut materials: ResMut<'_, Assets<BubbleDomeMaterial>>,
    mut visibility: Query<'_, '_, &mut Visibility>,
    status: Res<'_, BattleRenderStatus>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<RtsCamera>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some((material, entity, uniform, texture)) = stage.staged.clone() else {
        return;
    };
    if stage.capture_pending {
        return;
    }
    let Some(&name) = SHOTS.get(stage.shot) else {
        let (camera, transform) = cameras.single();
        let geometry = screen_geometry(camera, transform);
        let text = ron::to_string(&geometry).expect("invariant: geometry is plain data");
        std::fs::write(stage.directory.join(GEOMETRY_FILE), text).expect("geometry written");
        exit.send(AppExit::Success);
        return;
    };
    if !status.is_ready() {
        stage.settled_frames = 0;
        return;
    }
    if stage.settled_frames == 0 {
        let mut shown = uniform;
        if name == "opaque" {
            shown.feature_flags &= !FLAG_MEDIA_ALPHA;
        }
        sync_bubble_material(&mut materials, &material, &shown, Some(texture));
        if let Ok(mut visible) = visibility.get_mut(entity) {
            *visible = if name == "empty" {
                Visibility::Hidden
            } else {
                Visibility::Visible
            };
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

/// The sphere's centre and radius on screen, in physical window pixels, from the live camera.
fn screen_geometry(camera: &Camera, transform: &GlobalTransform) -> Geometry {
    let rectangle = camera
        .physical_viewport_rect()
        .expect("invariant: the shots above rendered through this viewport");
    let size = rectangle.size().as_vec2();
    let clip_from_world = camera.clip_from_view() * transform.compute_matrix().inverse();
    let to_window = |point: Vec3| {
        let ndc = clip_from_world.project_point3(point);
        rectangle.min.as_vec2() + Vec2::new(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * size
    };
    let right = transform.right().as_vec3();
    let centre = to_window(CENTRE);
    let edge = to_window(CENTRE + right * RADIUS);
    Geometry {
        centre: (centre.x, centre.y),
        radius: centre.distance(edge),
        mirrored: Vec3::X.dot(right) < 0.0,
    }
}

/// What the atlas shows around one disc pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Texels {
    /// Every texel of the neighbourhood is transparent.
    Transparent,
    /// Every texel of the neighbourhood is opaque.
    Opaque,
    /// The neighbourhood holds transparent and at least half-covered texels.
    Edge,
    /// Anything else (soft haze), not judged.
    Other,
}

/// Classifies the atlas neighbourhood of the texel at `uv` of frame 0.
fn classify(atlas: &image::RgbaImage, uv: Vec2) -> Texels {
    let size = i64::from(FRAME_SIZE);
    let (tx, ty) = (
        (uv.x * FRAME_SIZE as f32) as i64,
        (uv.y * FRAME_SIZE as f32) as i64,
    );
    let (mut zero, mut full, mut half, mut total) = (0, 0, 0, 0);
    for y in ty - NEIGHBOURHOOD..=ty + NEIGHBOURHOOD {
        for x in tx - NEIGHBOURHOOD..=tx + NEIGHBOURHOOD {
            if !(0..size).contains(&x) || !(0..size).contains(&y) {
                return Texels::Other;
            }
            let alpha = atlas.get_pixel(x as u32, y as u32)[3];
            total += 1;
            zero += u32::from(alpha == 0);
            full += u32::from(alpha == u8::MAX);
            half += u32::from(alpha >= 128);
        }
    }
    if zero == total {
        Texels::Transparent
    } else if full == total {
        Texels::Opaque
    } else if zero > 0 && half > 0 {
        Texels::Edge
    } else {
        Texels::Other
    }
}

/// Rec. 709 luma of an sRGB pixel, in levels.
fn luma(pixel: image::Rgb<u8>) -> f32 {
    0.2126 * f32::from(pixel[0]) + 0.7152 * f32::from(pixel[1]) + 0.0722 * f32::from(pixel[2])
}

/// Largest channel difference of two pixels.
fn largest_difference(a: image::Rgb<u8>, b: image::Rgb<u8>) -> u8 {
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// The judged disc pixels by class: `(x, y)` in window pixels.
fn disc_pixels(
    geometry: &Geometry,
    atlas: &image::RgbaImage,
) -> BTreeMap<&'static str, Vec<(u32, u32)>> {
    let mut classes: BTreeMap<&'static str, Vec<(u32, u32)>> = BTreeMap::new();
    let (cx, cy) = geometry.centre;
    let reach = (geometry.radius * JUDGED_RADIUS).ceil() as i64;
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let disk = Vec2::new(dx as f32, dy as f32) / geometry.radius;
            if disk.length() > JUDGED_RADIUS {
                continue;
            }
            let mut uv = Vec2::splat(0.5) + disk * LENS_SCALE;
            if geometry.mirrored {
                uv.x = 1.0 - uv.x;
            }
            let class = match classify(atlas, uv) {
                Texels::Transparent => "transparent",
                Texels::Opaque => "opaque",
                Texels::Edge => "edge",
                Texels::Other => continue,
            };
            let (x, y) = (cx as i64 + dx, cy as i64 + dy);
            classes.entry(class).or_default().push((x as u32, y as u32));
        }
    }
    classes
}

/// Runs the child on the baked atlas and returns the directory holding its shots.
fn run_child(atlas_dir: &Path) -> TestResult<tempfile::TempDir> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.env(CHILD_ATLAS_VAR, atlas_dir);
    let (run, report) = command.run_validated("windowed media alpha child");
    let violations = report.violations(&[MISSING_COLORSPACE_EXTENSION]);
    assert!(
        violations.is_empty(),
        "{}: {violations:#?}",
        run.context("windowed media alpha child")
    );
    Ok(directory)
}

/// G-2 on the real renderer (see the module docs).
#[test]
fn a_matted_atlas_shows_the_ground_through_the_glass_on_the_real_renderer() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let atlas_dir = tempfile::tempdir()?;
    bake_fixture(atlas_dir.path())?;
    let shots = run_child(atlas_dir.path())?;
    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(shots.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let (empty, alpha, opaque) = (shot("empty")?, shot("alpha")?, shot("opaque")?);
    let geometry: Geometry =
        ron::from_str(&std::fs::read_to_string(shots.path().join(GEOMETRY_FILE))?)?;
    let strip = image::open(atlas_dir.path().join(format!("{ATLAS}.png")))?.to_rgba8();
    let frame = image::imageops::crop_imm(&strip, 0, 0, FRAME_SIZE, FRAME_SIZE).to_image();
    let classes = disc_pixels(&geometry, &frame);
    let class = |name: &str| classes.get(name).map_or(&[][..], Vec::as_slice);
    let (transparent, solid, edge) = (class("transparent"), class("opaque"), class("edge"));
    eprintln!(
        "geometry {geometry:?}; {} transparent, {} opaque, {} edge pixels",
        transparent.len(),
        solid.len(),
        edge.len()
    );
    assert!(
        transparent.len() >= 200,
        "too few transparent pixels to judge"
    );
    assert!(solid.len() >= 200, "too few opaque pixels to judge");
    assert!(edge.len() >= 50, "too few edge pixels to judge");

    // Transparent texels: the alpha shot is the ground through the glass; the opaque path drew
    // the texels' own colour there, which the test must tell apart.
    let far = |a: &image::RgbImage, pixels: &[(u32, u32)]| {
        pixels
            .iter()
            .filter(|&&(x, y)| {
                largest_difference(*a.get_pixel(x, y), *empty.get_pixel(x, y)) > GLASS_LEVELS
            })
            .count() as f32
            / pixels.len() as f32
    };
    let (alpha_far, opaque_far) = (far(&alpha, transparent), far(&opaque, transparent));
    eprintln!("transparent texels beyond {GLASS_LEVELS} levels of the ground: alpha {alpha_far:.4}, opaque path {opaque_far:.4}");
    assert!(
        alpha_far <= GLASS_OUTLIER_SHARE,
        "the ground does not show through: {alpha_far}"
    );
    assert!(
        opaque_far > 0.5,
        "the opaque path should hide the ground: {opaque_far}"
    );

    // Opaque texels: the alpha path draws what the opaque path draws.
    let mean = solid
        .iter()
        .map(|&(x, y)| {
            let (a, b) = (alpha.get_pixel(x, y), opaque.get_pixel(x, y));
            (0..3).map(|c| f32::from(a[c].abs_diff(b[c]))).sum::<f32>() / 3.0
        })
        .sum::<f32>()
        / solid.len() as f32;
    eprintln!("opaque texels: mean difference alpha vs opaque path {mean:.3} levels");
    assert!(
        mean <= OPAQUE_MEAN_LIMIT,
        "opaque texels differ between paths: {mean}"
    );

    // Edge texels: no dark fringe.
    let dark = edge
        .iter()
        .filter(|&&(x, y)| {
            let floor = luma(*opaque.get_pixel(x, y)).min(luma(*empty.get_pixel(x, y)));
            luma(*alpha.get_pixel(x, y)) < floor - EDGE_TOLERANCE
        })
        .count() as f32
        / edge.len() as f32;
    eprintln!("edge pixels darker than both subject and ground: {dark:.4}");
    assert!(
        dark <= EDGE_OUTLIER_SHARE,
        "dark fringe at the matte edge: {dark}"
    );
    Ok(())
}

/// G-3: the shipped shader composes and validates with the alpha path under every variant the
/// mesh pipeline can request; its fragment premultiplies through `media_term`; and the flag the
/// shader tests is the one the client sets.
#[test]
fn the_shader_validates_with_the_alpha_path_and_shares_the_flag() {
    for variant in shader_ir::SHADER_VARIANTS {
        shader_ir::compose_and_validate(
            "bubble_dome.wgsl",
            &shader_ir::shipped_source("bubble_dome.wgsl"),
            variant,
        )
        .unwrap_or_else(|error| panic!("{}: {error}", variant.name));
    }
    let shader = shader_ir::production_module("bubble_dome.wgsl");
    let fragment = shader.entry_point(ShaderStage::Fragment, "fragment");
    assert!(
        shader.calls(fragment, "media_term"),
        "the fragment must premultiply the media"
    );
    if let Some(value) = shader.u32_constant("FLAG_MEDIA_ALPHA") {
        assert_eq!(value, FLAG_MEDIA_ALPHA);
    }
    assert!(
        shader
            .constants_read_by(fragment)
            .contains("FLAG_MEDIA_ALPHA")
            || shader.u32_constant("FLAG_MEDIA_ALPHA").is_none(),
        "the fragment must test FLAG_MEDIA_ALPHA"
    );
}

/// The uniform carries the flag exactly when the atlas's manifest says `Straight`.
#[test]
fn the_flag_follows_the_manifest() {
    let mut meta = asset_baker::FlipbookAtlasMeta {
        name: ATLAS.into(),
        frame_width: 8,
        frame_height: 8,
        fps: 12,
        total_frames: 1,
        layout: asset_baker::FlipbookLayout::VerticalStrip,
        actions: BTreeMap::new(),
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        alpha: AtlasAlpha::Straight,
    };
    let uniform = BubbleUniformGpu::default().with_media_alpha(Some(&meta));
    assert_ne!(uniform.feature_flags & FLAG_MEDIA_ALPHA, 0);
    meta.alpha = AtlasAlpha::Opaque;
    assert_eq!(
        uniform.with_media_alpha(Some(&meta)).feature_flags & FLAG_MEDIA_ALPHA,
        0
    );
    assert_eq!(
        uniform.with_media_alpha(None).feature_flags & FLAG_MEDIA_ALPHA,
        0
    );
    assert_eq!(
        BubbleUniformGpu::default().feature_flags & FLAG_MEDIA_ALPHA,
        0,
        "a bubble without an atlas never takes the alpha path"
    );
}

/// The child of [`a_matted_atlas_shows_the_ground_through_the_glass_on_the_real_renderer`].
#[test]
#[ignore = "launched by the test above on a virtual display"]
fn windowed_media_alpha_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent test names the directory");
    let atlas_dir = std::env::var_os(CHILD_ATLAS_VAR).expect("the parent test names the atlas");
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::VisualLab,
        Some(CHILD_FRAME_LIMIT),
        DEFAULT_BATTLE_SCENARIO.as_ref(),
    )
    .expect("the shipped assets must start the client");
    app.insert_resource(Stage {
        directory: directory.into(),
        atlas_dir: atlas_dir.into(),
        ..default()
    })
    .add_systems(Update, (spawn_subject, run_shots).chain());
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}
