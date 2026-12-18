//! Standalone terrain preview & real render verification binary.
//!
//! # Architectural Responsibilities
//! In accordance with Plan 21 §5.7b (`docs/plans/21b-plan-map-editor.md`),
//! this binary boots a real windowed Bevy application (1600x900), instantiates the production
//! shared terrain renderer ([`client::terrain`]), loads the map named by `--map` (default:
//! `maps/showcase_canyon.scmap.ron`, relative to the assets root) under the theme named by
//! `--theme` (default: the first entry of `catalog/terrain_themes.ron`) with the cliff shape of
//! the shipped unit catalog (`CliffShape::for_units`), and captures screenshots.
//!
//! `--pose all` (the default) captures the five canonical perspective poses below, with the
//! editor's cell grid drawn. `--pose topdown` captures one image, `topdown.png`: an orthographic
//! camera looking straight down at the map's centre, world `+x` to the right and world `+z` (the
//! map's cell `y`) down, at `TOPDOWN_PX_PER_UNIT` pixels per world unit, with every overlay off
//! (no grid) and the theme's own sun. The map is centred in the image, so pixel
//! `(800 + (x - w/2) * 8, 450 + (z - h/2) * 8)` shows world point `(x, z)` of a `w`×`h` map. This
//! `--topdown-at X,Z` (repeatable) instead captures `topdown_<i>.png` centred on each world
//! point, at `--topdown-px-per-unit` pixels per unit, with the same axes.
//!
//! Decals (plan `docs/plans/2026-12-16-map-look.md` D-7): the map's decoration sidecar is drawn
//! as a battle draws it; `--decor <file>` draws another sidecar's decals and `--no-decor` none.
//! `--pose closeup --closeup-at X,Z` (repeatable) captures `closeup_<i>.png` in perspective,
//! looking at the ground at each point from close by, overlays off: standing doodads are
//! measured there (`fog_of_war_gpu_tests`, T-9). `--fog-level <byte>` shades the whole map as fogged ground at that fog-field level with the
//! shipped fog-of-war look, its haze off so the fog's brightness can be measured. The decal GPU
//! test (`terrain_decal_gpu_tests`) uses these. This
//! binary only captures; the tiling measurement lives one layer up, in the diagnostics crate's
//! `tiling_report` binary, which reads the capture with that framing (plan
//! `docs/plans/2026-12-16-map-look.md` §6, T-1 and T-2). The five poses:
//! 1. `overview`: Full 64x64 battlefield overview (target (32, 32), distance 70).
//! 2. `p0_base`: Player 0 high plateau base with 45° staircase edges and ramp D (target (12, 12), distance 28).
//! 3. `mesa`: Two-level wall rows 35..=37, ramp G, and guard rails (target (32, 30), distance 24).
//! 4. `chasm`: Bottomless abyss rim into the void nebula backdrop (target (45, 8), distance 22).
//! 5. `ramp`: Close-up of the west ramp (cells x 26..=28, y 8..=11), where the upper plateau
//!    must end at the ramp's head (target (27.5, 9.5), distance 11, look-at height 4.5; plan
//!    `docs/plans/2026-11-09-ramp-geometry.md`).
//!
//! # Failure Modes & Exit Codes
//! - Exit `0`: Every screenshot of the pose set successfully written to disk.
//! - Exit `1`: Any pipeline shader compilation failure (`CachedPipelineState::Err`), or a
//!   [`PreviewError`] before the window opens (output directory, map, theme, or a map too large
//!   for the top-down framing), returned from `main` with its message.
//! - Exit `2`: Timeout exceeding 600 rendered frames before completing all captures.
//! - Exit `3`: The terrain hierarchy could not be spawned; the typed error is printed.

