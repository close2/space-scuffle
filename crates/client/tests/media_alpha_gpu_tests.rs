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
//! A second test (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, WP2 and Amendment 2
//! §A2.3) encodes a BC7 KTX2 GPU file with the baker's encoder and writer
//! (`support/gpu_file_fixture.rs`), then runs an offscreen child that checks the adapter reports
//! BC texture compression, uploads the file exactly as the client does
//! (`client::media::gpu_texture_array`, Bevy's image upload, the atlas's trilinear sampler) and
//! samples it with `textureSampleLevel` at fixed positions, layers and levels of detail. The parent
//! compares each sample with the CPU decode of the same file sampled by the baker's CPU trilinear
//! model (`asset_baker::gpu_texture::sampler`). The level of detail is chosen, not derived from a
//! bubble's screen size, so every mip level is judged; the bubble shader's own `textureSample` of
//! the atlas binding is unchanged by WP2.
//!
//! A third test (plan WP5, D-3 and D-7) draws one straight-alpha identity on the real renderer
//! from two BC7 GPU files: the baker's trimmed file (`encode-gpu`, holding only the content
//! rectangle, the uniform carrying its `ContentWindow`) and an untrimmed file of the same frames
//! (`support/gpu_file_fixture.rs`). The same child takes `empty`, `whole` and `trimmed` shots.
//!
//! # Invariants verified
//! - WP2: every GPU sample of the KTX2 equals the CPU decode within 2/255 per channel (composited
//!   over sRGB 128; alpha in levels), on every layer and over the whole chain; an adapter without
//!   BC fails the child loudly.
//! - G-2: transparent texels show the ground through the glass; opaque texels show what the
//!   opaque path shows; no edge pixel is darker than both the subject and the ground.
//! - WP5: the trimmed and the untrimmed file draw the same disc pixels within 1/255 per
//!   channel, and the media is visible (not trivially transparent).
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
/// The shots of the WP5 run: the ground, the untrimmed file and the trimmed file.
const TRIM_SHOTS: [&str; 3] = ["empty", "whole", "trimmed"];
/// Environment variable that makes the child take [`TRIM_SHOTS`] from WP5's GPU files.
const CHILD_TRIM_VAR: &str = "SPACE_SCUFFLE_MEDIA_ALPHA_TRIM";
/// WP5's fixture atlas, encoded by the baker into `<name>.ktx2` (trimmed).
const TRIM_ATLAS: &str = "trim_fixture";
/// The untrimmed GPU file of the same frames.
const WHOLE_FILE: &str = "whole.ktx2";
/// Largest channel difference, in levels, between the trimmed and the untrimmed draw (D-7).
const TRIM_TOLERANCE: u8 = 1;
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
    /// The shots this run takes: [`SHOTS`], or [`TRIM_SHOTS`] in the WP5 run.
    shots: Vec<&'static str>,
    /// Shots drawn with their own uniform and texture instead of the staged ones (WP5).
    variants: BTreeMap<&'static str, (BubbleUniformGpu, Handle<Image>)>,
    /// Index into [`Self::shots`].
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
        carried: None,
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
    let trim_run = std::env::var_os(CHILD_TRIM_VAR).is_some();
    let (meta, texture, trimmed) = if trim_run {
        let (meta, whole, trimmed) = load_trim_fixture(&stage.atlas_dir, &mut images);
        (meta, whole, Some(trimmed))
    } else {
        let media = asset_baker::media::load_unit_media(&stage.atlas_dir, ATLAS, None)
            .expect("the baked atlas loads");
        let meta = media.metadata.clone();
        let texture = images.add(client::media::texture_array(&meta, media.rgba));
        (meta, texture, None)
    };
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
    stage.shots = if trim_run {
        TRIM_SHOTS.to_vec()
    } else {
        SHOTS.to_vec()
    };
    if let Some((window, trimmed)) = trimmed {
        stage.variants.insert(
            "whole",
            (uniform.with_content_window(None), texture.clone()),
        );
        stage.variants.insert(
            "trimmed",
            (uniform.with_content_window(Some(window)), trimmed),
        );
    }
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
    let Some(&name) = stage.shots.get(stage.shot) else {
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
        let (mut shown, texture) = stage
            .variants
            .get(name)
            .cloned()
            .unwrap_or((uniform, texture));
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

/// Runs the child on the baked atlas (or, with `trim`, on WP5's two GPU files in `atlas_dir`)
/// and returns the directory holding its shots.
fn run_child(atlas_dir: &Path, trim: bool) -> TestResult<tempfile::TempDir> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.env(CHILD_ATLAS_VAR, atlas_dir);
    if trim {
        command.env(CHILD_TRIM_VAR, "1");
    }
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
    let shots = run_child(atlas_dir.path(), false)?;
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

// ---------------------------------------------------------------------------------------------
// WP5 of `docs/plans/2026-12-16-flipbook-media-memory.md`: a trimmed GPU file draws as the whole
// ---------------------------------------------------------------------------------------------

/// WP5's fixture frames: a soft-rimmed disc of straight-alpha colour detail off the frame's
/// centre, transparent elsewhere, so the content rectangle is a real part of the frame (a
/// temporary test fixture, never under `assets/`).
fn trim_fixture_frames() -> Vec<image::RgbaImage> {
    (0..2)
        .map(|layer| {
            image::RgbaImage::from_fn(FRAME_SIZE, FRAME_SIZE, |x, y| {
                let (dx, dy) = (x as f32 + 0.5 - 150.0, y as f32 + 0.5 - 110.0);
                let rim = (60.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 6.0) / 6.0;
                if rim <= 0.0 {
                    return image::Rgba([0, 0, 0, 0]);
                }
                let stripe = if (x / 3 + y / 5) % 2 == 0 { 60 } else { 0 };
                image::Rgba([
                    (40 + x % 160 + stripe) as u8,
                    (60 + y % 120 + layer * 30) as u8,
                    (200 - stripe) as u8,
                    (rim * 255.0).round() as u8,
                ])
            })
        })
        .collect()
}

/// Writes WP5's fixture into `dir`: the PNG strip and manifest of [`TRIM_ATLAS`], its trimmed
/// GPU file encoded by the baker (`encode-gpu`, the shipped trim margin), and [`WHOLE_FILE`],
/// the untrimmed file of the same frames. Returns the trimmed file's content rectangle.
fn write_trim_fixture(dir: &Path) -> TestResult<asset_baker::gpu_texture::mips::ContentRect> {
    use asset_baker::gpu_texture::{self, ktx2_file::TextureFormat, EncodeOptions};
    let frames = trim_fixture_frames();
    let mut strip = image::RgbaImage::new(FRAME_SIZE, FRAME_SIZE * frames.len() as u32);
    for (top, frame) in (0_i64..).step_by(FRAME_SIZE as usize).zip(&frames) {
        image::imageops::replace(&mut strip, frame, 0, top);
    }
    strip.save(dir.join(format!("{TRIM_ATLAS}.png")))?;
    asset_baker::FlipbookAtlasMeta {
        name: TRIM_ATLAS.into(),
        frame_width: FRAME_SIZE,
        frame_height: FRAME_SIZE,
        fps: 12,
        total_frames: frames.len() as u32,
        layout: asset_baker::FlipbookLayout::VerticalStrip,
        actions: BTreeMap::from([(
            AnimState::Idle,
            asset_baker::ActionSlice {
                start_frame: 0,
                frame_count: frames.len() as u32,
                looping: true,
                hold_last_frame: false,
                duration_ms: None,
            },
        )]),
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        alpha: AtlasAlpha::Straight,
    }
    .save_to_ron(&dir.join(format!("{TRIM_ATLAS}.flipbook.ron")))?;
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let style = MediaStyle::load(&assets)?;
    let threads = std::thread::available_parallelism()?;
    let outcome = gpu_texture::encode_atlas(
        dir,
        TRIM_ATLAS,
        EncodeOptions::of_budget(&style.frame_budget, threads),
        &gpu_texture::GpuFormatPolicy::default(),
    )?;
    let whole = gpu_file_fixture::encode(&frames, TextureFormat::Bc7Srgb, &"0".repeat(64))?;
    gpu_file_fixture::write(&dir.join(WHOLE_FILE), &whole)?;
    Ok(outcome.trim)
}

/// In the child: WP5's manifest, the untrimmed texture, and the trimmed texture with its
/// content window, both uploaded as the client uploads a GPU file.
fn load_trim_fixture(
    dir: &Path,
    images: &mut Assets<Image>,
) -> (
    asset_baker::FlipbookAtlasMeta,
    Handle<Image>,
    (client::ContentWindow, Handle<Image>),
) {
    use asset_baker::gpu_texture::{ktx2_file, mips::ContentRect, KEY_CONTENT_RECT};
    let meta = asset_baker::FlipbookAtlasMeta::load_from_ron(
        &dir.join(format!("{TRIM_ATLAS}.flipbook.ron")),
    )
    .expect("the fixture manifest loads");
    let read = |name: &str| {
        let bytes = std::fs::read(dir.join(name)).expect("the fixture GPU file is readable");
        ktx2_file::read(&bytes).expect("the fixture GPU file parses")
    };
    let whole = images.add(client::media::gpu_texture_array(&read(WHOLE_FILE)));
    let trimmed = read(&format!("{TRIM_ATLAS}.ktx2"));
    let rect = trimmed
        .key_values
        .get(KEY_CONTENT_RECT)
        .and_then(|value| ContentRect::parse(value))
        .expect("the baker writes a content rectangle");
    let window = client::ContentWindow::new(rect, [FRAME_SIZE, FRAME_SIZE])
        .expect("the rectangle lies in the frame")
        .expect("the fixture is trimmed");
    let trimmed = images.add(client::media::gpu_texture_array(&trimmed));
    (meta, whole, (window, trimmed))
}

/// WP5 (D-3, D-7): the same identity drawn by the real bubble shader from its trimmed GPU file
/// (the content window mapped in `sample_media`) and from an untrimmed file of the same frames is
/// the same within 1/255 per channel over the judged disc, and the media is visible there.
#[test]
fn a_trimmed_gpu_file_draws_as_the_untrimmed_one_on_the_real_renderer() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let atlas_dir = tempfile::tempdir()?;
    let rect = write_trim_fixture(atlas_dir.path())?;
    assert_ne!(
        rect,
        asset_baker::gpu_texture::mips::ContentRect::full(FRAME_SIZE),
        "the fixture must be trimmed"
    );
    let shots = run_child(atlas_dir.path(), true)?;
    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(shots.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let (empty, whole, trimmed) = (shot("empty")?, shot("whole")?, shot("trimmed")?);
    let geometry: Geometry =
        ron::from_str(&std::fs::read_to_string(shots.path().join(GEOMETRY_FILE))?)?;
    let (cx, cy) = geometry.centre;
    let reach = (geometry.radius * JUDGED_RADIUS).ceil() as i64;
    let (mut judged, mut visible, mut worst) = (0_usize, 0_usize, (0_u8, (0, 0)));
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            if Vec2::new(dx as f32, dy as f32).length() > geometry.radius * JUDGED_RADIUS {
                continue;
            }
            let (x, y) = ((cx as i64 + dx) as u32, (cy as i64 + dy) as u32);
            judged += 1;
            let difference = largest_difference(*whole.get_pixel(x, y), *trimmed.get_pixel(x, y));
            if difference > worst.0 {
                worst = (difference, (x, y));
            }
            visible += usize::from(
                largest_difference(*whole.get_pixel(x, y), *empty.get_pixel(x, y)) > GLASS_LEVELS,
            );
        }
    }
    eprintln!(
        "rect {rect}; {judged} judged pixels, {visible} show the media; worst difference {} \
         levels at {:?}",
        worst.0, worst.1
    );
    assert!(visible >= 500, "too little media on screen: {visible}");
    assert!(
        worst.0 <= TRIM_TOLERANCE,
        "the trimmed file draws {} levels away from the untrimmed one at {:?}",
        worst.0,
        worst.1
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// WP2 of `docs/plans/2026-12-16-flipbook-media-memory.md`: a KTX2 GPU file on the GPU
// ---------------------------------------------------------------------------------------------

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_file_fixture.rs"]
mod gpu_file_fixture;

/// Environment variable carrying the KTX2 file the probe child uploads.
const KTX2_FILE_VAR: &str = "SPACE_SCUFFLE_KTX2_PROBE_FILE";
/// Environment variable carrying the probe child's output directory.
const KTX2_OUT_VAR: &str = "SPACE_SCUFFLE_KTX2_PROBE_OUT";
/// Name of the libtest entry the KTX2 test launches as its child.
const KTX2_CHILD_TEST: &str = "ktx2_sampling_child";
/// Frame side of the fixture, in texels: a chain of 64, 32, 16, 8 and 4.
const KTX2_FRAME: u32 = 64;
/// Layers (frames) of the fixture.
const KTX2_LAYERS: u32 = 3;
/// File the child writes its samples to.
const KTX2_SAMPLES_FILE: &str = "samples.ron";
/// Largest difference per channel, in levels of 255, between a GPU sample and the CPU model of
/// the same file (Amendment 2 §A2.3: the filtering's rounding).
const KTX2_TOLERANCE: f32 = 2.0;
/// Frames the child waits for the upload before it gives up.
const KTX2_FRAME_LIMIT: u32 = 600;
/// The backdrop the samples are composited over for the comparison: sRGB 128 in linear light,
/// as the bubble's media sits over the scene (straight colour under alpha 0 is not compared).
const KTX2_BACKDROP_SRGB: u8 = 128;

/// One sample the probe takes: normalised position, layer and level of detail. The layout is the
/// probe shader's `Point` (16 bytes).
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct ProbePoint {
    /// Horizontal position, `[0, 1]` across the frame.
    u: f32,
    /// Vertical position, `[0, 1]` down the frame.
    v: f32,
    /// Array layer.
    layer: u32,
    /// Level of detail (0: level 0).
    lod: f32,
}

/// The probe's samples: on every layer, positions at texel centres, between texels, on the
/// disc's rim and at the corners, at whole and fractional levels of detail over the whole
/// chain, so the layer order, the level order and both filter stages all show.
fn probe_points() -> Vec<ProbePoint> {
    let positions = [
        (0.5, 0.5),
        (10.3, 20.7),
        (31.5, 32.25),
        (32.0, 32.0),
        (45.8, 12.1),
        (59.4, 33.0),
        (63.5, 63.5),
        (5.25, 58.75),
        (50.0, 40.0),
    ];
    let lods = [0.0, 0.3, 1.0, 1.5, 2.25, 3.0, 3.7, 4.0];
    let side = KTX2_FRAME as f32;
    let mut points = Vec::new();
    for layer in 0..KTX2_LAYERS {
        for lod in lods {
            for (x, y) in positions {
                points.push(ProbePoint {
                    u: x / side,
                    v: y / side,
                    layer,
                    lod,
                });
            }
        }
    }
    points
}

/// The probe: for each point, the production sampler's `textureSampleLevel` of the atlas.
const KTX2_PROBE_WGSL: &str = r"
struct Point { uv: vec2<f32>, layer: u32, lod: f32 }
@group(0) @binding(0) var atlas: texture_2d_array<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
@group(0) @binding(2) var<storage, read> points: array<Point>;
@group(0) @binding(3) var<storage, read_write> samples: array<vec4<f32>>;

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let point = points[id.x];
    samples[id.x] = textureSampleLevel(atlas, atlas_sampler, point.uv, point.layer, point.lod);
}
";

