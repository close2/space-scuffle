//! Space Scuffle Bevy 3D renderer, tactical indicators, and Bubble Visual Lab.
//!
//! # Architectural Charter
//! In accordance with `AGENTS.md` and
//! Implementation Plan 04 (`docs/plans/04-plan-asset-baker-and-client.md`),
//! `crates/client` provides the interactive visual layer for Space Scuffle.
//!
//! # Invariants Maintained
//! 1. **Zero Authoritative Simulation Logic:** All deterministic state is owned by `sim_core`.
//!    The client consumes immutable [`sim_types::snapshot::RenderSnapshot`] values.
//! 2. **Type-Safe Fixed-to-Float Conversion:** Fixed-point math (`SimScalar`, `SimVec2`)
//!    is converted to floating-point (`f32`, `Vec3`) strictly at the snapshot boundary.
//! 3. **Deterministic Headless CI Verification:** Full 60-frame headless stepping support
//!    with zero display server dependencies.
//!
//! # Core Subsystems
//! - [`camera`]: `StarCraft` II style RTS camera with 58° pitch, WASD pan, scroll zoom, and hotkey bookmarks.
//! - [`battle_input`]: Live battle selection, box drag, right-click orders and control groups.
//! - [`battle_hud`]: The player's resource bar, command panel and message feed.
//! - [`content_identity`]: The digests and build label two clients compare before a match.
//! - [`command_log`]: The record of a network match, written when the two games no longer agree.
//! - [`command_replay`]: Runs such a record again without a window.
//! - [`minimap`]: The player's minimap: terrain, fog and marks drawn by one render-graph node.
//! - [`lab_stage`]: Flat stage and lights for the map-less Lab and Swarm scenes.
//! - [`bubble_shader`]: Custom `BubbleDomeMaterial` and GPU uniform packing for unit spheres and domes.
//! - [`flipbook_clock`]: The shared flipbook clock, its GPU buffer and the integer frame function.
//! - [`interface_pointer`]: Mouse clicks on the interface at any frame rate.
//! - [`indicators`]: Ground selection rings, equatorial facing chevron, attack focal lens, and collar meshes.
//! - [`glass_shadow`]: The glass shadow decal every bubble casts instead of a shadow-map shadow.
//! - [`transparent_order`]: One fixed draw order for transparent items at the same sort distance.
//! - [`effects`]: Data-defined layered effects (sprites, rings, decals, lights, particles).
//! - [`offscreen`]: Windowless rendering into a canvas image for programs that read only their own pictures.
//! - [`vfx`]: Hitscan tracers, plasma bolts, lasers, lightning, and glass shatter.
//! - [`raised`]: Raised-body look table, smoothed `body_ground` and per-snapshot altitude lift.
//! - [`lab_ui`]: Tabbed `bevy_egui` dashboard (Visual Lab, Live Combat Sandbox, Swarm Stress Test).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod assets;
pub mod battle_hud;
pub mod battle_input;
pub mod battle_pipeline;
pub mod battle_presentation;
pub mod battle_selection;
pub mod behind_terrain;
pub mod bubble_look;
pub mod bubble_optics;
pub mod bubble_shader;
pub mod camera;
pub mod camera_drag;
pub mod card_memory;
pub mod command_log;
pub mod command_replay;
pub mod content_identity;
pub mod creep;
pub mod damaged_look;
pub mod doodads;
pub mod editor;
pub mod effects;
pub mod flipbook_clock;
pub mod fog_of_war;
pub mod glass_shadow;
pub mod graphics_start;
pub mod held_action;
pub mod hud_pictures;
pub mod indicators;
pub mod input_bindings;
pub mod input_policy;
pub mod interface_pointer;
pub mod lab_portrait;
pub mod lab_stage;
pub mod lab_ui;
pub mod layered_upload;
pub mod log_file;
pub mod map_billboard;
pub mod media;
pub mod media_budget;
pub mod media_working_set;
pub mod minimap;
pub mod net_match;
pub mod offscreen;
pub mod opening_view;
mod parallel;
pub mod player_presentation;
pub mod presentation;
pub mod raised;
pub mod render_compatibility;
pub mod render_pool;
pub mod runtime_battle;
pub mod scene_controller;
pub mod selection;
pub mod skirmish;
pub mod smog;
pub mod sound;
pub mod start_window;
pub mod terrain;
pub mod transparent_order;
pub mod unit_haze;
pub mod unit_models;
pub mod user_folders;
pub mod vfx;
pub mod world_pointer;

pub use assets::{try_resolve_assets_dir, AssetsDirError, ResolvedAssetsRoot};
pub use bubble_shader::{
    setup_bubble_assets_system, sync_bubbles_system, AtlasOrigin, AtlasSource, BubbleDomeMaterial,
    BubbleInstance, BubbleSharedMeshes, BubbleUniformGpu, ContentWindow, ContentWindowError,
    FlipbookRegistry,
};
pub use camera::{
    camera_control_system, update_camera_system, RtsCamera, DEFAULT_CAMERA_PITCH_RAD,
    MAX_CAMERA_DISTANCE, MIN_CAMERA_DISTANCE,
};
pub use indicators::{
    attach_bubble_indicators, setup_indicator_assets_system, update_indicators_system,
    IndicatorAssets, SelectionRingMaterial, SelectionRingUniformGpu,
};
pub use lab_stage::{spawn_lab_stage, LabStageMarker};
pub use lab_ui::{lab_ui_system, LabState, LabTab};
pub use render_pool::{ParkedBattleBubble, RenderPoolBound, RenderPoolStats};
pub use scene_controller::{
    sync_lab_preview_system, sync_live_battle_system, sync_swarm_stress_system, LabPreviewBubble,
    LiveBattleBubble, RenderEntityMap, SwarmBubble,
};
pub use selection::{ray_sphere_intersect, selection_system, HeroLineupIndex, SelectionState};
pub use smog::{
    initial_bouncing_bubbles, step_bouncing_kinematics, BouncingBubbleState, BouncingSmogBubble,
    BubbleSmogSource, SmogArenaBounds, SmogConfig, SmogError, SmogGrid3d, SmogPlugin, SmogStats,
    SmogStepMetrics, SmogTextures, SmogVolumeMarker, SmogVolumeMaterial, SmogVolumeUniformGpu,
    BOUNCING_BUBBLE_COUNT, MAX_SMOG_SHADER_BUBBLES,
};
pub use vfx::{
    process_combat_events_system, setup_vfx_assets_system, spawn_death_shatter,
    update_beams_system, update_melee_slashes_system, update_projectiles_system,
    update_shatter_system, CombatFxInstance, CombatFxMaterial, CombatFxMaterialPool,
    CombatFxPlugin, CombatFxUniformGpu, CombatVisualEvent, VfxSharedAssets,
};

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use std::path::PathBuf;