use asset_baker::doodads::decor::{resolve_decals, DecorFile};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::DoodadCatalog;
use asset_baker::{TerrainTheme, TerrainThemeCatalog, TerrainThemeError};
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::camera::{OrthographicProjection, Projection, ScalingMode};
use bevy::render::render_resource::{CachedPipelineState, PipelineCache};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use bevy::render::{Render, RenderApp};
use bevy::window::PresentMode;
use clap::Parser;
use client::fog_of_war::look::{FogLookError, FogOfWarLook};
use client::resolve_assets_dir;
use client::terrain::{
    create_fog_field_image, load_map_decals, spawn_terrain_owned, CliffShape, DecalLoadError,
    FogOfWarParams, TerrainChunks, TerrainDecals, TerrainLayers, TerrainMaterialHandle,
    TerrainPlugin,
};
use sim_core::catalog::{CatalogLoadError, RuntimeCatalogs};
use sim_map::map_format::{MapFile, MapFormatError};
use sim_map::GameMap;
use std::fs;
use std::num::NonZeroU8;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const EXIT_CODE_PIPELINE_ERROR: NonZeroU8 = NonZeroU8::MIN;
const EXIT_CODE_TIMEOUT: NonZeroU8 = NonZeroU8::MIN.saturating_add(1);
const EXIT_CODE_SPAWN_FAILED: NonZeroU8 = NonZeroU8::MIN.saturating_add(2);

/// Map previewed when `--map` is not given, relative to the assets root.
const PREVIEW_MAP: &str = "maps/showcase_canyon.scmap.ron";

/// Window size in pixels; the top-down framing is centred in it.
const WINDOW_SIZE: (f32, f32) = (1600.0, 900.0);

/// Pixels per world unit of the top-down pose (plan `2026-12-16-map-look` §6, T-1).
const TOPDOWN_PX_PER_UNIT: f32 = 8.0;

/// Height of the top-down camera above the ground plane, in world units: above every plateau.
const TOPDOWN_CAMERA_HEIGHT: f32 = 100.0;

/// Distance of the close-up camera from its ground point, world units.
const CLOSEUP_DISTANCE: f32 = 6.0;

/// Why the preview could not start.
#[derive(Debug, thiserror::Error)]
enum PreviewError {
    /// The screenshot directory could not be created.
    #[error("cannot create the screenshot directory {path:?}: {source}")]
    OutputDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The preview map could not be loaded, decoded or converted.
    #[error("cannot load the preview map {path:?}: {source}")]
    Map {
        path: PathBuf,
        #[source]
        source: MapFormatError,
    },
    /// The terrain theme catalog could not be loaded.
    #[error(transparent)]
    Themes(#[from] TerrainThemeError),
    /// The unit catalog, whose ground bodies set the cliff shape, could not be loaded.
    #[error(transparent)]
    Catalog(#[from] CatalogLoadError),
    /// The theme catalog lists no theme to default to.
    #[error("the terrain theme catalog {0:?} lists no theme")]
    NoTheme(PathBuf),
    /// `--theme` names no theme of the catalog.
    #[error("no terrain theme {slug:?} in {catalog:?}")]
    UnknownTheme { slug: String, catalog: PathBuf },
    /// The map is too large for the window at the top-down scale.
    #[error(
        "a {width}x{height} map does not fit the {}x{} window at {TOPDOWN_PX_PER_UNIT} px per unit",
        WINDOW_SIZE.0, WINDOW_SIZE.1
    )]
    TopDownDoesNotFit { width: u32, height: u32 },
    /// The decoration sidecar or the doodad catalog could not be loaded or validated.
    #[error(transparent)]
    Decals(#[from] DecalLoadError),
    /// The shipped fog-of-war look could not be loaded.
    #[error(transparent)]
    Fog(#[from] FogLookError),
}

/// Which captures a run takes.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum PoseSet {
    /// The five canonical perspective poses, editor grid on.
    All,
    /// One orthographic top-down capture of the whole map, every overlay off.
    Topdown,
    /// One perspective capture `closeup_<i>.png` per `--closeup-at` point, looking at the ground
    /// there from [`CLOSEUP_DISTANCE`] at the canonical poses' pitch, every overlay off: the
    /// view in which standing doodads are measured (their billboards lie in the view plane, so a
    /// top-down capture would see them flat on the ground).
    Closeup,
}

/// CLI command line options for `terrain_preview`.
#[derive(Parser, Debug)]
#[command(author, version, about = "Terrain preview and pipeline verification")]
struct CliArgs {
    /// Directory where the five output screenshot PNGs will be saved.
    #[arg(long)]
    out: PathBuf,

    /// Slug of the terrain theme to render (default: the first theme of the catalog).
    #[arg(long)]
    theme: Option<String>,

    /// Map to render: an absolute path, or one relative to the assets root.
    #[arg(long, default_value = PREVIEW_MAP)]
    map: PathBuf,

    /// The captures to take.
    #[arg(long, value_enum, default_value_t = PoseSet::All)]
    pose: PoseSet,