/// A sample composited over [`KTX2_BACKDROP_SRGB`] and encoded to sRGB levels, with alpha in
/// levels: what the comparison judges.
fn composited_levels(sample: [f32; 4]) -> [f32; 4] {
    use asset_baker::gpu_texture::sampler::{linear_to_srgb_unit, over, srgb_to_linear};
    let [r, g, b] = over(sample, srgb_to_linear(KTX2_BACKDROP_SRGB));
    [
        linear_to_srgb_unit(r),
        linear_to_srgb_unit(g),
        linear_to_srgb_unit(b),
        sample[3].clamp(0.0, 1.0) * 255.0,
    ]
}

/// WP2 (Amendment 2 §A2.3): a BC7 KTX2 file uploaded by the production path
/// (`client::media::gpu_texture_array`, Bevy's image upload, the atlas sampler) samples on the GPU
/// as the CPU decode of the same file sampled by the baker's CPU trilinear model
/// (`gpu_texture::sampler`), within 2/255 per channel, at every layer and over the whole mip chain;
/// and the adapter reports BC texture compression (the child fails loudly if not). This is the
/// check of risk R-4 (Bevy 0.15's upload of a BC7 array with mips).
#[test]
fn a_ktx2_atlas_samples_on_the_gpu_as_the_cpu_decode_of_the_same_file() -> TestResult {
    use asset_baker::gpu_texture::{decode_layer, ktx2_file, sampler::LinearChain};

    let fixture = tempfile::tempdir()?;
    let file = fixture.path().join("probe.ktx2");
    let texture = gpu_file_fixture::encode(
        &gpu_file_fixture::frames(KTX2_FRAME, KTX2_LAYERS),
        ktx2_file::TextureFormat::Bc7Srgb,
        &"0".repeat(64),
    )?;
    gpu_file_fixture::write(&file, &texture)?;
    // The CPU side reads the written file back, as the client does.
    let texture = ktx2_file::read(&std::fs::read(&file)?)?;
    let chains = (0..KTX2_LAYERS as usize)
        .map(|layer| {
            let levels = (0..texture.levels.len())
                .map(|level| decode_layer(&texture, level, layer))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(LinearChain::from_srgb(&levels))
        })
        .collect::<Result<Vec<_>, ktx2_file::Ktx2Error>>()?;

    let out = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", KTX2_CHILD_TEST]);
    command.env(KTX2_FILE_VAR, &file);
    command.env(KTX2_OUT_VAR, out.path());
    let (run, report) = command.run_validated("KTX2 sampling child");
    let violations = report.violations(&[]);
    assert!(
        violations.is_empty(),
        "{}: {violations:#?}",
        run.context("KTX2 sampling child")
    );
    let samples: Vec<[f32; 4]> = ron::from_str(&std::fs::read_to_string(
        out.path().join(KTX2_SAMPLES_FILE),
    )?)?;
    let points = probe_points();
    assert_eq!(samples.len(), points.len());
    let side = KTX2_FRAME as f32;
    let mut worst = (0.0_f32, None);
    for (point, gpu) in points.iter().zip(&samples) {
        let cpu = chains[point.layer as usize].trilinear(point.u * side, point.v * side, point.lod);
        let (gpu_levels, cpu_levels) = (composited_levels(*gpu), composited_levels(cpu));
        let difference = gpu_levels
            .iter()
            .zip(&cpu_levels)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        if difference > worst.0 {
            worst = (difference, Some((*point, gpu_levels, cpu_levels)));
        }
    }
    assert!(
        worst.0 <= KTX2_TOLERANCE,
        "a GPU sample differs from the CPU decode by {:.2} levels: {:?}",
        worst.0,
        worst.1
    );
    // The fixture is not flat: the samples differ between layers and between levels.
    let distinct = samples
        .iter()
        .map(|sample| sample.map(|c| (c * 255.0).round() as i32))
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        distinct.len() > points.len() / 2,
        "{} distinct samples",
        distinct.len()
    );
    Ok(())
}