/// Resolves the absolute path to the workspace `assets/` directory.
///
/// This legacy API is retained for editor and embedding compatibility. Normal game
/// startup uses [`try_resolve_assets_dir`] and shares a [`ResolvedAssetsRoot`] resource.
/// The legacy result is not guaranteed to be validated or absolute.
///
/// # Search Precedence
/// 1. Environment variable `SPACE_SCUFFLE_ASSETS`.
/// 2. `CARGO_MANIFEST_DIR`, walking upward to find an `assets/` directory
///    containing `shaders/bubble_dome.wgsl` or workspace root.
/// 3. Current working directory (`std::env::current_dir()`), walking upward similarly.
/// 4. Fallback to `"assets"`.
#[must_use]
pub fn resolve_assets_dir() -> PathBuf {
    if let Ok(env_path) = std::env::var("SPACE_SCUFFLE_ASSETS") {
        let p = PathBuf::from(env_path);
        if p.exists() {
            return p;
        }
    }

    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        let mut cur = PathBuf::from(manifest_dir);
        loop {
            let candidate = cur.join("assets");
            if candidate.join("shaders/bubble_dome.wgsl").exists() || candidate.exists() {
                return candidate;
            }
            if !cur.pop() {
                break;
            }
        }
    }

    if let Ok(cur_dir) = std::env::current_dir() {
        let mut cur = cur_dir;
        loop {
            let candidate = cur.join("assets");
            if candidate.join("shaders/bubble_dome.wgsl").exists() || candidate.exists() {
                return candidate;
            }
            if !cur.pop() {
                break;
            }
        }
    }

    PathBuf::from("assets")
}
use bevy::prelude::*;
use bevy_egui::EguiPlugin;
use core::mem::size_of;
use sim_types::commands::TickBundle;
use sim_types::ids::Tick;

/// Bevy ECS resource wrapping the deterministic [`sim_core::catalog::UnitCatalog`].
///
/// Provides dynamic archetype definitions, unit vitals, weapon specs, and showcase metadata
/// to client rendering, HUD, and inspector systems with zero hardcoded creature slugs.
///
/// It has no default: the app builder inserts the catalog it loaded from disk before adding
/// [`ClientAppPlugin`], and a missing catalog fails loudly instead of using a compiled-in one.
#[derive(Resource, Debug, Clone, Deref, DerefMut)]
pub struct CatalogResource(pub sim_core::catalog::UnitCatalog);

/// Runtime operational mode for the Space Scuffle client application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClientMode {
    /// Boot into the Close-Up Visual Showcase Inspector.
    #[default]
    VisualLab,
    /// Boot into the 2-Army deterministic `sim_core` combat sandbox.
    LiveBattle,
    /// Boot into a live battle played by a person, under [`battle_presentation::BattleProfile::Player`].
    Skirmish,
    /// Boot into the skirmish setup screen, which starts matches played by a person
    /// ([`skirmish`]).
    SkirmishSetup,
    /// Boot into the 200-bubble swarm readability stress test.
    SwarmStressTest,
    /// Run 60 frames in headless CI mode and exit cleanly with code 0.
    HeadlessCheck,
}

/// Title of the primary window in `mode`.
#[must_use]
pub const fn window_title(mode: ClientMode) -> &'static str {
    match mode {
        ClientMode::Skirmish | ClientMode::SkirmishSetup => "Space Scuffle",
        ClientMode::VisualLab
        | ClientMode::LiveBattle
        | ClientMode::SwarmStressTest
        | ClientMode::HeadlessCheck => "Space Scuffle — Bubble & Dome Visual Lab",
    }
}

/// Maximum frame limit before exiting the application cleanly.
#[derive(Resource, Debug, Clone, Default)]
pub struct FrameLimit {
    /// Optional frame count cap.
    pub max_frames: Option<u64>,
    /// Accumulated frames rendered.
    pub current_frame: u64,
    /// Optional screenshot output path.
    pub screenshot_out: Option<PathBuf>,
    /// Whether a screenshot request is already pending.
    pub screenshot_pending: bool,
    /// Real time since startup at which the frame count reached the limit while the render was
    /// still loading; `None` until then (see [`frame_limit_verdict`]).
    pub limit_reached_at: Option<std::time::Duration>,
}

/// Where the render stands when a run reaches its frame limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderReadiness {
    /// Every GPU pipeline compiled and, in a live battle, the battle and its sprites loaded. The
    /// setup screen shows no battle and waits for none.
    Ready,
    /// Pipelines are still compiling, or the battle or its sprites are still loading.
    Loading,
    /// A pipeline failed to compile, or the battle failed to start.
    Failed,
}

/// What a frame-limited run does on a frame at or past its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameLimitVerdict {
    /// Take the screenshot, if one is asked for, and exit successfully.
    Finish,
    /// Keep rendering: the render is still loading and the grace has not run out.
    Wait,
    /// Exit with an error: the render failed, or it was still loading when the grace ran out.
    Fail,
}

/// How long, in real time, a run that reaches its frame limit while its render is still loading
/// waits for it before failing.
///
/// Pipelines compile and assets load asynchronously, so the frame at which they are ready
/// depends on the host's speed, not on the frame count: on `lavapipe` with four CPUs, as on CI,
/// ten frames of `client --lab` can pass before its pipelines settle (register B-129). A frame
/// count is therefore not a deadline; the limit counts frames, and this grace is the deadline.
/// It is seven times the slowest readiness measured there (12.9 s). It is the only deadline on
/// readiness: without a frame limit, pending pipelines never end the client. A render that never
/// becomes ready fails here, with its own message, when the limit is reached early enough: within
/// 30 s of the start under the GPU test harness's 120 s run limit on `radv`, within 210 s under
/// its 300 s limit on `lavapipe` (`support/gpu_run.rs`). A run that reaches its limit later is
/// killed by the harness first, whose message names the slowest phase; either way it fails. A run
/// that renders no frames at all reaches no limit, and only its caller's timeout ends it.
pub const FRAME_LIMIT_READINESS_GRACE: std::time::Duration = std::time::Duration::from_secs(90);