    /// Top-down pose only: capture `topdown_<i>.png` centred on each world point `X,Z`
    /// (repeatable) instead of the whole map.
    #[arg(long = "topdown-at", value_parser = parse_point)]
    topdown_at: Vec<Vec2>,

    /// Close-up pose only: capture `closeup_<i>.png` looking at each world point `X,Z`
    /// (repeatable) on the ground.
    #[arg(long = "closeup-at", value_parser = parse_point)]
    closeup_at: Vec<Vec2>,

    /// Top-down scale in pixels per world unit.
    #[arg(long, default_value_t = TOPDOWN_PX_PER_UNIT)]
    topdown_px_per_unit: f32,

    /// A decoration sidecar whose decals are drawn (absolute, or relative to the assets root)
    /// instead of the map's own.
    #[arg(long, conflicts_with = "no_decor")]
    decor: Option<PathBuf>,

    /// Draw no decals, even where the map has a sidecar.
    #[arg(long)]
    no_decor: bool,

    /// Shade every cell as fogged ground at this fog-field level (0 to 255) with the shipped
    /// fog-of-war look, its haze off.
    #[arg(long)]
    fog_level: Option<u8>,
}

/// Parses `X,Z` into a world point.
fn parse_point(text: &str) -> Result<Vec2, String> {
    let (x, z) = text
        .split_once(',')
        .ok_or_else(|| format!("'{text}' is not X,Z"))?;
    let parse = |v: &str| {
        v.trim()
            .parse::<f32>()
            .map_err(|e| format!("'{v}' in '{text}': {e}"))
    };
    Ok(Vec2::new(parse(x)?, parse(z)?))
}

/// The map and theme the preview renders, loaded before the app starts.
#[derive(Resource)]
struct PreviewScene {
    assets_dir: PathBuf,
    map: GameMap,
    theme: TerrainTheme,
    /// The cliff shape of the shipped unit catalog's ground bodies, as a battle draws it.
    cliff_shape: CliffShape,
    /// The decals drawn, if any.
    decals: Option<TerrainDecals>,
    /// The doodad sprites of the same sidecar (plan `2026-12-16-map-look` D-10).
    doodads: Option<client::doodads::MapDoodads>,
    /// The fog look and the field level every cell is shaded at, with `--fog-level`.
    fog: Option<(FogOfWarParams, u8)>,
}

impl PreviewScene {
    /// Loads the map `map` (absolute, or relative to `assets_dir`) and the theme `slug` (or the
    /// catalog's first) from `assets_dir`.
    fn load(assets_dir: PathBuf, args: &CliArgs) -> Result<Self, PreviewError> {
        let (map, slug) = (args.map.as_path(), args.theme.as_deref());
        let map_path = assets_dir.join(map);
        let doc = MapFile::load(&map_path)
            .and_then(|file| file.decode())
            .map_err(|source| PreviewError::Map {
                path: map_path.clone(),
                source,
            })?;
        let site = DecorSite::from_document(&doc);
        let map = doc.to_game_map().map_err(|source| PreviewError::Map {
            path: map_path,
            source,
        })?;
        let themes_path = assets_dir.join("catalog/terrain_themes.ron");
        let catalog = TerrainThemeCatalog::load(&themes_path)?;
        let theme = match slug {
            Some(slug) => catalog
                .get(slug)
                .ok_or_else(|| PreviewError::UnknownTheme {
                    slug: slug.to_string(),
                    catalog: themes_path.clone(),
                })?,
            None => catalog
                .themes
                .first()
                .ok_or_else(|| PreviewError::NoTheme(themes_path.clone()))?,
        }
        .clone();
        // The same runtime loader the battle uses, so the preview draws the battle's cliffs.
        let catalogs = RuntimeCatalogs::load_from_directory(assets_dir.join("catalog"))?;
        let decals = load_decals(&assets_dir, args, &theme.slug, &site)?;
        let doodads = load_doodads(&assets_dir, args, &theme.slug, &site)?;
        let fog = match args.fog_level {
            Some(level) => {
                let mut params = FogOfWarLook::load(&assets_dir)?.params();
                params.fogged.z = 0.0;
                params.unexplored.z = 0.0;
                Some((params, level))
            }
            None => None,
        };
        Ok(Self {
            cliff_shape: CliffShape::for_units(&catalogs.units),
            assets_dir,
            map,
            theme,
            decals,
            doodads,
            fog,
        })
    }
}

/// The decals `args` ask for: none, another sidecar's, or the map's own.
fn load_decals(
    assets_dir: &Path,
    args: &CliArgs,
    theme: &str,
    map: &DecorSite,
) -> Result<Option<TerrainDecals>, PreviewError> {
    if args.no_decor {
        return Ok(None);
    }
    let Some(decor) = &args.decor else {
        return Ok(load_map_decals(assets_dir, &args.map, theme, map)?);
    };
    let file = DecorFile::load(&assets_dir.join(decor)).map_err(DecalLoadError::from)?;
    let catalog = DoodadCatalog::load_from_assets(assets_dir).map_err(DecalLoadError::from)?;
    let doodads = catalog.theme(theme).map_err(DecalLoadError::from)?.clone();
    let layout = resolve_decals(&file, theme, &doodads, map).map_err(DecalLoadError::from)?;
    Ok((!layout.is_empty()).then_some(TerrainDecals {
        theme: doodads,
        layout,
    }))
}

/// The doodad sprites `args` ask for: none, another sidecar's, or the map's own.
fn load_doodads(
    assets_dir: &Path,
    args: &CliArgs,
    theme: &str,
    map: &DecorSite,
) -> Result<Option<client::doodads::MapDoodads>, PreviewError> {
    if args.no_decor {
        return Ok(None);
    }
    let Some(decor) = &args.decor else {
        return Ok(client::doodads::load_map_doodads(
            assets_dir, &args.map, theme, map,
        )?);
    };
    let file = DecorFile::load(&assets_dir.join(decor)).map_err(DecalLoadError::from)?;
    let catalog = DoodadCatalog::load_from_assets(assets_dir).map_err(DecalLoadError::from)?;
    let doodads = catalog.theme(theme).map_err(DecalLoadError::from)?.clone();
    let layout = asset_baker::doodads::decor::resolve_sprites(&file, theme, &doodads, map)
        .map_err(DecalLoadError::from)?;
    Ok(
        (!layout.sprites.is_empty()).then_some(client::doodads::MapDoodads {
            theme: doodads,
            layout,
        }),
    )
}

/// Creates `path` and its parents.
fn create_output_directory(path: &Path) -> Result<(), PreviewError> {
    fs::create_dir_all(path).map_err(|source| PreviewError::OutputDirectory {
        path: path.to_path_buf(),
        source,
    })
}

/// Camera pose specification.
#[derive(Debug, Clone, Copy)]
struct CameraPose {
    name: &'static str,
    target: Vec2,
    distance: f32,
    look_at_y: f32,
}

const POSES: [CameraPose; 5] = [
    CameraPose {
        name: "overview",
        target: Vec2::new(32.0, 32.0),
        distance: 70.0,
        look_at_y: 3.0,
    },
    CameraPose {
        name: "p0_base",
        target: Vec2::new(12.0, 12.0),
        distance: 28.0,
        look_at_y: 6.0,
    },
    CameraPose {
        name: "mesa",
        target: Vec2::new(32.0, 30.0),
        distance: 24.0,
        look_at_y: 6.0,
    },
    CameraPose {
        name: "chasm",
        target: Vec2::new(45.0, 8.0),
        distance: 22.0,
        look_at_y: 0.0,
    },
    CameraPose {
        name: "ramp",
        target: Vec2::new(27.5, 9.5),
        distance: 11.0,
        look_at_y: 4.5,
    },
];

/// One capture: its file stem and its camera transform.
#[derive(Debug, Clone)]
struct Shot {
    name: String,
    transform: Transform,
}

/// The framing asked for: the top-down scale and the points to centre on (none: the whole
/// map), and the close-up ground points (world `x`, ground height, world `z`).
struct TopDownFraming<'a> {
    px_per_unit: f32,
    at: &'a [Vec2],
    closeup: Vec<Vec3>,
}