/// What the probe child shares between its main world and its render world.
#[derive(Default)]
struct ProbeShared {
    /// The uploaded atlas, once added.
    atlas: Option<AssetId<Image>>,
    /// The samples, once taken, or why they could not be.
    samples: Option<Result<Vec<[f32; 4]>, String>>,
}

/// The probe child's shared state, in both worlds.
#[derive(Resource, Clone, Default)]
struct Ktx2Probe(std::sync::Arc<std::sync::Mutex<ProbeShared>>);

/// The atlas handle, kept alive for the run.
#[derive(Resource)]
struct ProbeAtlas(#[allow(dead_code, reason = "held only to keep the image alive")] Handle<Image>);

/// Checks BC support, then reads the KTX2 file and adds its texture array, exactly as the
/// client's loader does.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn start_ktx2_probe(
    mut commands: Commands<'_, '_>,
    device: Res<'_, bevy::render::renderer::RenderDevice>,
    mut images: ResMut<'_, Assets<Image>>,
    probe: Res<'_, Ktx2Probe>,
) {
    assert!(
        device
            .features()
            .contains(bevy::render::render_resource::WgpuFeatures::TEXTURE_COMPRESSION_BC),
        "the adapter reports no TEXTURE_COMPRESSION_BC: BC7 atlases cannot be sampled (plan \
         2026-12-16-flipbook-media-memory.md S-2; the fix is the driver, never an RGBA fallback)"
    );
    let file = std::env::var_os(KTX2_FILE_VAR).expect("the parent names the KTX2 file");
    let bytes = std::fs::read(file).expect("the fixture KTX2 is readable");
    let texture = asset_baker::gpu_texture::ktx2_file::read(&bytes).expect("the fixture parses");
    let handle = images.add(client::media::gpu_texture_array(&texture));
    probe
        .0
        .lock()
        .expect("invariant: no probe system panics while holding the lock")
        .atlas = Some(handle.id());
    commands.insert_resource(ProbeAtlas(handle));
}