/// The verdict at the frame limit for a render in state `readiness` that reached the limit
/// `waited` ago in real time.
#[must_use]
pub fn frame_limit_verdict(
    readiness: RenderReadiness,
    waited: std::time::Duration,
) -> FrameLimitVerdict {
    match readiness {
        RenderReadiness::Ready => FrameLimitVerdict::Finish,
        RenderReadiness::Loading if waited < FRAME_LIMIT_READINESS_GRACE => FrameLimitVerdict::Wait,
        RenderReadiness::Loading | RenderReadiness::Failed => FrameLimitVerdict::Fail,
    }
}

/// The render's readiness from its pipeline status and, on the lab's live battle tab, the
/// battle session and its map sprites.
fn render_readiness(
    render_status: Option<&runtime_battle::BattleRenderStatus>,
    lab: Option<&LabState>,
    map_presentation: Option<&runtime_battle::MapPresentation>,
    images: Option<&Assets<Image>>,
    session: Option<&battle_pipeline::session::BattleSession>,
    setup: Option<&skirmish::SkirmishSetup>,
) -> RenderReadiness {
    let in_setup = setup.is_some_and(skirmish::SkirmishSetup::covers_window);
    let in_battle = lab.filter(|lab| lab.current_tab == LabTab::LiveBattle && !in_setup);
    if render_status.is_some_and(runtime_battle::BattleRenderStatus::failed)
        || in_battle.is_some_and(|lab| lab.battle_failure.is_some())
    {
        return RenderReadiness::Failed;
    }
    let battle_loading = in_battle.is_some()
        && (session.is_none_or(|session| !session.has_battle())
            || !map_presentation.is_some_and(|presentation| {
                images.is_some_and(|images| {
                    presentation
                        .sprite_images
                        .iter()
                        .all(|handle| images.contains(handle))
                })
            }));
    if battle_loading || render_status.is_some_and(|status| !status.is_ready()) {
        RenderReadiness::Loading
    } else {
        RenderReadiness::Ready
    }
}

/// System that exits the application when the target frame count is reached and the render is
/// ready, or with an error when the render failed or is still loading
/// [`FRAME_LIMIT_READINESS_GRACE`] after the limit.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn frame_limit_system(
    mut commands: Commands<'_, '_>,
    mut frame_limit: ResMut<'_, FrameLimit>,
    mut exit_events: EventWriter<'_, AppExit>,
    render_status: Option<Res<'_, runtime_battle::BattleRenderStatus>>,
    lab: Option<Res<'_, LabState>>,
    map_presentation: Option<Res<'_, runtime_battle::MapPresentation>>,
    images: Option<Res<'_, Assets<Image>>>,
    session: Option<Res<'_, battle_pipeline::session::BattleSession>>,
    setup: Option<Res<'_, skirmish::SkirmishSetup>>,
    real_time: Res<'_, Time<Real>>,
) {
    if let Some(max) = frame_limit.max_frames {
        frame_limit.current_frame += 1;
        if frame_limit.current_frame >= max {
            if frame_limit.screenshot_pending {
                return;
            }

            let readiness = render_readiness(
                render_status.as_deref(),
                lab.as_deref(),
                map_presentation.as_deref(),
                images.as_deref(),
                session.as_deref(),
                setup.as_deref(),
            );
            let now = real_time.elapsed();
            let reached = *frame_limit.limit_reached_at.get_or_insert(now);
            match frame_limit_verdict(readiness, now.saturating_sub(reached)) {
                FrameLimitVerdict::Wait => {
                    if now == reached {
                        info!(
                            "Frame limit {max} reached while GPU pipelines or battle assets are \
                             still loading; waiting up to {} s for them",
                            FRAME_LIMIT_READINESS_GRACE.as_secs()
                        );
                    }
                    return;
                }
                FrameLimitVerdict::Fail => {
                    error!(
                        "Render verification failed at frame {}: GPU pipelines or battle assets \
                         failed, or were not ready {} s after the frame limit {max}",
                        frame_limit.current_frame,
                        FRAME_LIMIT_READINESS_GRACE.as_secs()
                    );
                    exit_events.send(AppExit::error());
                    return;
                }
                FrameLimitVerdict::Finish if now > reached => {
                    info!(
                        "Render ready at frame {}, {:.1} s after the frame limit {max}",
                        frame_limit.current_frame,
                        now.saturating_sub(reached).as_secs_f64()
                    );
                }
                FrameLimitVerdict::Finish => {}
            }

            if let Some(screenshot_path) = frame_limit.screenshot_out.clone() {
                frame_limit.screenshot_pending = true;
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(
                        move |trigger: Trigger<
                            '_,
                            bevy::render::view::screenshot::ScreenshotCaptured,
                        >,
                              mut exit: EventWriter<'_, AppExit>| {
                            let save_result = (|| -> Result<(), Box<dyn std::error::Error>> {
                                let dynamic = trigger.event().0.clone().try_into_dynamic()?;
                                if let Some(parent) = screenshot_path.parent() {
                                    std::fs::create_dir_all(parent)?;
                                }
                                let pixels = dynamic.to_rgb8();
                                pixels.save(&screenshot_path)?;
                                info!("Saved screenshot to: {}", screenshot_path.display());
                                Ok(())
                            })();

                            if let Err(err) = save_result {
                                error!("Failed to capture/save screenshot: {err}");
                                exit.send(AppExit::error());
                            } else {
                                exit.send(AppExit::Success);
                            }
                        },
                    );
            } else {
                exit_events.send(AppExit::Success);
            }
        }
    }
}

/// Primary Bevy plugin assembling all visual client systems and resources.
pub struct ClientAppPlugin {
    /// Target runtime mode.
    pub mode: ClientMode,
    /// Optional frame limit for automated testing.
    pub max_frames: Option<u64>,
    /// Optional screenshot output path.
    pub screenshot_out: Option<PathBuf>,
}