/// The shots of `set` for a `width`×`height` map.
///
/// # Errors
/// [`PreviewError::TopDownDoesNotFit`] when the top-down framing cannot hold the map.
#[expect(
    clippy::cast_precision_loss,
    reason = "map sides are at most a few hundred cells"
)]
fn shots(
    set: PoseSet,
    width: u32,
    height: u32,
    framing: &TopDownFraming<'_>,
) -> Result<Vec<Shot>, PreviewError> {
    // Looking down -Y with screen-up along world -Z puts world +X right and +Z down.
    let above = |x: f32, z: f32| {
        let centre = Vec3::new(x, 0.0, z);
        Transform::from_translation(centre + Vec3::Y * TOPDOWN_CAMERA_HEIGHT)
            .looking_at(centre, Vec3::NEG_Z)
    };
    match set {
        PoseSet::All => Ok(POSES
            .iter()
            .map(|pose| Shot {
                name: pose.name.to_string(),
                transform: compute_pose_transform(pose),
            })
            .collect()),
        PoseSet::Closeup => Ok(framing
            .closeup
            .iter()
            .enumerate()
            .map(|(i, &point)| Shot {
                name: format!("closeup_{i}"),
                transform: closeup_transform(point),
            })
            .collect()),
        PoseSet::Topdown if !framing.at.is_empty() => Ok(framing
            .at
            .iter()
            .enumerate()
            .map(|(i, point)| Shot {
                name: format!("topdown_{i}"),
                transform: above(point.x, point.y),
            })
            .collect()),
        PoseSet::Topdown => {
            let (w, h) = (width as f32, height as f32);
            let scale = framing.px_per_unit;
            if w * scale > WINDOW_SIZE.0 || h * scale > WINDOW_SIZE.1 {
                return Err(PreviewError::TopDownDoesNotFit { width, height });
            }
            Ok(vec![Shot {
                name: "topdown".to_string(),
                transform: above(w / 2.0, h / 2.0),
            }])
        }
    }
}