/// Writes the samples once the render world has taken them, and ends the run.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn finish_ktx2_probe(
    probe: Res<'_, Ktx2Probe>,
    mut frames: Local<'_, u32>,
    mut exit: EventWriter<'_, AppExit>,
) {
    *frames += 1;
    let taken = probe
        .0
        .lock()
        .expect("invariant: no probe system panics while holding the lock")
        .samples
        .take();
    match taken {
        Some(Ok(samples)) => {
            let directory = std::env::var_os(KTX2_OUT_VAR).expect("the parent names the output");
            std::fs::write(
                Path::new(&directory).join(KTX2_SAMPLES_FILE),
                ron::to_string(&samples).expect("samples serialise"),
            )
            .expect("the output directory is writable");
            exit.send(AppExit::Success);
        }
        Some(Err(reason)) => panic!("the probe failed: {reason}"),
        None if *frames > KTX2_FRAME_LIMIT => {
            panic!("the atlas was not uploaded within {KTX2_FRAME_LIMIT} frames")
        }
        None => {}
    }
}

/// In the render world, once the atlas is a `GpuImage`: samples it at [`probe_points`] with its
/// own view and sampler (what the bubble material binds) and reads the results back.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn run_ktx2_probe(
    probe: Res<'_, Ktx2Probe>,
    gpu_images: Res<'_, bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    device: Res<'_, bevy::render::renderer::RenderDevice>,
    queue: Res<'_, bevy::render::renderer::RenderQueue>,
    mut done: Local<'_, bool>,
) {
    if *done {
        return;
    }
    let atlas_id = probe
        .0
        .lock()
        .expect("invariant: no probe system panics while holding the lock")
        .atlas;
    let Some(atlas) = atlas_id.and_then(|id| gpu_images.get(id)) else {
        return;
    };
    *done = true;
    let samples = sample_atlas(&device, &queue, atlas);
    probe
        .0
        .lock()
        .expect("invariant: no probe system panics while holding the lock")
        .samples = Some(samples);
}