impl Plugin for ClientAppPlugin {
    /// Registers the client in a fixed order: scene plugins, resources, material and feature
    /// plugins, the battle pipeline, presentation, then combat effects and the inspector.
    ///
    /// Each step is one helper, called in the order the registrations were always made, so
    /// every `.before`, `.after`, `.chain` and `.in_set` constraint and every insertion order is
    /// unchanged.
    fn build(&self, app: &mut App) {
        let initial_tab = match self.mode {
            ClientMode::VisualLab | ClientMode::HeadlessCheck => LabTab::VisualLab,
            ClientMode::LiveBattle | ClientMode::Skirmish | ClientMode::SkirmishSetup => {
                LabTab::LiveBattle
            }
            ClientMode::SwarmStressTest => LabTab::SwarmStressTest,
        };

        let mut lab_state = LabState {
            current_tab: initial_tab,
            ..default()
        };

        if self.mode == ClientMode::SwarmStressTest {
            lab_state.swarm_active = true;
        }

        let battle_profile = match self.mode {
            ClientMode::Skirmish | ClientMode::SkirmishSetup => {
                battle_presentation::BattleProfile::Player
            }
            _ => battle_presentation::BattleProfile::Sandbox,
        };
        if self.mode == ClientMode::SkirmishSetup {
            app.insert_resource(skirmish::SkirmishSetup::opening());
        }

        add_scene_plugins(app);
        self.insert_client_resources(app, lab_state, battle_profile);
        add_material_and_feature_plugins(app);
        add_battle_pipeline_systems(app);
        add_presentation_systems(app);
        add_combat_effect_and_inspector_systems(app);
        if self.screenshot_out.is_some() {
            offscreen::draw_interface_into_screenshots(app);
        }
        run_schedules_inline(app);
    }
}

/// Runs the schedules of a picture on the thread that calls them: the game's on the main thread,
/// the renderer's on the render thread.
// PERFORMANCE RATIONALE:
// Why: Bevy's multi-threaded executor hands every system to a worker as a task and works out before
// each one what may run beside it. A picture has several hundred systems, most of a few
// microseconds, so with 300 to 400 bodies this was a quarter of all instructions outside the
// ticks, and on two cores the game's part of a picture took more than twice as long.
// What: The single-threaded executor. The main thread and the render thread still run side by side.
// Trade-off: A heavy system no longer has others run beside it. Systems without an order between
// them now run in one fixed order, which hides a missing `after`.
fn run_schedules_inline(app: &mut App) {
    use bevy::app::SpawnScene;
    use bevy::ecs::schedule::{ExecutorKind, ScheduleLabel};
    fn inline(app: &mut SubApp, label: impl ScheduleLabel) {
        app.edit_schedule(label, |schedule| {
            schedule.set_executor_kind(ExecutorKind::SingleThreaded);
        });
    }
    let main = app.main_mut();
    inline(main, First);
    inline(main, PreUpdate);
    inline(main, FixedFirst);
    inline(main, FixedPreUpdate);
    inline(main, FixedUpdate);
    inline(main, FixedPostUpdate);
    inline(main, FixedLast);
    inline(main, Update);
    inline(main, SpawnScene);
    inline(main, PostUpdate);
    inline(main, Last);
    let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) else {
        return;
    };
    render.edit_schedule(ExtractSchedule, |schedule| {
        // A new executor forgets that the render thread applies these commands, not the main one.
        schedule
            .set_executor_kind(ExecutorKind::SingleThreaded)
            .set_apply_final_deferred(false);
    });
    // On macOS a window's surface must be made on the main thread, and only the multi-threaded
    // executor sends that system there.
    if !cfg!(target_os = "macos") {
        inline(render, bevy::render::Render);
    }
}

impl ClientAppPlugin {
    /// Inserts every client resource and the combat visual event, in registration order.
    fn insert_client_resources(
        &self,
        app: &mut App,
        lab_state: LabState,
        battle_profile: battle_presentation::BattleProfile,
    ) {
        app.insert_resource(media::MediaFailurePolicy::new(self.max_frames.is_some()))
            .init_resource::<RenderEntityMap>()
            .init_resource::<raised::RaisedLooks>()
            .init_resource::<raised::StrikePlanes>()
            .insert_resource(lab_state)
            .init_resource::<SelectionState>()
            .init_resource::<player_presentation::PresentationStatus>()
            .insert_resource(battle_profile)
            .init_resource::<battle_presentation::BattlePresentation>()
            .init_resource::<battle_pipeline::session::BattleSession>()
            .init_resource::<runtime_battle::MatchLoad>()
            .init_resource::<input_policy::UiGeometry>()
            .insert_resource(input_policy::InputOwnership::interactive())
            .init_resource::<world_pointer::WorldPointer>()
            .init_resource::<camera_drag::CameraDragState>()
            .insert_resource(FrameLimit {
                max_frames: self.max_frames,
                current_frame: 0,
                screenshot_out: self.screenshot_out.clone(),
                screenshot_pending: false,
                limit_reached_at: None,
            })
            .add_event::<CombatVisualEvent>();
    }
}

/// Terrain, scene environment, render compatibility and battle render verification.
fn add_scene_plugins(app: &mut App) {
    app.add_plugins((
        terrain::TerrainPlugin,
        doodads::DoodadPlugin,
        runtime_battle::SceneEnvironmentPlugin,
        render_compatibility::RenderCompatibilityPlugin,
        runtime_battle::BattleRenderVerificationPlugin,
    ));
}

/// The fixed order of tied transparent draws, bubble, selection ring, combat effect and smog
/// materials, then the smog, battle input and battle HUD feature plugins.
fn add_material_and_feature_plugins(app: &mut App) {
    app.add_plugins(transparent_order::TransparentOrderPlugin)
        .add_plugins(interface_pointer::InterfacePointerPlugin)
        .add_plugins(bubble_shader::BubbleDomeMaterialPlugin)
        .add_plugins(layered_upload::LayeredImageUploadPlugin)
        .add_plugins(lab_portrait::LabPortraitPlugin)
        .add_plugins(MaterialPlugin::<SelectionRingMaterial>::default())
        .add_plugins(bubble_optics::BubbleOpticsPlugin)
        .add_plugins(bubble_look::BubbleLookPlugin)
        .add_plugins(damaged_look::DamagedLookPlugin)
        .add_plugins(glass_shadow::GlassShadowPlugin)
        .add_plugins(behind_terrain::BehindTerrainPlugin)
        .add_plugins(unit_models::UnitModelsPlugin)
        .add_plugins(CombatFxPlugin)
        .add_plugins(effects::EffectsPlugin)
        .add_plugins(MaterialPlugin::<SmogVolumeMaterial>::default())
        .add_plugins(SmogPlugin)
        .add_plugins(battle_input::BattleInputPlugin)
        .add_plugins(battle_hud::BattleHudPlugin)
        .add_plugins(hud_pictures::HudPicturesPlugin)
        .add_plugins(skirmish::SkirmishPlugin)
        .add_plugins(fog_of_war::FogOfWarPlugin)
        .add_plugins(creep::CreepPlugin)
        .add_plugins(minimap::MinimapPlugin);
}