/// The camera projection of `set`: Bevy's default perspective, or an orthographic projection at
/// `px_per_unit` pixels per world unit.
fn projection(set: PoseSet, px_per_unit: f32) -> Projection {
    match set {
        PoseSet::All | PoseSet::Closeup => Projection::default(),
        PoseSet::Topdown => Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::WindowSize,
            scale: 1.0 / px_per_unit,
            far: 2.0 * TOPDOWN_CAMERA_HEIGHT,
            ..OrthographicProjection::default_3d()
        }),
    }
}

fn compute_pose_transform(pose: &CameraPose) -> Transform {
    let pitch_rad = 55.0 * (std::f32::consts::PI / 180.0);
    let rotation = Quat::from_rotation_x(-pitch_rad);
    let offset = rotation * Vec3::new(0.0, 0.0, pose.distance);
    let ground_center = Vec3::new(pose.target.x, 0.0, pose.target.y);
    let eye_pos = ground_center + offset;
    let look_at_pos = Vec3::new(pose.target.x, pose.look_at_y, pose.target.y);
    Transform::from_translation(eye_pos).looking_at(look_at_pos, Vec3::Y)
}

/// The close-up camera of ground point `point`: [`CLOSEUP_DISTANCE`] away at the canonical
/// poses' pitch, looking at it.
fn closeup_transform(point: Vec3) -> Transform {
    let pitch_rad = 55.0 * (std::f32::consts::PI / 180.0);
    let offset = Quat::from_rotation_x(-pitch_rad) * Vec3::new(0.0, 0.0, CLOSEUP_DISTANCE);
    Transform::from_translation(point + offset).looking_at(point, Vec3::Y)
}

/// Pipeline creation synchronization between `RenderApp` and `MainApp`.
#[derive(Resource, Clone)]
struct PipelineSync {
    has_pending: Arc<AtomicBool>,
    has_error: Arc<AtomicBool>,
}

/// State of capture progression across the five camera poses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepState {
    WaitingForReadiness,
    Settling(u32),
    Capturing,
    WaitingForFile,
}

#[derive(Resource)]
struct PreviewState {
    out_dir: PathBuf,
    pose_set: PoseSet,
    px_per_unit: f32,
    shots: Vec<Shot>,
    current_pose_idx: usize,
    step_state: StepState,
    total_frames: u32,
}

#[derive(Component)]
struct PreviewCamera;