/// Runs [`KTX2_PROBE_WGSL`] over [`probe_points`] on `atlas` and returns the samples.
fn sample_atlas(
    device: &bevy::render::renderer::RenderDevice,
    queue: &bevy::render::renderer::RenderQueue,
    atlas: &bevy::render::texture::GpuImage,
) -> Result<Vec<[f32; 4]>, String> {
    use bevy::render::render_resource::{
        binding_types::{
            sampler, storage_buffer_read_only_sized, storage_buffer_sized, texture_2d_array,
        },
        BindGroupEntries, BindGroupLayoutEntries, BufferDescriptor, BufferInitDescriptor,
        BufferUsages, CommandEncoderDescriptor, ComputePassDescriptor, MapMode,
        PipelineLayoutDescriptor, RawComputePipelineDescriptor, SamplerBindingType,
        ShaderModuleDescriptor, ShaderSource, ShaderStages, TextureSampleType,
    };
    let points = probe_points();
    let bytes = (points.len() * size_of::<[f32; 4]>()) as u64;
    let layout = device.create_bind_group_layout(
        "ktx2_probe",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                texture_2d_array(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_sized(false, None),
            ),
        ),
    );
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("ktx2_probe"),
        source: ShaderSource::Wgsl(KTX2_PROBE_WGSL.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("ktx2_probe"),
        bind_group_layouts: &[&layout],
        push_constant_ranges: &[],
    });
    let pipeline = device.create_compute_pipeline(&RawComputePipelineDescriptor {
        label: Some("ktx2_probe"),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: default(),
        cache: None,
    });
    let points_buffer = device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some("ktx2_probe_points"),
        contents: bytemuck::cast_slice(&points),
        usage: BufferUsages::STORAGE,
    });
    let output = device.create_buffer(&BufferDescriptor {
        label: Some("ktx2_probe_samples"),
        size: bytes,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&BufferDescriptor {
        label: Some("ktx2_probe_readback"),
        size: bytes,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind_group = device.create_bind_group(
        "ktx2_probe",
        &layout,
        &BindGroupEntries::sequential((
            &atlas.texture_view,
            &atlas.sampler,
            points_buffer.as_entire_binding(),
            output.as_entire_binding(),
        )),
    );
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("ktx2_probe"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("ktx2_probe"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &*bind_group, &[]);
        pass.dispatch_workgroups(points.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
    queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    device.map_buffer(&slice, MapMode::Read, move |result| {
        // The receiver waits below; a closed channel only means the probe already failed.
        let _ = sender.send(result);
    });
    device.poll(bevy::render::render_resource::Maintain::Wait);
    receiver
        .recv()
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    let samples = bytemuck::cast_slice::<u8, [f32; 4]>(&slice.get_mapped_range()).to_vec();
    readback.unmap();
    Ok(samples)
}

/// The child of [`a_ktx2_atlas_samples_on_the_gpu_as_the_cpu_decode_of_the_same_file`]: the real
/// renderer with no window, the production upload of one KTX2 file, and the probe.
#[test]
#[ignore = "launched by the test above through gpu_run, offscreen"]
fn ktx2_sampling_child() {
    use client::offscreen::windowless_plugins;
    use client::render_compatibility::{run_render_app, RenderCompatibilityPlugin};

    let root = client::ResolvedAssetsRoot::resolve().expect("the shipped assets resolve");
    let mut app = App::new();
    app.add_plugins(windowless_plugins(
        client::presentation::GamePresentationPlugins.set(AssetPlugin {
            file_path: root
                .bevy_file_path()
                .expect("the assets path is UTF-8")
                .to_owned(),
            ..default()
        }),
    ));
    let probe = Ktx2Probe::default();
    app.add_plugins(RenderCompatibilityPlugin)
        .insert_resource(probe.clone())
        .add_systems(Startup, start_ktx2_probe)
        .add_systems(Update, finish_ktx2_probe);
    app.sub_app_mut(bevy::render::RenderApp)
        .insert_resource(probe)
        .add_systems(
            bevy::render::Render,
            run_ktx2_probe.in_set(bevy::render::RenderSet::Cleanup),
        );
    assert!(run_render_app(&mut app).is_success());
}