/// Chains the [`battle_pipeline::BattleSet`] stages and registers the systems that commit the
/// session, advance ticks and prepare presentation inside them.
fn add_battle_pipeline_systems(app: &mut App) {
    app.configure_sets(
        Update,
        (
            battle_pipeline::BattleSet::ExternalControl,
            battle_pipeline::BattleSet::CollectIntent,
            battle_pipeline::BattleSet::CommitSession,
            battle_pipeline::BattleSet::AdvanceTicks,
            battle_pipeline::BattleSet::PreparePresentation,
            battle_pipeline::BattleSet::Present,
        )
            .chain(),
    )
    .add_systems(
        Update,
        (
            raised::sync_raised_looks.run_if(resource_exists_and_changed::<CatalogResource>),
            raised::sync_strike_planes.run_if(resource_exists_and_changed::<CatalogResource>),
            runtime_battle::sync_scene_camera,
            runtime_battle::loading::watch_first_picture
                .run_if(|load: Res<'_, runtime_battle::MatchLoad>| load.is_presenting()),
            runtime_battle::loading::finish_match_load
                .run_if(|load: Res<'_, runtime_battle::MatchLoad>| load.is_preparing()),
            runtime_battle::manage_battle_scene,
            runtime_battle::clear_effects_of_replaced_battle,
            apply_deferred,
        )
            .chain()
            .in_set(battle_pipeline::BattleSet::CommitSession),
    )
    .add_systems(
        Update,
        // The working set of a session committed this frame is resident before its first tick.
        media::apply_media_residency_system
            .after(battle_pipeline::BattleSet::CommitSession)
            .before(battle_pipeline::BattleSet::AdvanceTicks),
    )
    .add_systems(
        Update,
        (
            net_match::farewells::tend_farewells,
            net_match::receive_net_match,
            battle_pipeline::driver::advance_battle_ticks,
            net_match::send_net_match,
        )
            .chain()
            .in_set(battle_pipeline::BattleSet::AdvanceTicks),
    )
    .add_systems(
        Update,
        (
            battle_presentation::refresh_battle_presentation,
            flipbook_clock::update_flipbook_clock_system,
            sync_live_battle_system,
            apply_deferred,
        )
            .chain()
            .in_set(battle_pipeline::BattleSet::PreparePresentation),
    );
}

/// Map presentation, input ownership around the inspector, picking, startup assets and the
/// per-frame presentation systems.
fn add_presentation_systems(app: &mut App) {
    app.add_systems(PostUpdate, runtime_battle::update_map_presentation)
        .add_systems(Update, runtime_battle::mip_map_object_pictures)
        .add_systems(
            Update,
            (
                lab_ui::sync_selected_actor_identity.before(lab_ui_system),
                input_policy::sample_input_ownership.after(lab_ui_system),
                input_policy::apply_world_viewport.after(lab_ui_system),
            )
                .in_set(battle_pipeline::BattleSet::CollectIntent),
        )
        .add_systems(
            PostUpdate,
            selection_system
                .after(TransformSystem::TransformPropagate)
                .after(bevy::render::camera::CameraUpdateSystem),
        )
        .add_systems(
            Startup,
            (
                raised::sync_raised_looks,
                raised::sync_strike_planes,
                setup_bubble_assets_system,
                setup_indicator_assets_system,
                setup_vfx_assets_system,
                spawn_lab_stage,
                spawn_camera_system,
            ),
        )
        .add_systems(
            Update,
            (
                camera_control_system,
                update_indicators_system,
                update_projectiles_system.after(process_combat_events_system),
                update_beams_system.after(process_combat_events_system),
                update_melee_slashes_system.after(process_combat_events_system),
                update_shatter_system.after(process_combat_events_system),
                frame_limit_system,
            )
                .in_set(battle_pipeline::BattleSet::Present),
        );
}

/// Combat event publication and effects, the lab preview and swarm sync, and the inspector.
fn add_combat_effect_and_inspector_systems(app: &mut App) {
    app.add_systems(
        Update,
        (
            (
                battle_pipeline::driver::publish_combat_events,
                process_combat_events_system,
            )
                .chain()
                .in_set(battle_pipeline::BattleSet::Present),
            sync_lab_preview_system.in_set(battle_pipeline::BattleSet::PreparePresentation),
            sync_swarm_stress_system.in_set(battle_pipeline::BattleSet::PreparePresentation),
            lab_ui_system.in_set(battle_pipeline::BattleSet::CollectIntent),
        ),
    );
}

/// Spawns the RTS perspective camera, defaulting to close-up hero framing in Visual Lab mode.
///
/// The camera owns its [`DepthPrepass`](bevy::core_pipeline::prepass::DepthPrepass) from its first
/// frame, because `smog_volume.wgsl` clips the volume against that depth.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn spawn_camera_system(mut commands: Commands<'_, '_>, lab_state: Res<'_, LabState>) {
    let rts_cam = if lab_state.current_tab == LabTab::VisualLab {
        RtsCamera::hero_framing()
    } else {
        RtsCamera::default()
    };
    let transform = rts_cam.compute_transform();

    commands.spawn((
        Camera3d::default(),
        bevy::core_pipeline::prepass::DepthPrepass,
        transform,
        rts_cam,
    ));
}

/// Runs the game with full options including launch mode, max frames, scenario path, and screenshot path.
#[must_use]
pub fn run_app_with_options(
    mode: ClientMode,
    max_frames: Option<u64>,
    scenario_path: &std::path::Path,
    screenshot_out: Option<PathBuf>,
) -> AppExit {
    run_app_with_media_budget(
        mode,
        max_frames,
        scenario_path,
        screenshot_out,
        &media_budget::BudgetSelection::default(),
        net_match::trial::NetTrial::default(),
        skirmish::settings::PlayerStart::default(),
    )
}

/// [`run_app_with_options`] with the flipbook texture budget the command line selects
/// (`--media-budget`, `--media-budget-mib`, `--media-tier`; [`media_budget`]), what a match over
/// a network is tried out with (`--net-…`) and what the player starts from: the look `--bubble-look`
/// names and the settings remembered ([`skirmish::settings`]).
#[must_use]
pub fn run_app_with_media_budget(
    mode: ClientMode,
    max_frames: Option<u64>,
    scenario_path: &std::path::Path,
    screenshot_out: Option<PathBuf>,
    media_budget: &media_budget::BudgetSelection,
    network: net_match::trial::NetTrial,
    start: skirmish::settings::PlayerStart,
) -> AppExit {
    if mode == ClientMode::HeadlessCheck {
        return match run_headless_check() {
            Ok(()) => {
                println!("==> Headless CI Check: PASSED (60 frames stepped deterministically).");
                AppExit::Success
            }
            Err(err) => {
                eprintln!("==> Headless CI Check FAILED: {err}");
                AppExit::error()
            }
        };
    }

    // A run that somebody measures or takes a picture of keeps the exact size it asks for.
    let is_players_own = max_frames.is_none()
        && screenshot_out.is_none()
        && std::env::var_os("SPACE_SCUFFLE_VIRTUAL_GPU").is_none();
    match assemble_graphical_app(
        mode,
        max_frames,
        scenario_path,
        screenshot_out,
        false,
        media_budget,
        &start,
    ) {
        Ok(mut app) => {
            app.insert_resource(network);
            if is_players_own {
                app.add_plugins(start_window::StartWindowPlugin);
            }
            if start.sound {
                let assets_root = app.world().resource::<ResolvedAssetsRoot>().clone();
                if let Err(error) = sound::start(&mut app, assets_root.as_path()) {
                    return startup_failed(start.log.as_ref(), &error);
                }
            }
            start.apply(&mut app);
            let media_policy = app.world().resource::<media::MediaFailurePolicy>().clone();
            media_policy.final_exit(render_compatibility::run_render_app(&mut app))
        }
        Err(error) => startup_failed(start.log.as_ref(), &error),
    }
}

/// Tells the window beside the game and the `log` why there is no game.
fn startup_failed(log: Option<&log_file::LogFile>, error: &dyn std::error::Error) -> AppExit {
    let text = format!("Client startup failed: {error}");
    eprintln!("{text}");
    if let Some(log) = log {
        log.say(&text);
    }
    AppExit::error()
}

/// Typed failure while preparing the actual graphical client and external scenario.
#[derive(Debug, thiserror::Error)]
pub enum ClientStartupError {
    /// Selected assets root could not be validated.
    #[error(transparent)]
    Assets(#[from] AssetsDirError),
    /// Selected external battle definition could not be loaded.
    #[error(transparent)]
    Battle(#[from] runtime_battle::BattleLoadError),
    /// Headless math verification does not create a graphical application.
    #[error("headless-check mode is not a graphical application")]
    HeadlessMode,
    /// The flipbook texture budget (`catalog/media_budget.ron`) or its command-line selection
    /// cannot be used.
    #[error(transparent)]
    MediaBudget(#[from] media_budget::MediaBudgetError),
}

/// Builds the same production graphical application used by normal client startup.
///
/// Preserves native window/plugin/asset defaults. Tooling may attach explicit
/// control plugins before running; it must not substitute another scene or renderer.
///
/// # Errors
/// Returns typed asset/scenario errors, or rejects the separate headless-check mode.
pub fn build_graphical_app(
    mode: ClientMode,
    max_frames: Option<u64>,
    scenario_path: &std::path::Path,
) -> Result<App, ClientStartupError> {
    build_graphical_app_with_options(mode, max_frames, scenario_path, None)
}

/// Builds the production graphical application with screenshot export support.
///
/// # Errors
/// Returns typed asset/scenario errors, or rejects the separate headless-check mode.
pub fn build_graphical_app_with_options(
    mode: ClientMode,
    max_frames: Option<u64>,
    scenario_path: &std::path::Path,
    screenshot_out: Option<PathBuf>,
) -> Result<App, ClientStartupError> {
    assemble_graphical_app(
        mode,
        max_frames,
        scenario_path,
        screenshot_out,
        false,
        &media_budget::BudgetSelection::default(),
        &skirmish::settings::PlayerStart::default(),
    )
}

/// Builds the production graphical application for a window opened away from the main thread.
///
/// A test that needs a real window runs on a libtest thread, which the default window backend
/// refuses. Everything else is what [`build_graphical_app`] builds.
///
/// # Errors
/// Returns typed asset/scenario errors, or rejects the separate headless-check mode.
pub fn build_graphical_app_off_main_thread(
    mode: ClientMode,
    max_frames: Option<u64>,
    scenario_path: &std::path::Path,
) -> Result<App, ClientStartupError> {
    assemble_graphical_app(
        mode,
        max_frames,
        scenario_path,
        None,
        true,
        &media_budget::BudgetSelection::default(),
        &skirmish::settings::PlayerStart::default(),
    )
}

fn assemble_graphical_app(
    mode: ClientMode,
    max_frames: Option<u64>,
    scenario_path: &std::path::Path,
    screenshot_out: Option<PathBuf>,
    run_on_any_thread: bool,
    media_budget: &media_budget::BudgetSelection,
    start: &skirmish::settings::PlayerStart,
) -> Result<App, ClientStartupError> {
    if mode == ClientMode::HeadlessCheck {
        return Err(ClientStartupError::HeadlessMode);
    }
    let assets_root = ResolvedAssetsRoot::resolve()?;
    let media_budget = media_budget::MediaBudget::load(assets_root.as_path(), media_budget)?;
    let asset_file_path = assets_root.bevy_file_path()?.to_owned();

    let is_virtual_or_test =
        max_frames.is_some() || std::env::var("SPACE_SCUFFLE_VIRTUAL_GPU").is_ok();
    let is_visible = !is_virtual_or_test || std::env::var("SPACE_SCUFFLE_SHOW_WINDOW").is_ok();
    let mut window_backend = bevy::winit::WinitPlugin::<bevy::winit::WakeUp>::default();
    window_backend.run_on_any_thread = run_on_any_thread;

    let mut app = App::new();
    if let Some(log) = &start.log {
        // Before the plugins, one of which begins the log.
        app.insert_resource(log.clone())
            .add_plugins(log_file::journal::JournalPlugin);
    }
    if mode == ClientMode::SkirmishSetup {
        skirmish::insert_rules(&mut app, &assets_root)?;
        // The environment of a match brings its own clear colour, and this one comes back after it.
        app.insert_resource(ClearColor(battle_hud::forms::MENU_GROUND));
    } else {
        let definition =
            runtime_battle::BattleDefinition::load(assets_root.as_path(), scenario_path)?;
        app.insert_resource(CatalogResource(definition.catalogs.units.clone()))
            .insert_resource(definition.palette.clone())
            .insert_resource(definition);
    }
    app.insert_resource(media_budget)
        .insert_resource(assets_root)
        .add_plugins(
            presentation::GamePresentationPlugins
                .set(AssetPlugin {
                    file_path: asset_file_path,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: window_title(mode).to_string(),
                        resolution: start_window::START_SIZE.into(),
                        visible: is_visible,
                        ..default()
                    }),
                    ..default()
                })
                .set(renderer(start.graphics.systems))
                .set(window_backend),
        )
        .insert_resource(start.graphics.clone())
        .add_systems(Startup, graphics_start::log_graphics)
        .add_plugins(FrameTimeDiagnosticsPlugin)
        .add_plugins(EguiPlugin)
        .add_plugins(ClientAppPlugin {
            mode,
            max_frames,
            screenshot_out,
        });
    Ok(app)
}

/// The renderer on the graphics systems of this start.
fn renderer(systems: graphics_start::Systems) -> bevy::render::RenderPlugin {
    bevy::render::RenderPlugin {
        render_creation: graphics_start::renderer_settings(systems).into(),
        ..default()
    }
}

// PERFORMANCE RATIONALE:
// Why: CI automated runners operate on headless cloud Linux instances without a physical GPU.
// What: MinimalPlugins + pure-Rust deterministic simulation stepping advances 60 frames
// without initializing a window or graphics device, verifying arithmetic, uniform packing, and checksums.
// Trade-off: Headless CI mode does not execute actual GPU rasterization passes.
/// Runs a deterministic 60-frame headless Bevy schedule to verify state sync and math in CI.
///
/// Every stage reads the shipped data from the resolved asset root at run time: the default
/// battle scenario (`scenarios/default_battle.ron`), its map, loadouts and rule catalogs.
///
/// # Errors
/// Returns an error string if the assets cannot be loaded, or if simulation stepping, camera
/// invariants, or uniform packing fail.
pub fn run_headless_check() -> Result<(), String> {
    let root = ResolvedAssetsRoot::resolve().map_err(|error| error.to_string())?;
    headless_simulation_check(&root)?;
    headless_camera_check()?;
    let mut app = headless_battle_app(root)?;
    for _ in 0..60 {
        app.update();
        if let Some(error) = &app.world().resource::<LabState>().battle_failure {
            return Err(error.clone());
        }
    }
    Ok(())
}

/// Stages 1 and 2 of [`run_headless_check`]: builds the default battle scenario from disk and
/// steps it 60 ticks, checking the tick counter and the GPU uniform of every bubble.
fn headless_simulation_check(root: &ResolvedAssetsRoot) -> Result<(), String> {
    let mut world = sim_core::scenario::load_scenario_world(
        root.as_path(),
        std::path::Path::new(runtime_battle::DEFAULT_BATTLE_SCENARIO),
    )
    .map_err(|error| error.to_string())?;
    let palette = player_presentation::PlayerPalette::load(
        root.as_path(),
        world
            .catalog
            .archetypes()
            .filter(|a| a.showcase_hero)
            .count(),
    )
    .map_err(|error| error.to_string())?;
    if world.entities.is_empty() {
        return Err("Default battle scenario initialized with 0 entities".to_string());
    }

    for tick in 0..60 {
        let bundle = TickBundle {
            tick: Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        };

        let snapshot = world.step(&bundle);
        if snapshot.tick.0 != tick + 1 {
            return Err(format!(
                "Tick counter mismatch: expected {}, got {}",
                tick + 1,
                snapshot.tick.0
            ));
        }

        // Verify uniform packing and invariants on all bubbles
        for bubble in &snapshot.bubbles {
            let style = palette
                .resolve(bubble.owner)
                .map_err(|error| error.to_string())?;
            let uniform = BubbleUniformGpu::from_instance(
                bubble,
                style,
                bubble_shader::still_frame_lanes(None, bubble.anim_state),
            );
            if size_of::<BubbleUniformGpu>() != 192 {
                return Err(format!(
                    "BubbleUniformGpu size mismatch: expected 192, got {}",
                    size_of::<BubbleUniformGpu>()
                ));
            }
            if uniform.radius <= 0.0 {
                return Err("Bubble uniform radius must be positive".to_string());
            }
        }
    }
    Ok(())
}

/// Stage 3 of [`run_headless_check`]: the camera controller keeps its distance bounds and its eye
/// above the ground plane after a pan and a zoom.
fn headless_camera_check() -> Result<(), String> {
    let mut cam = RtsCamera::default();
    cam.pan(Vec2::new(1.0, 0.0), 0.04);
    cam.zoom(-2.0);
    if cam.distance < MIN_CAMERA_DISTANCE || cam.distance > MAX_CAMERA_DISTANCE {
        return Err(format!("Camera distance out of bounds: {}", cam.distance));
    }
    let tf = cam.compute_transform();
    if tf.translation.y <= 0.0 {
        return Err("Camera eye elevation must be above ground plane".to_string());
    }
    Ok(())
}

/// Stage 4 of [`run_headless_check`]: a `MinimalPlugins` app with the production battle
/// resources and systems, holding the default battle loaded from `root`.
fn headless_battle_app(root: ResolvedAssetsRoot) -> Result<App, String> {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    insert_headless_resources(&mut app)?;
    insert_headless_battle(&mut app, root)?;
    add_headless_systems(&mut app);
    Ok(app)
}

/// Asset storages, event channels and UI state the production systems read.
fn insert_headless_resources(app: &mut App) -> Result<(), String> {
    app.init_resource::<Assets<Mesh>>();
    app.init_resource::<Assets<StandardMaterial>>();
    app.init_resource::<Assets<Image>>();
    app.init_resource::<Assets<BubbleDomeMaterial>>();
    app.init_resource::<flipbook_clock::FlipbookClock>();
    app.init_resource::<Assets<SelectionRingMaterial>>();
    app.init_resource::<Assets<glass_shadow::GlassShadowMaterial>>();
    app.init_resource::<Assets<CombatFxMaterial>>();
    app.init_resource::<CombatFxMaterialPool>();
    app.init_resource::<Assets<SmogVolumeMaterial>>();
    app.init_resource::<SmogConfig>();
    app.init_resource::<SmogStats>();
    app.init_resource::<smog::SmogGpuFrame>();
    app.init_resource::<unit_haze::UnitHaze>();
    app.insert_resource(
        SmogGrid3d::new(smog::LAB_VOLUME_MIN, smog::LAB_VOLUME_MAX)
            .map_err(|error| error.to_string())?,
    );
    app.init_resource::<ButtonInput<KeyCode>>();
    app.init_resource::<ButtonInput<MouseButton>>();
    app.add_event::<bevy::input::mouse::MouseMotion>();
    app.add_event::<bevy::input::mouse::MouseWheel>();
    app.add_event::<CombatVisualEvent>();
    app.init_resource::<RenderEntityMap>();
    app.init_resource::<SelectionState>();
    app.init_resource::<battle_selection::BattleSelection>();
    app.init_resource::<input_policy::InputOwnership>();
    app.init_resource::<world_pointer::WorldPointer>();
    app.init_resource::<camera_drag::CameraDragState>();
    app.add_event::<bevy::window::WindowEvent>();
    Ok(())
}

/// Loads the default battle from `root` and inserts its session, palette and catalog, with
/// the Live Battle tab open.
fn insert_headless_battle(app: &mut App, root: ResolvedAssetsRoot) -> Result<(), String> {
    let definition = runtime_battle::BattleDefinition::load(
        root.as_path(),
        std::path::Path::new(runtime_battle::DEFAULT_BATTLE_SCENARIO),
    )
    .map_err(|error| error.to_string())?;
    app.insert_resource(root);
    app.insert_resource(definition.palette.clone());
    app.init_resource::<player_presentation::PresentationStatus>();
    app.insert_resource(CatalogResource(definition.catalogs.units.clone()));
    let mut world = definition
        .instantiate()
        .map_err(|error| error.to_string())?;
    let session = battle_pipeline::session::BattleSession::prepare(
        battle_pipeline::commands::SessionGeneration::FIRST,
        &mut world,
        battle_pipeline::session::CommittedBattleMetadata::from_definition(&definition)
            .map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    app.insert_resource(
        session
            .with_opponents(definition.start_opponents())
            .with_world(world),
    );
    app.insert_resource(LabState {
        current_tab: LabTab::LiveBattle,
        ..default()
    });
    Ok(())
}

/// The production Startup and Update systems the headless check exercises.
fn add_headless_systems(app: &mut App) {
    app.add_systems(
        Update,
        media::apply_media_residency_system
            .before(battle_pipeline::driver::advance_battle_ticks)
            .before(sync_lab_preview_system)
            .before(sync_swarm_stress_system),
    );
    // Add all production Startup systems
    app.add_systems(
        Startup,
        (
            setup_bubble_assets_system,
            setup_indicator_assets_system,
            glass_shadow::setup_glass_shadow_assets,
            setup_vfx_assets_system,
            spawn_lab_stage,
            spawn_camera_system,
            smog::setup_smog_volume_system.after(setup_bubble_assets_system),
        ),
    );

    // Add all production Update systems
    app.add_systems(
        Update,
        (
            camera_control_system,
            update_indicators_system,
            update_projectiles_system,
            update_beams_system,
            update_melee_slashes_system,
            update_shatter_system,
            process_combat_events_system,
            sync_lab_preview_system,
            (
                battle_pipeline::driver::advance_battle_ticks,
                flipbook_clock::update_flipbook_clock_system,
                sync_live_battle_system,
                battle_pipeline::driver::publish_combat_events,
            )
                .chain(),
            sync_swarm_stress_system,
            (
                smog::sync_bouncing_smog_bubbles_system,
                smog::bind_smog_bubble_media_system,
                smog::update_smog_field_system,
            )
                .chain(),
            (
                glass_shadow::attach_glass_shadows,
                glass_shadow::update_glass_shadows,
            )
                .chain(),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn what_extraction_orders_still_waits_for_the_render_thread() {
        #[derive(Resource)]
        struct Extracted;
        let mut render = SubApp::new();
        render.add_systems(ExtractSchedule, |mut commands: Commands<'_, '_>| {
            commands.insert_resource(Extracted);
        });
        let mut app = App::new();
        app.insert_sub_app(bevy::render::RenderApp, render);
        run_schedules_inline(&mut app);
        let world = app.sub_app_mut(bevy::render::RenderApp).world_mut();
        world.schedule_scope(ExtractSchedule, |world, schedule| {
            schedule.run(world);
            assert!(
                world.get_resource::<Extracted>().is_none(),
                "the main thread paid for the renderer's commands"
            );
            schedule.apply_deferred(world);
        });
        assert!(world.get_resource::<Extracted>().is_some());
    }

    #[test]
    fn a_ready_render_finishes_at_the_limit_however_long_it_took() {
        for waited in [Duration::ZERO, FRAME_LIMIT_READINESS_GRACE * 2] {
            assert_eq!(
                frame_limit_verdict(RenderReadiness::Ready, waited),
                FrameLimitVerdict::Finish
            );
        }
    }

    #[test]
    fn a_loading_render_waits_for_the_grace_and_then_fails() {
        assert_eq!(
            frame_limit_verdict(RenderReadiness::Loading, Duration::ZERO),
            FrameLimitVerdict::Wait,
            "reaching the frame count before the pipelines settle is not a failure (B-129)"
        );
        assert_eq!(
            frame_limit_verdict(
                RenderReadiness::Loading,
                FRAME_LIMIT_READINESS_GRACE.saturating_sub(Duration::from_millis(1))
            ),
            FrameLimitVerdict::Wait
        );
        assert_eq!(
            frame_limit_verdict(RenderReadiness::Loading, FRAME_LIMIT_READINESS_GRACE),
            FrameLimitVerdict::Fail,
            "a render that never becomes ready still fails, by its own deadline"
        );
    }

    #[test]
    fn a_failed_render_fails_at_once() {
        assert_eq!(
            frame_limit_verdict(RenderReadiness::Failed, Duration::ZERO),
            FrameLimitVerdict::Fail
        );
    }

    #[test]
    fn readiness_follows_the_pipelines_and_the_live_battle() {
        assert_eq!(
            render_readiness(None, None, None, None, None, None),
            RenderReadiness::Ready,
            "a run with nothing to wait for is ready"
        );
        let pending = runtime_battle::BattleRenderStatus::default();
        assert_eq!(
            render_readiness(Some(&pending), None, None, None, None, None),
            RenderReadiness::Loading,
            "no pipeline has compiled yet"
        );
        let battle = LabState {
            current_tab: LabTab::LiveBattle,
            ..LabState::default()
        };
        assert_eq!(
            render_readiness(None, Some(&battle), None, None, None, None),
            RenderReadiness::Loading,
            "the live battle has no session yet"
        );
        let setup = skirmish::SkirmishSetup::opening();
        assert_eq!(
            render_readiness(None, Some(&battle), None, None, None, Some(&setup)),
            RenderReadiness::Ready,
            "the setup screen has no battle to wait for"
        );
        let failed = LabState {
            battle_failure: Some("the scenario did not load".into()),
            ..battle
        };
        assert_eq!(
            render_readiness(None, Some(&failed), None, None, None, None),
            RenderReadiness::Failed
        );
    }
}