fn main() -> Result<AppExit, PreviewError> {
    let args = CliArgs::parse();
    create_output_directory(&args.out)?;
    let scene = PreviewScene::load(resolve_assets_dir(), &args)?;
    let framing = TopDownFraming {
        px_per_unit: args.topdown_px_per_unit,
        at: &args.topdown_at,
        closeup: args
            .closeup_at
            .iter()
            .map(|p| {
                Vec3::new(
                    p.x,
                    client::doodads::ground_height(&scene.map, p.x, p.y),
                    p.y,
                )
            })
            .collect(),
    };
    let shots = shots(args.pose, scene.map.width(), scene.map.height(), &framing)?;

    let pipeline_sync = PipelineSync {
        has_pending: Arc::new(AtomicBool::new(true)),
        has_error: Arc::new(AtomicBool::new(false)),
    };

    let mut app = App::new();

    app.add_plugins(
        client::presentation::GamePresentationPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Space Scuffle — Terrain Preview & Render Verification".into(),
                resolution: WINDOW_SIZE.into(),
                present_mode: PresentMode::AutoNoVsync,
                ..default()
            }),
            ..default()
        }),
    )
    .add_plugins((
        TerrainPlugin,
        client::doodads::DoodadPlugin,
        client::render_compatibility::RenderCompatibilityPlugin,
    ))
    .insert_resource(pipeline_sync.clone())
    .insert_resource(scene)
    .insert_resource(PreviewState {
        out_dir: args.out,
        pose_set: args.pose,
        px_per_unit: args.topdown_px_per_unit,
        shots,
        current_pose_idx: 0,
        step_state: StepState::WaitingForReadiness,
        total_frames: 0,
    })
    .add_systems(Startup, setup_preview_scene)
    .add_systems(PostStartup, apply_preview_fog)
    .add_systems(Update, update_preview_poses);

    // Register RenderApp system monitoring shader pipeline cache errors
    let render_app = app.sub_app_mut(RenderApp);
    render_app.insert_resource(pipeline_sync);
    render_app.add_systems(Render, check_render_pipelines);

    Ok(client::render_compatibility::run_render_app(&mut app))
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
fn setup_preview_scene(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut terrain_materials: ResMut<'_, Assets<client::terrain::TerrainMaterial>>,
    mut doodad_materials: ResMut<'_, Assets<client::doodads::DoodadMaterial>>,
    mut std_materials: ResMut<'_, Assets<StandardMaterial>>,
    mut images: ResMut<'_, Assets<Image>>,
    scene: Res<'_, PreviewScene>,
    state: Res<'_, PreviewState>,
    mut exit_events: EventWriter<'_, AppExit>,
) {
    // The top-down and close-up captures are measured, so they draw no overlay; the canonical
    // perspective poses keep the terrain's default overlays (the editor grid).
    let overlay_flags = (state.pose_set != PoseSet::All).then_some(0);
    // Spawn terrain hierarchy, lighting, and void backdrop
    let fog_field = match spawn_terrain_owned(
        &mut commands,
        &mut meshes,
        &mut terrain_materials,
        &mut std_materials,
        &mut images,
        &scene.theme,
        scene.map.clone(),
        scene.cliff_shape,
        &scene.assets_dir,
        None,
        overlay_flags,
        TerrainLayers {
            fog_of_war: scene.fog.map(|(params, _)| params),
            creep: None,
        },
        scene.decals.as_ref(),
    ) {
        Ok(fog_field) => fog_field,
        Err(error) => {
            eprintln!("CRITICAL: cannot spawn the terrain hierarchy: {error}; exiting code 3");
            exit_events.send(AppExit::Error(EXIT_CODE_SPAWN_FAILED));
            return;
        }
    };
    if let Some(doodads) = &scene.doodads {
        let spawn = client::doodads::DoodadSpawn {
            map: &scene.map,
            assets_dir: &scene.assets_dir,
            fog_field,
            fog_of_war: scene.fog.map(|(params, _)| params),
            owner: None,
        };
        if let Err(error) = client::doodads::spawn_doodads(
            &mut commands,
            &mut meshes,
            &mut doodad_materials,
            &mut images,
            doodads,
            spawn,
        ) {
            eprintln!("CRITICAL: cannot spawn the doodads: {error}; exiting code 3");
            exit_events.send(AppExit::Error(EXIT_CODE_SPAWN_FAILED));
            return;
        }
    }

    // Spawn the 3D camera at the first shot
    let initial_transform = state
        .shots
        .first()
        .map_or_else(Transform::default, |shot| shot.transform);
    commands.spawn((
        Camera3d::default(),
        projection(state.pose_set, state.px_per_unit),
        initial_transform,
        PreviewCamera,
    ));
}

/// With `--fog-level`, replaces the terrain's fog field by one whose every cell is at that
/// level. The battle writes its field in the render world; the preview has no fog field
/// writer, so it binds a new, filled one once.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn apply_preview_fog(
    scene: Res<'_, PreviewScene>,
    handle: Option<Res<'_, TerrainMaterialHandle>>,
    mut materials: ResMut<'_, Assets<client::terrain::TerrainMaterial>>,
    mut doodad_materials: ResMut<'_, Assets<client::doodads::DoodadMaterial>>,
    mut images: ResMut<'_, Assets<Image>>,
) {
    let (Some((_, level)), Some(handle)) = (scene.fog, handle) else {
        return;
    };
    let mut field = create_fog_field_image(scene.map.width(), scene.map.height());
    field.data.fill(level);
    let field = images.add(field);
    if let Some(material) = materials.get_mut(&handle.0) {
        material.extension.fog_field = field.clone();
    }
    // The doodads share the terrain's field (D-10).
    for (_, material) in doodad_materials.iter_mut() {
        material.fog_field = field.clone();
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn check_render_pipelines(pipeline_cache: Res<'_, PipelineCache>, sync: Res<'_, PipelineSync>) {
    for p in pipeline_cache.pipelines() {
        if let CachedPipelineState::Err(ref err) = p.state {
            eprintln!("CRITICAL: Pipeline cache compilation error: {err:?}");
            sync.has_error.store(true, Ordering::SeqCst);
            return;
        }
    }

    let pending = pipeline_cache.pipelines().any(|p| {
        matches!(
            p.state,
            CachedPipelineState::Queued | CachedPipelineState::Creating(..)
        )
    }) || pipeline_cache.waiting_pipelines().next().is_some();

    sync.has_pending.store(pending, Ordering::SeqCst);
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn update_preview_poses(
    mut commands: Commands<'_, '_>,
    mut state: ResMut<'_, PreviewState>,
    sync: Res<'_, PipelineSync>,
    terrain_chunks: Res<'_, TerrainChunks>,
    mut cam_query: Query<'_, '_, &mut Transform, With<PreviewCamera>>,
    mut exit_events: EventWriter<'_, AppExit>,
) {
    if sync.has_error.load(Ordering::SeqCst) {
        eprintln!("CRITICAL: Pipeline cache error detected; exiting code 1");
        exit_events.send(AppExit::Error(EXIT_CODE_PIPELINE_ERROR));
        return;
    }

    // 600-frame timeout guard
    if state.total_frames >= 600 {
        eprintln!("CRITICAL TIMEOUT: Exceeded 600 frames waiting for terrain preview completion");
        exit_events.send(AppExit::Error(EXIT_CODE_TIMEOUT));
        return;
    }
    state.total_frames += 1;

    if state.current_pose_idx >= state.shots.len() {
        println!(
            "All {} poses successfully written to disk. Exiting 0.",
            state.shots.len()
        );
        exit_events.send(AppExit::Success);
        return;
    }

    let pose = state.shots[state.current_pose_idx].clone();

    // Ensure camera transform matches current pose
    if let Ok(mut transform) = cam_query.get_single_mut() {
        *transform = pose.transform;
    }

    let chunks_ready = terrain_chunks.chunks.iter().all(|c| !c.dirty);
    let pipeline_ready = !sync.has_pending.load(Ordering::SeqCst);

    match state.step_state {
        StepState::WaitingForReadiness => {
            if chunks_ready && pipeline_ready {
                state.step_state = StepState::Settling(0);
            }
        }
        StepState::Settling(f) => {
            if f >= 3 {
                state.step_state = StepState::Capturing;
            } else {
                state.step_state = StepState::Settling(f + 1);
            }
        }
        StepState::Capturing => {
            let file_path = state.out_dir.join(format!("{}.png", pose.name));
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(file_path));
            state.step_state = StepState::WaitingForFile;
        }
        StepState::WaitingForFile => {
            let file_path = state.out_dir.join(format!("{}.png", pose.name));
            if file_path.exists() {
                if let Ok(meta) = fs::metadata(&file_path) {
                    if meta.len() > 1024 {
                        println!(
                            "Successfully captured pose '{}' ({} bytes)",
                            pose.name,
                            meta.len()
                        );
                        state.current_pose_idx += 1;
                        state.step_state = StepState::WaitingForReadiness;

                        if state.current_pose_idx >= state.shots.len() {
                            println!("All poses captured successfully! Exiting 0.");
                            exit_events.send(AppExit::Success);
                        }
                    }
                }
            }
        }
    }
}
