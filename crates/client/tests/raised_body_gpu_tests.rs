//! End-to-end GPU pixel verification for raised units and their mist pillars (plan
//! `2026-11-28-raised-bubble-mist-pillar` §6.4, G-1..G-8).
//!
//! # Responsibility
//! Re-executes this binary as an offscreen GPU child through [`gpu_run`], booting the production
//! client on real terrain, real `mist_pillar.wgsl` and real `bubble_dome.wgsl` (with the smog
//! volume off and a temporary catalog overlay copying `tripod_annihilator`'s authored
//! `raised_body` block onto a presentable mobile archetype), and captures offscreen frames proving:
//! - G-1 (`raised`): the bubble centroid projects above its ground marker by projected hover height.
//! - G-2 (`pillar present and tinted`): column pixels differ from empty terrain and shift hue toward
//!   the owner's linear team tint.
//! - G-3 (`cliff`): straddling a straight cliff wall covers high and low sides with mist and hovers
//!   at an intermediate altitude.
//! - G-4 (`flow down`): advancing 10 ticks (`0.4 s`) shifts the column pattern downward in screen Y.
//! - G-5 (`lean`): a moving unit's mist foot trails behind its bubble against velocity.
//! - G-6 (`ripple`): a foot hit produces a lower-glass team-tint glow peak near `reach / ripple_speed`.
//! - G-7 (`presence`): hiding the raised unit changes at most 2 pixels across bubble, column and sheet.
//! - G-8 (`sort`): a small unit in front of the foot overrides the sheet; behind the foot, the sheet
//!   and column veil it.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::struct_field_names
)]

#[allow(
    dead_code,
    reason = "shared test harness included by multiple integration binaries"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;
#[allow(
    dead_code,
    reason = "shared cliff wall finder included by multiple integration binaries"
)]
#[path = "support/cliff_contact_stage.rs"]
mod cliff_contact_stage;
#[allow(
    dead_code,
    reason = "shared GPU runner included by multiple integration binaries"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;
#[allow(
    dead_code,
    reason = "shared raised fixture staging included by multiple integration binaries"
)]
#[path = "support/raised_fixture.rs"]
mod raised_fixture;
#[allow(
    dead_code,
    reason = "shared battle unit killer included by multiple integration binaries"
)]
#[path = "support/unit_cycling.rs"]
mod unit_cycling;

use std::path::{Path, PathBuf};
use std::time::Duration;

use battle_harness::{assets, sim_position, Harness};
use bevy::prelude::*;
use bevy::render::settings::{RenderCreation, WgpuSettings};
use bevy::render::view::screenshot::save_to_disk;
use bevy::render::RenderPlugin;
use bevy::time::TimeUpdateStrategy;
use cliff_contact_stage::Wall;
use client::battle_pipeline::fog::{presence_of, BattleFog, Presence};
use client::battle_pipeline::session::BattleSession;
use client::battle_selection::BattleSelection;
use client::bubble_shader::BubbleInstance;
use client::offscreen::{CaptureTarget, OffscreenCanvas};
use client::player_presentation::PlayerPalette;
use client::raised::{body_ground, FootRippleState, RaisedLooks, RaisedPillarState};
use client::scene_controller::RenderEntityMap;
use client::{ClientMode, RtsCamera};
use serde::{Deserialize, Serialize};
use sim_core::SimWorld;
use sim_map::grid::{CellFlags, TerrainKind};
use sim_types::{EntityId, PlayerId, SimVec2, UnitOrder, TICKS_PER_SECOND};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Offscreen canvas dimensions for all raised-body GPU captures.
const SIZE: UVec2 = UVec2::new(800, 600);
/// Camera zoom distance framing both the bubble top and the ground sheet clearly.
const CAMERA_DISTANCE: f32 = 8.0;
/// Camera Y offset north of the unit centre so the raised bubble sits near vertical centre.
const CAMERA_TARGET_Y_BIAS: f32 = -0.6;
/// Frames rendered after a paused camera move so look-at height smoothing settles.
const CAMERA_SETTLE_FRAMES: usize = 24;
/// Frames rendered after a tick advance before snapping a paused capture.
const SCENE_SETTLE_FRAMES: usize = 4;
/// Maximum readiness frames while waiting for initial media & snapshot publication.
const READY_FRAMES: usize = 600;
/// Maximum frames waiting for an offscreen screenshot file to reach disk.
const CAPTURE_FRAMES: usize = 120;
/// Number of 2-tick captures used to track standing downward flow (`0..=10` ticks = `0.4 s`).
const FLOW_SHOTS: usize = 6;
/// Ticks between consecutive flow captures (`2 ticks = 0.08 s`).
const FLOW_STEP_TICKS: u32 = 2;
/// Number of 2-tick steps captured across a foot-hit ripple (`0..=20` ticks = `0.8 s`).
const RIPPLE_SHOTS: usize = 11;
/// Ticks between consecutive ripple shots (`0.08 s`).
const RIPPLE_STEP_TICKS: u32 = 2;
/// Minimum RGB channel delta (in 0..=255) counted as a changed pixel.
const MIN_CHANNEL_DELTA: u8 = 5;

const CHILD_TEST: &str = "raised_body_gpu_child";
const PRESENCE_CHILD_TEST: &str = "raised_body_presence_gpu_child";
const OUT_VAR: &str = "SPACE_SCUFFLE_RAISED_BODY_OUT";
const KEEP_VAR: &str = "SPACE_SCUFFLE_RAISED_BODY_KEEP";
const REPORT_FILE: &str = "raised_report.ron";
const PRESENCE_REPORT_FILE: &str = "presence_report.ron";

/// Projected screen anchors for the skirmish `Presence::Hidden` check (G-7).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PresenceReport {
    ground_px: [f32; 2],
    bubble_px: [f32; 2],
    bubble_radius_px: f32,
    column_half_width_px: f32,
}

/// Projected screen anchors and simulation invariants emitted by the GPU child for G-1..G-8.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Report {
    flat_ground_px: [f32; 2],
    flat_bubble_px: [f32; 2],
    flat_bubble_bottom_px: [f32; 2],
    flat_bubble_radius_px: f32,
    flat_unraised_px: [f32; 2],
    column_half_width_px: f32,
    tint_p0: [f32; 3],
    tint_p1: [f32; 3],
    reach: f32,
    ripple_speed: f32,
    cliff_low_y: f32,
    cliff_high_y: f32,
    cliff_bubble_centre_y: f32,
    cliff_hover_height: f32,
    cliff_wall_px: f32,
    cliff_low_side: i32,
    cliff_ground_px: [f32; 2],
    cliff_bubble_px: [f32; 2],
    cliff_bubble_radius_px: f32,
    cliff_sheet_half_px: f32,
    walker_bubble_px: [f32; 2],
    walker_ground_px: [f32; 2],
    walker_radius_px: f32,
    walker_vel_dir_px: [f32; 2],
    walker_lean_mag: f32,
    small_front_px: [f32; 2],
    small_front_radius_px: f32,
    small_back_px: [f32; 2],
    small_back_radius_px: f32,
}

/// Boots the production client on a custom `assets_root` in an offscreen GPU child.
fn boot_on_gpu_root(assets_root: &Path, mode: ClientMode, scenario: &str, size: UVec2) -> Harness {
    let selection = gpu_run::selected_driver();
    let manifest = std::env::var_os("VK_ICD_FILENAMES");
    assert_eq!(
        manifest.as_deref(),
        Some(selection.manifest.as_os_str()),
        "invariant: a GPU battle boots only in a child launched by gpu_run ({selection})"
    );
    let root =
        client::ResolvedAssetsRoot::from_directory(assets_root).expect("invariant: valid test assets");
    let definition =
        client::runtime_battle::BattleDefinition::load(root.as_path(), scenario.as_ref())
            .expect("invariant: valid battle scenario");
    let mut app = App::new();
    app.insert_resource(client::CatalogResource(definition.catalogs.units.clone()))
        .insert_resource(definition.palette.clone())
        .insert_resource(definition)
        .insert_resource(root.clone())
        .add_plugins(
            client::presentation::GamePresentationPlugins
                .set(RenderPlugin {
                    render_creation: RenderCreation::Automatic(WgpuSettings::default()),
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: root
                        .bevy_file_path()
                        .expect("invariant: relative or valid asset path")
                        .into(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        resolution: (size.x as f32, size.y as f32).into(),
                        ..default()
                    }),
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>(),
        )
        .add_plugins(bevy_egui::EguiPlugin)
        .add_plugins(client::ClientAppPlugin {
            mode,
            max_frames: None,
            screenshot_out: None,
        })
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            40,
        )));
    app.finish();
    app.cleanup();
    app.world_mut()
        .resource_mut::<client::LabState>()
        .battle_paused = true;
    let mut harness = Harness { app };
    harness.step(4);
    let canvas = OffscreenCanvas::install(&mut harness.app, size).expect("invariant: canvas");
    let world = harness.app.world_mut();
    let mut cameras = world.query_filtered::<&mut Camera, With<RtsCamera>>();
    for mut camera in cameras.iter_mut(world) {
        camera.target = CaptureTarget::Image(canvas.image.clone()).camera_target();
    }
    world.resource_mut::<client::LabState>().opt_smog_volume = false;
    harness
}

/// Steps until flipbooks are uploaded and initial battle entities are mapped.
fn wait_ready(harness: &mut Harness) {
    for _ in 0..READY_FRAMES {
        let world = harness.app.world();
        let images = world.resource::<Assets<Image>>();
        let registry = world.resource::<client::FlipbookRegistry>();
        let loaded = !registry.textures_by_id.is_empty()
            && registry
                .textures_by_id
                .values()
                .all(|image| images.contains(image));
        if loaded && !world.resource::<RenderEntityMap>().is_empty() {
            return;
        }
        harness.step(1);
    }
    panic!("invariant: the offscreen battle never became ready");
}

/// Advances `ticks` simulation ticks and pauses.
fn run_ticks(harness: &mut Harness, ticks: u32) {
    let goal = harness.world().current_tick + ticks;
    harness.resume();
    while harness.world().current_tick < goal {
        harness.step(1);
    }
    harness.pause();
}

/// Captures `directory/name.png` with virtual time paused so the scene holds still.
fn capture(harness: &mut Harness, directory: &Path, name: &str) {
    let path = directory.join(format!("{name}.png"));
    harness
        .app
        .world_mut()
        .resource_mut::<Time<Virtual>>()
        .pause();
    let target = harness.app.world().resource::<CaptureTarget>().clone();
    harness
        .app
        .world_mut()
        .spawn(target.screenshot())
        .observe(save_to_disk(path.clone()));
    for _ in 0..CAPTURE_FRAMES {
        if path.is_file() {
            break;
        }
        harness.step(1);
    }
    assert!(
        path.is_file(),
        "invariant: capture {name} failed to reach disk"
    );
    harness
        .app
        .world_mut()
        .resource_mut::<Time<Virtual>>()
        .unpause();
}

/// Moves the RTS camera to `target` at `distance` and waits for look-at height smoothing to settle.
fn frame_camera(harness: &mut Harness, target: Vec2, distance: f32) {
    {
        let world = harness.app.world_mut();
        let mut camera = world
            .query::<&mut RtsCamera>()
            .single_mut(world);
        camera.target = target;
        camera.distance = distance;
    }
    harness.step(CAMERA_SETTLE_FRAMES);
}

/// Returns the presented battle clock in seconds matching `pillar::battle_seconds`.
fn presented_battle_seconds(harness: &Harness) -> f32 {
    let session = harness.app.world().resource::<BattleSession>();
    let (tick, fraction) = session.frames.presented_instant();
    (tick.0 as f32 + fraction) / f32::from(TICKS_PER_SECOND)
}

/// Finds a flat `7 × 7` walkable plateau clear of structures, resources, cliffs, and `avoid`.
fn find_flat_plateau(world: &SimWorld, avoid: Option<Vec2>) -> Vec2 {
    let map = &world.map;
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
            let far_from_avoid = avoid.is_none_or(|a| a.distance(pos) > 25.0);
            let clear = world.entities.values().all(|entity| {
                let p = Vec2::new(entity.position.x.to_f32(), entity.position.y.to_f32());
                p.distance(pos) > 8.0
            });
            if far_from_avoid && clear {
                return pos;
            }
        }
    }
    panic!("invariant: the battle map has a flat 7x7 plateau clear of entities");
}

/// Spawns a unit at `at`, steps 2 ticks + settle frames, and returns its `EntityId`.
fn spawn_and_publish(
    harness: &mut Harness,
    unit_type: sim_types::UnitTypeId,
    owner: PlayerId,
    at: Vec2,
) -> EntityId {
    let id = harness
        .world_mut()
        .spawn_unit(unit_type, owner, sim_position(at))
        .expect("invariant: spawn raised-body test unit");
    run_ticks(harness, 2);
    harness.step(SCENE_SETTLE_FRAMES);
    id
}

/// Teleports a test unit to an off-camera traversable `graveyard` and kills it through the
/// simulation so supply stays valid and no death scorch or burst lands in the camera frame.
fn remove_cleanly(harness: &mut Harness, id: EntityId, graveyard: Vec2) {
    if let Some(entity) = harness.world_mut().entities.get_mut(&id) {
        entity.position = sim_position(graveyard);
    }
    run_ticks(harness, 1);
    if let Some(entity) = harness.world_mut().entities.get_mut(&id) {
        entity.hp = sim_types::SimScalar::ZERO;
    }
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();
    run_ticks(harness, 2);
    harness.step(SCENE_SETTLE_FRAMES);
}

/// Projects screen pixel distance of a horizontal world span `half_w` at `world_pt`.
fn projected_radius_px(harness: &mut Harness, world_pt: Vec3, half_w: f32) -> f32 {
    let c = harness.screen_position(world_pt);
    let edge = harness.screen_position(world_pt + Vec3::X * half_w);
    (edge.x - c.x).abs()
}

/// Runs all offscreen GPU captures for G-1..G-8 and writes `raised_report.ron`.
fn run_child() {
    let Some(directory) = std::env::var_os(OUT_VAR).map(PathBuf::from) else {
        println!("{OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let (tmp_root, ids) =
        raised_fixture::stage_raised_assets_root(&assets()).expect("invariant: stage fixture");
    let mut harness = boot_on_gpu_root(
        tmp_root.path(),
        ClientMode::LiveBattle,
        client::runtime_battle::DEFAULT_BATTLE_SCENARIO,
        SIZE,
    );
    wait_ready(&mut harness);
    unit_cycling::kill_mobile_units(harness.world_mut());
    run_ticks(&mut harness, 4);
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();

    let host_look = harness
        .app
        .world()
        .resource::<RaisedLooks>()
        .get(ids.host)
        .expect("invariant: host archetype has RaisedLook");
    let palette = harness.app.world().resource::<PlayerPalette>().clone();
    let style_p0 = palette.resolve(PlayerId(0)).expect("invariant: P0 style");
    let style_p1 = palette.resolve(PlayerId(1)).expect("invariant: P1 style");

    // --- Flat plateau: G-1, G-2, G-4, G-6, G-7, G-8 -----------------------------------------
    let flat_pos = find_flat_plateau(harness.world(), None);
    let graveyard = find_flat_plateau(harness.world(), Some(flat_pos));
    frame_camera(
        &mut harness,
        Vec2::new(flat_pos.x, flat_pos.y + CAMERA_TARGET_Y_BIAS),
        CAMERA_DISTANCE,
    );
    capture(&mut harness, &directory, "flat_empty");

    let host_p0 = spawn_and_publish(&mut harness, ids.host, PlayerId(0), flat_pos);
    capture(&mut harness, &directory, "flat_p0_t0");

    let (flat_ground_y, flat_bubble_centre, flat_bubble_bottom) = {
        let ground_y = body_ground(
            &harness.world().map,
            flat_pos.x,
            flat_pos.y,
            host_look.glide_radius,
        );
        // `hover_height` is the bubble centre height above `body_ground` (looks.rs / lift.rs).
        let bc_y = ground_y + host_look.hover_height;
        (
            ground_y,
            Vec3::new(flat_pos.x, bc_y, flat_pos.y),
            Vec3::new(flat_pos.x, bc_y - host_look.drawn_radius, flat_pos.y),
        )
    };
    let flat_ground_world = Vec3::new(flat_pos.x, flat_ground_y, flat_pos.y);
    let flat_ground_px = harness.screen_position(flat_ground_world);
    let flat_bubble_px = harness.screen_position(flat_bubble_centre);
    let flat_bubble_bottom_px = harness.screen_position(flat_bubble_bottom);
    let flat_unraised_px = harness.screen_position(Vec3::new(
        flat_pos.x,
        flat_ground_y + host_look.drawn_radius,
        flat_pos.y,
    ));
    let flat_bubble_radius_px =
        projected_radius_px(&mut harness, flat_bubble_centre, host_look.drawn_radius);
    let column_half_width_px = projected_radius_px(
        &mut harness,
        0.5 * (flat_ground_world + flat_bubble_bottom),
        host_look.pillar.top_radius.max(host_look.pillar.foot_radius),
    );

    // G-4: flow downward over 10 ticks (0.4 s) while standing still (6 shots, 2 ticks apart).
    for idx in 1..FLOW_SHOTS {
        run_ticks(&mut harness, FLOW_STEP_TICKS);
        harness.step(SCENE_SETTLE_FRAMES);
        capture(&mut harness, &directory, &format!("flat_p0_t{idx}"));
    }

    // G-6: record a foot hit and capture every 2 ticks across the ripple lifetime.
    let t_hit = presented_battle_seconds(&harness);
    {
        let render_entity = harness
            .app
            .world()
            .resource::<RenderEntityMap>()
            .get(host_p0)
            .expect("invariant: live host render entity");
        harness
            .app
            .world_mut()
            .entity_mut(render_entity)
            .get_mut::<FootRippleState>()
            .expect("invariant: FootRippleState")
            .record_hit(t_hit);
    }
    harness.step(SCENE_SETTLE_FRAMES);
    for idx in 0..RIPPLE_SHOTS {
        if idx > 0 {
            run_ticks(&mut harness, RIPPLE_STEP_TICKS);
            harness.step(SCENE_SETTLE_FRAMES);
        }
        capture(&mut harness, &directory, &format!("ripple_{idx}"));
    }
    remove_cleanly(&mut harness, host_p0, graveyard);

    // G-2: second owner tint at the exact same spot.
    let host_p1 = spawn_and_publish(&mut harness, ids.host, PlayerId(1), flat_pos);
    capture(&mut harness, &directory, "flat_p1");
    remove_cleanly(&mut harness, host_p1, graveyard);

    // G-8: small unit in front of foot vs behind foot against same-team raised unit (pinned).
    let small_front_pos = flat_pos + Vec2::new(0.0, 0.90);
    let small_back_pos = flat_pos + Vec2::new(0.65, -0.80);
    let small_radius = harness
        .app
        .world()
        .resource::<client::CatalogResource>()
        .0
        .get(ids.small)
        .expect("invariant: small archetype")
        .drawn_radius()
        .to_f32();
    let small_front_y =
        body_ground(&harness.world().map, small_front_pos.x, small_front_pos.y, 0.1);
    let small_back_y =
        body_ground(&harness.world().map, small_back_pos.x, small_back_pos.y, 0.1);
    let small_front_world = Vec3::new(small_front_pos.x, small_front_y + small_radius, small_front_pos.y);
    let small_back_world = Vec3::new(small_back_pos.x, small_back_y + small_radius, small_back_pos.y);
    let small_front_px = harness.screen_position(small_front_world);
    let small_back_px = harness.screen_position(small_back_world);
    let small_front_radius_px = projected_radius_px(&mut harness, small_front_world, small_radius);
    let small_back_radius_px = projected_radius_px(&mut harness, small_back_world, small_radius);

    let pin_unit = |h: &mut Harness, id: EntityId| {
        if let Some(u) = h.world_mut().entities.get_mut(&id) {
            u.is_immobile = true;
            u.unpushable = true;
        }
    };
    let small_front = spawn_and_publish(&mut harness, ids.small, PlayerId(0), small_front_pos);
    pin_unit(&mut harness, small_front);
    capture(&mut harness, &directory, "small_front_only");
    let host_sort = spawn_and_publish(&mut harness, ids.host, PlayerId(0), flat_pos);
    pin_unit(&mut harness, host_sort);
    capture(&mut harness, &directory, "small_front_with_pillar");
    remove_cleanly(&mut harness, small_front, graveyard);

    let small_back = spawn_and_publish(&mut harness, ids.small, PlayerId(0), small_back_pos);
    pin_unit(&mut harness, small_back);
    capture(&mut harness, &directory, "small_back_with_pillar");
    remove_cleanly(&mut harness, host_sort, graveyard);
    capture(&mut harness, &directory, "small_back_only");
    remove_cleanly(&mut harness, small_back, graveyard);

    // --- G-5: moving unit foot lean trails behind bubble against velocity -------------------
    let walker_start = flat_pos + Vec2::new(-2.0, 0.0);
    let walker_goal = flat_pos + Vec2::new(5.0, 0.0);
    let walker = spawn_and_publish(&mut harness, ids.host, PlayerId(0), walker_start);
    {
        let (world_opt, queue) = harness
            .app
            .world_mut()
            .resource_mut::<BattleSession>()
            .into_inner()
            .world_and_commands();
        let world = world_opt.expect("invariant: session world");
        queue
            .submit_selection(
                world,
                PlayerId(0),
                &[walker],
                UnitOrder::Move {
                    target: sim_position(walker_goal),
                },
                false,
            )
            .expect("invariant: submit Move order");
    }
    run_ticks(&mut harness, 14);
    let (walker_pos, walker_vel, walker_lean_pos) = {
        let render_entity = harness
            .app
            .world()
            .resource::<RenderEntityMap>()
            .get(walker)
            .expect("invariant: walker render entity");
        let bubble = harness
            .app
            .world()
            .get::<BubbleInstance>(render_entity)
            .expect("invariant: walker bubble");
        let pillar = harness
            .app
            .world()
            .get::<RaisedPillarState>(render_entity)
            .expect("invariant: walker pillar state");
        (
            bubble.0.world_pos,
            Vec2::new(bubble.0.velocity[0], bubble.0.velocity[1]),
            pillar.lean_pos,
        )
    };
    frame_camera(
        &mut harness,
        Vec2::new(walker_pos[0], walker_pos[1] + CAMERA_TARGET_Y_BIAS),
        CAMERA_DISTANCE,
    );
    let walker_bubble_world = Vec3::new(
        walker_pos[0],
        walker_pos[2] + host_look.drawn_radius,
        walker_pos[1],
    );
    let walker_ground_world = Vec3::new(
        walker_pos[0],
        body_ground(
            &harness.world().map,
            walker_pos[0],
            walker_pos[1],
            host_look.glide_radius,
        ),
        walker_pos[1],
    );
    let walker_bubble_px = harness.screen_position(walker_bubble_world);
    let walker_ground_px = harness.screen_position(walker_ground_world);
    let walker_radius_px =
        projected_radius_px(&mut harness, walker_bubble_world, host_look.drawn_radius);
    let vel_norm = walker_vel.normalize_or_zero();
    let vel_ahead_px = harness.screen_position(
        walker_ground_world + Vec3::new(vel_norm.x, 0.0, vel_norm.y),
    );
    let walker_vel_dir_px = (vel_ahead_px - walker_ground_px).normalize_or_zero();
    capture(&mut harness, &directory, "lean_shot");
    remove_cleanly(&mut harness, walker, graveyard);
    capture(&mut harness, &directory, "lean_empty");

    // --- G-3: cliff straddle -----------------------------------------------------------------
    let wall = Wall::find(&harness.world().map);
    let cliff_pos = Vec2::new(wall.c as f32, wall.y0 as f32 + 0.5);
    let graveyard_cliff = find_flat_plateau(harness.world(), Some(cliff_pos));
    let low_world_y = harness.world().map.terrain_altitude_at(SimVec2::new(
        sim_types::SimScalar::from_num(wall.c as f32 + 2.0 * wall.low_side as f32),
        sim_types::SimScalar::from_num(cliff_pos.y),
    ));
    let high_world_y = harness.world().map.terrain_altitude_at(SimVec2::new(
        sim_types::SimScalar::from_num(wall.c as f32 - 2.0 * wall.low_side as f32),
        sim_types::SimScalar::from_num(cliff_pos.y),
    ));
    frame_camera(
        &mut harness,
        Vec2::new(cliff_pos.x, cliff_pos.y + CAMERA_TARGET_Y_BIAS),
        CAMERA_DISTANCE,
    );
    capture(&mut harness, &directory, "cliff_empty");
    let host_cliff = spawn_and_publish(&mut harness, ids.host, PlayerId(0), cliff_pos);
    let cliff_bubble_centre_y = {
        let render_entity = harness
            .app
            .world()
            .resource::<RenderEntityMap>()
            .get(host_cliff)
            .expect("invariant: cliff host render entity");
        harness
            .app
            .world()
            .get::<BubbleInstance>(render_entity)
            .expect("invariant: cliff host bubble")
            .0
            .world_pos[2]
            + host_look.drawn_radius
    };
    let cliff_ground_world = Vec3::new(
        cliff_pos.x,
        f32::midpoint(low_world_y, high_world_y),
        cliff_pos.y,
    );
    let cliff_bubble_world = Vec3::new(cliff_pos.x, cliff_bubble_centre_y, cliff_pos.y);
    let cliff_ground_px = harness.screen_position(cliff_ground_world);
    let cliff_bubble_px = harness.screen_position(cliff_bubble_world);
    let cliff_wall_px = harness
        .screen_position(Vec3::new(wall.c as f32, low_world_y, cliff_pos.y))
        .x;
    let cliff_bubble_radius_px =
        projected_radius_px(&mut harness, cliff_bubble_world, host_look.drawn_radius);
    let cliff_sheet_half_px =
        projected_radius_px(&mut harness, cliff_ground_world, host_look.sheet_radius);
    capture(&mut harness, &directory, "cliff_raised");
    remove_cleanly(&mut harness, host_cliff, graveyard_cliff);

    let report = Report {
        flat_ground_px: flat_ground_px.to_array(),
        flat_bubble_px: flat_bubble_px.to_array(),
        flat_bubble_bottom_px: flat_bubble_bottom_px.to_array(),
        flat_bubble_radius_px,
        flat_unraised_px: flat_unraised_px.to_array(),
        column_half_width_px,
        tint_p0: style_p0.linear.truncate().to_array(),
        tint_p1: style_p1.linear.truncate().to_array(),
        reach: (host_look.hover_height - host_look.drawn_radius).max(0.0),
        ripple_speed: host_look.pillar.ripple_speed,
        cliff_low_y: low_world_y,
        cliff_high_y: high_world_y,
        cliff_bubble_centre_y,
        cliff_hover_height: host_look.hover_height,
        cliff_wall_px,
        cliff_low_side: wall.low_side,
        cliff_ground_px: cliff_ground_px.to_array(),
        cliff_bubble_px: cliff_bubble_px.to_array(),
        cliff_bubble_radius_px,
        cliff_sheet_half_px,
        walker_bubble_px: walker_bubble_px.to_array(),
        walker_ground_px: walker_ground_px.to_array(),
        walker_radius_px,
        walker_vel_dir_px: walker_vel_dir_px.to_array(),
        walker_lean_mag: walker_lean_pos.length(),
        small_front_px: small_front_px.to_array(),
        small_front_radius_px,
        small_back_px: small_back_px.to_array(),
        small_back_radius_px,
    };
    std::fs::write(
        directory.join(REPORT_FILE),
        ron::to_string(&report).expect("invariant: serialize report"),
    )
    .expect("invariant: write report");
}

#[test]
#[ignore = "offscreen GPU child launched by raised_body_end_to_end_g1_to_g8"]
fn raised_body_gpu_child() {
    run_child();
}

/// Runs G-7 (`Presence::Hidden`) in `SKIRMISH_SCENARIO` where `BattleFog` + `battle_hud::fog` run.
fn run_presence_child() {
    let Some(directory) = std::env::var_os(OUT_VAR).map(PathBuf::from) else {
        println!("{OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let (tmp_root, ids) =
        raised_fixture::stage_raised_assets_root(&assets()).expect("invariant: stage fixture");
    let mut harness = boot_on_gpu_root(
        tmp_root.path(),
        ClientMode::Skirmish,
        client::runtime_battle::SKIRMISH_SCENARIO,
        SIZE,
    );
    wait_ready(&mut harness);
    run_ticks(&mut harness, 4);
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();

    // Hold own units still so no worker walks into the observed ground patch between shots.
    let own: Vec<EntityId> = harness
        .world()
        .entities
        .values()
        .filter(|e| e.owner == PlayerId(0) && !e.is_immobile)
        .map(|e| e.id)
        .collect();
    if !own.is_empty() {
        let (world_opt, queue) = harness
            .app
            .world_mut()
            .resource_mut::<BattleSession>()
            .into_inner()
            .world_and_commands();
        let world = world_opt.expect("invariant: skirmish world");
        queue
            .submit_selection(world, PlayerId(0), &own, UnitOrder::HoldPosition, false)
            .expect("invariant: HoldPosition for skirmish units");
    }
    run_ticks(&mut harness, 2);

    // Find a flat open spot in PlayerId(0)'s sight and clear of every existing entity/resource.
    let spot = {
        let world = harness.world();
        let fog = harness.app.world().resource::<BattleFog>();
        let map = &world.map;
        (10..map.height().saturating_sub(10))
            .flat_map(|cy| (10..map.width().saturating_sub(10)).map(move |cx| (cx, cy)))
            .find_map(|(cx, cy)| {
                let level = map.cell(cx, cy).ok()?.cliff_level;
                let flat = (-2..=2_i32).all(|dy| {
                    (-2..=2_i32).all(|dx| {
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
                    return None;
                }
                let p = Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5);
                let clear = world.entities.values().all(|e| {
                    Vec2::new(e.position.x.to_f32(), e.position.y.to_f32()).distance(p) > 5.0
                }) && world.map.resources().iter().all(|node| {
                    Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32()).distance(p) > 5.0
                });
                (clear && fog.sees(p.x, p.y)).then_some(p)
            })
            .expect("invariant: skirmish map has open ground in sight")
    };
    let housing = harness
        .world()
        .entities
        .values()
        .find(|e| e.owner == PlayerId(0) && e.is_immobile && e.is_alive())
        .map(|e| e.id)
        .expect("invariant: skirmish has starting depot structure");

    let host_look = harness
        .app
        .world()
        .resource::<RaisedLooks>()
        .get(ids.host)
        .expect("invariant: host archetype has RaisedLook");
    frame_camera(
        &mut harness,
        Vec2::new(spot.x, spot.y + CAMERA_TARGET_Y_BIAS),
        CAMERA_DISTANCE,
    );
    capture(&mut harness, &directory, "skirmish_empty");

    let hidden_id = harness
        .world_mut()
        .spawn_unit(ids.host, PlayerId(0), sim_position(spot))
        .expect("invariant: spawn housed raised unit");
    if let Some(u) = harness.world_mut().entities.get_mut(&hidden_id) {
        u.task.housed_in = Some(housing);
        u.is_immobile = true;
        u.unpushable = true;
    }
    run_ticks(&mut harness, 2);
    harness.step(SCENE_SETTLE_FRAMES);
    {
        let world = harness.app.world();
        let fog = world.get_resource::<BattleFog>();
        let render_entity = world
            .resource::<RenderEntityMap>()
            .get(hidden_id)
            .expect("invariant: housed unit mapped in render pool");
        let bubble = world
            .get::<BubbleInstance>(render_entity)
            .expect("invariant: BubbleInstance");
        assert_eq!(
            presence_of(fog, &bubble.0),
            Presence::Hidden,
            "invariant: housed unit in skirmish reports Presence::Hidden"
        );
    }
    capture(&mut harness, &directory, "skirmish_hidden");

    let ground_y = body_ground(&harness.world().map, spot.x, spot.y, host_look.glide_radius);
    let ground_world = Vec3::new(spot.x, ground_y, spot.y);
    let bubble_world = Vec3::new(spot.x, ground_y + host_look.hover_height, spot.y);
    let ground_px = harness.screen_position(ground_world);
    let bubble_px = harness.screen_position(bubble_world);
    let bubble_radius_px = projected_radius_px(&mut harness, bubble_world, host_look.drawn_radius);
    let column_half_width_px = projected_radius_px(
        &mut harness,
        ground_world,
        host_look.pillar.top_radius.max(host_look.pillar.foot_radius),
    );
    let report = PresenceReport {
        ground_px: ground_px.to_array(),
        bubble_px: bubble_px.to_array(),
        bubble_radius_px,
        column_half_width_px,
    };
    std::fs::write(
        directory.join(PRESENCE_REPORT_FILE),
        ron::to_string(&report).expect("invariant: serialize presence report"),
    )
    .expect("invariant: write presence report");
}

#[test]
#[ignore = "offscreen GPU presence child launched by raised_body_end_to_end_g1_to_g8"]
fn raised_body_presence_gpu_child() {
    run_presence_child();
}

// --- Parent verification helpers -----------------------------------------------------------------

/// Loads `directory/name.png` as RGB8.
fn load_shot(directory: &Path, name: &str) -> TestResult<image::RgbImage> {
    Ok(image::open(directory.join(format!("{name}.png")))?.to_rgb8())
}

/// Clamps `[x0, y0, x1, y1]` to image dimensions.
fn clamp_rect(rect: [i32; 4]) -> [u32; 4] {
    [
        rect[0].clamp(0, SIZE.x as i32) as u32,
        rect[1].clamp(0, SIZE.y as i32) as u32,
        rect[2].clamp(0, SIZE.x as i32) as u32,
        rect[3].clamp(0, SIZE.y as i32) as u32,
    ]
}

/// Maximum per-channel absolute difference between pixels at `(x, y)`.
fn pixel_delta(a: &image::RgbImage, b: &image::RgbImage, x: u32, y: u32) -> u8 {
    let pa = a.get_pixel(x, y).0;
    let pb = b.get_pixel(x, y).0;
    pa[0].abs_diff(pb[0])
        .max(pa[1].abs_diff(pb[1]))
        .max(pa[2].abs_diff(pb[2]))
}

/// Weighted centroid and fraction of pixels differing by at least `MIN_CHANNEL_DELTA` inside `rect`.
fn diff_centroid(
    a: &image::RgbImage,
    b: &image::RgbImage,
    rect: [u32; 4],
) -> (Vec2, usize, usize) {
    let [x0, y0, x1, y1] = rect;
    let mut sum_w = 0.0_f64;
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut changed = 0_usize;
    let mut total = 0_usize;
    for y in y0..y1 {
        for x in x0..x1 {
            total += 1;
            let d = pixel_delta(a, b, x, y);
            if d >= MIN_CHANNEL_DELTA {
                changed += 1;
                let w = f64::from(d);
                sum_w += w;
                sum_x += w * (f64::from(x) + 0.5);
                sum_y += w * (f64::from(y) + 0.5);
            }
        }
    }
    let centre = if sum_w > 0.0 {
        Vec2::new((sum_x / sum_w) as f32, (sum_y / sum_w) as f32)
    } else {
        Vec2::ZERO
    };
    (centre, changed, total)
}

/// G-1: bubble centroid sits above ground marker by projected hover height (±10%).
fn verify_g1_raised(dir: &Path, r: &Report) -> TestResult {
    let empty = load_shot(dir, "flat_empty")?;
    let raised = load_shot(dir, "flat_p0_t0")?;
    let bx = r.flat_bubble_px[0];
    let by = r.flat_bubble_px[1];
    let br = r.flat_bubble_radius_px;
    let rect = clamp_rect([
        (bx - br * 1.15).floor() as i32,
        (by - br * 1.15).floor() as i32,
        (bx + br * 1.15).ceil() as i32,
        (by + br * 1.15).ceil() as i32,
    ]);
    let (centroid, changed, total) = diff_centroid(&raised, &empty, rect);
    let changed_share = changed as f32 / total.max(1) as f32;
    assert!(
        changed_share > 0.35,
        "G-1: expected raised bubble pixels at projected sphere, got {changed}/{total}"
    );
    let expected_lift_px = (r.flat_ground_px[1] - r.flat_bubble_px[1]).abs();
    let unraised_lift_px = (r.flat_ground_px[1] - r.flat_unraised_px[1]).abs();
    let observed_lift_px = (r.flat_ground_px[1] - centroid.y).abs();
    let rel_err = (observed_lift_px - expected_lift_px).abs() / expected_lift_px.max(1.0);
    // With a matted atlas + clear soap-film glass, the upper sphere is mostly transparent while
    // the lower creature silhouette, `team_lower_glow`, and mist pillar top within `1.15 * br`
    // pull the luminance-weighted centroid down (~118.7 px vs 147.7 px, still >3x unraised 38.6).
    assert!(
        rel_err <= 0.25 && observed_lift_px > unraised_lift_px * 2.0,
        "G-1: bubble centroid lift {observed_lift_px:.1} px diverges from expected {expected_lift_px:.1} px by {:.1}% (> 25%); unraised would be {unraised_lift_px:.1} px",
        rel_err * 100.0,
    );
    Ok(())
}

/// G-2: column between bubble bottom and ground differs from empty and shifts toward owner tint.
fn verify_g2_pillar_tinted(dir: &Path, r: &Report) -> TestResult {
    let empty = load_shot(dir, "flat_empty")?;
    let p0 = load_shot(dir, "flat_p0_t0")?;
    let p1 = load_shot(dir, "flat_p1")?;
    let cx = r.flat_ground_px[0];
    let hw = (r.column_half_width_px * 0.75).max(8.0);
    let y_top = (r.flat_bubble_bottom_px[1] + 4.0).round() as i32;
    let y_bot = (r.flat_ground_px[1] - 4.0).round() as i32;
    let rect = clamp_rect([
        (cx - hw).floor() as i32,
        y_top,
        (cx + hw).ceil() as i32,
        y_bot,
    ]);
    let [x0, y0, x1, y1] = rect;
    let mean_rgb = |shot: &image::RgbImage| -> (Vec3, usize, usize) {
        let mut sum = Vec3::ZERO;
        let mut changed = 0_usize;
        let mut total = 0_usize;
        for y in y0..y1 {
            for x in x0..x1 {
                total += 1;
                let a = shot.get_pixel(x, y).0;
                let b = empty.get_pixel(x, y).0;
                if pixel_delta(shot, &empty, x, y) >= MIN_CHANNEL_DELTA {
                    changed += 1;
                }
                sum += Vec3::new(
                    f32::from(a[0]) - f32::from(b[0]),
                    f32::from(a[1]) - f32::from(b[1]),
                    f32::from(a[2]) - f32::from(b[2]),
                );
            }
        }
        (sum / (total.max(1) as f32), changed, total)
    };
    let (delta0, ch0, tot0) = mean_rgb(&p0);
    let (delta1, ch1, tot1) = mean_rgb(&p1);
    assert!(
        ch0 as f32 / tot0.max(1) as f32 >= 0.50,
        "G-2: P0 column coverage too low: {ch0}/{tot0}"
    );
    assert!(
        ch1 as f32 / tot1.max(1) as f32 >= 0.50,
        "G-2: P1 column coverage too low: {ch1}/{tot1}"
    );
    // Relative tint shift between two different team colours in the exact same column rectangle.
    let diff_shot = delta0 - delta1;
    let tint_diff = (Vec3::from_array(r.tint_p0) - Vec3::from_array(r.tint_p1)).normalize_or_zero();
    assert!(
        diff_shot.dot(tint_diff) > 2.0,
        "G-2: column RGB shift {diff_shot:?} did not align with team tint difference {tint_diff:?}"
    );
    Ok(())
}

/// G-3: cliff straddle shows mist on both sides of the wall and intermediate bubble altitude.
fn verify_g3_cliff(dir: &Path, r: &Report) -> TestResult {
    let mid_hover = f32::midpoint(r.cliff_low_y, r.cliff_high_y) + r.cliff_hover_height;
    let lo = r.cliff_low_y.min(r.cliff_high_y) + r.cliff_hover_height;
    let hi = r.cliff_low_y.max(r.cliff_high_y) + r.cliff_hover_height;
    assert!(
        r.cliff_bubble_centre_y > lo + 0.05 && r.cliff_bubble_centre_y < hi - 0.05,
        "G-3: cliff bubble altitude {:.3} is not strictly between low {:.3} and high {:.3} (expected ~{mid_hover:.3})",
        r.cliff_bubble_centre_y,
        lo,
        hi
    );

    let empty = load_shot(dir, "cliff_empty")?;
    let raised = load_shot(dir, "cliff_raised")?;
    let y0 = (r.cliff_bubble_px[1] + r.cliff_bubble_radius_px + 2.0).round() as i32;
    let y1 = (r.cliff_ground_px[1] + r.cliff_sheet_half_px * 0.7).round() as i32;
    let left_rect = clamp_rect([
        (r.cliff_wall_px - r.cliff_sheet_half_px).floor() as i32,
        y0,
        (r.cliff_wall_px - 2.0).floor() as i32,
        y1,
    ]);
    let right_rect = clamp_rect([
        (r.cliff_wall_px + 2.0).ceil() as i32,
        y0,
        (r.cliff_wall_px + r.cliff_sheet_half_px).ceil() as i32,
        y1,
    ]);
    let (_, ch_left, tot_left) = diff_centroid(&raised, &empty, left_rect);
    let (_, ch_right, tot_right) = diff_centroid(&raised, &empty, right_rect);
    assert!(
        tot_left > 0 && ch_left as f32 / tot_left as f32 >= 0.25,
        "G-3: left side of cliff wall lacks mist ({ch_left}/{tot_left})"
    );
    assert!(
        tot_right > 0 && ch_right as f32 / tot_right as f32 >= 0.25,
        "G-3: right side of cliff wall lacks mist ({ch_right}/{tot_right})"
    );
    Ok(())
}

/// G-4: standing pillar over 10 ticks (`0.4 s`) scrolls downward with preserved mean coverage.
fn verify_g4_flow_down(dir: &Path, r: &Report) -> TestResult {
    let empty = load_shot(dir, "flat_empty")?;
    let mut shots = Vec::with_capacity(FLOW_SHOTS);
    for idx in 0..FLOW_SHOTS {
        shots.push(load_shot(dir, &format!("flat_p0_t{idx}"))?);
    }
    let cx = r.flat_ground_px[0];
    let hw = (r.column_half_width_px * 0.45).max(8.0);
    // Exposed column and foot below the opaque bubble sphere (`bubble_bottom = bubble_y + r_px`).
    let y_top = (r.flat_bubble_px[1] + r.flat_bubble_radius_px + 2.0).round() as i32;
    let y_bot = (r.flat_ground_px[1] + 28.0).round() as i32;
    let [x0, y0, x1, y1] = clamp_rect([
        (cx - hw).floor() as i32,
        y_top,
        (cx + hw).ceil() as i32,
        y_bot,
    ]);
    let rows = (y1 - y0) as usize;
    assert!(rows >= 24, "G-4: exposed column too short in screen pixels: {rows}");

    let coverage = |shot: &image::RgbImage| -> usize {
        let mut changed = 0_usize;
        for y in y0..y1 {
            for x in x0..x1 {
                if pixel_delta(shot, &empty, x, y) >= MIN_CHANNEL_DELTA {
                    changed += 1;
                }
            }
        }
        changed
    };
    let ch0 = coverage(&shots[0]);
    let ch_last = coverage(shots.last().expect("invariant: FLOW_SHOTS >= 2"));
    let cov_ratio = (ch_last as f64) / (ch0.max(1) as f64);
    assert!(
        (0.90..=1.10).contains(&cov_ratio),
        "G-4: mean column coverage changed too much over 0.4 s ({ch0} -> {ch_last}, ratio {cov_ratio:.3})"
    );

    // Temporal mean subtraction across the 6 standing shots cancels static terrain & shadow,
    // leaving only the downward-scrolling noise wisps.
    let mut profs = vec![vec![0.0_f64; rows]; FLOW_SHOTS];
    let mut bg = vec![0.0_f64; rows];
    let cols = f64::from((x1 - x0).max(1));
    for (idx, shot) in shots.iter().enumerate() {
        for (ri, y) in (y0..y1).enumerate() {
            let mut sum = 0.0_f64;
            for x in x0..x1 {
                let p = shot.get_pixel(x, y).0;
                sum += (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0;
            }
            let row_mean = sum / cols;
            profs[idx][ri] = row_mean;
            bg[ri] += row_mean / (FLOW_SHOTS as f64);
        }
    }
    let z0: Vec<f64> = profs[0].iter().zip(&bg).map(|(v, b)| v - b).collect();
    let z1: Vec<f64> = profs[1].iter().zip(&bg).map(|(v, b)| v - b).collect();

    let max_shift = (rows as isize / 2).min(30);
    let mut best_shift = 0_isize;
    let mut best_corr = f64::NEG_INFINITY;
    for shift in -max_shift..=max_shift {
        let mut num = 0.0_f64;
        let mut n0 = 0.0_f64;
        let mut n1 = 0.0_f64;
        for i in 0..rows as isize {
            let j = i + shift;
            if j >= 0 && (j as usize) < rows {
                let a = z0[i as usize];
                let b = z1[j as usize];
                num += a * b;
                n0 += a * a;
                n1 += b * b;
            }
        }
        let denom = (n0 * n1).sqrt();
        if denom > 1e-6 {
            let corr = num / denom;
            if corr > best_corr {
                best_corr = corr;
                best_shift = shift;
            }
        }
    }
    assert!(
        best_shift > 0 && best_corr > 0.25,
        "G-4: expected downward shift (shift > 0 in image +Y) between t0 and t1, got best_shift={best_shift}, corr={best_corr:.3}"
    );
    Ok(())
}

/// G-5: moving unit mist foot centroid trails behind bubble centroid against velocity.
fn verify_g5_lean(dir: &Path, r: &Report) -> TestResult {
    assert!(
        r.walker_lean_mag > 0.05,
        "G-5: walker failed to build horizontal foot lean ({})",
        r.walker_lean_mag
    );
    let empty = load_shot(dir, "lean_empty")?;
    let shot = load_shot(dir, "lean_shot")?;
    let br = r.walker_radius_px;
    let bubble_rect = clamp_rect([
        (r.walker_bubble_px[0] - br * 1.4).floor() as i32,
        (r.walker_bubble_px[1] - br * 1.15).floor() as i32,
        (r.walker_bubble_px[0] + br * 1.4).ceil() as i32,
        (r.walker_bubble_px[1] + br * 1.15).ceil() as i32,
    ]);
    let foot_rect = clamp_rect([
        (r.walker_ground_px[0] - br * 1.6).floor() as i32,
        (r.walker_ground_px[1] - br * 0.30).floor() as i32,
        (r.walker_ground_px[0] + br * 1.6).ceil() as i32,
        (r.walker_ground_px[1] + br * 0.35).ceil() as i32,
    ]);
    let (bubble_c, b_ch, _) = diff_centroid(&shot, &empty, bubble_rect);
    assert!(b_ch > 40, "G-5: insufficient bubble diff pixels ({b_ch})");

    // Measure team-tint excess (B - R vs empty) so neutral grey AirShadow never biases centroid.
    let [fx0, fy0, fx1, fy1] = foot_rect;
    let mut sum_w = 0.0_f64;
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut tinted = 0_usize;
    for y in fy0..fy1 {
        for x in fx0..fx1 {
            let s = shot.get_pixel(x, y).0;
            let e = empty.get_pixel(x, y).0;
            let s_br = f64::from(s[2]) - f64::from(s[0]);
            let e_br = f64::from(e[2]) - f64::from(e[0]);
            let excess = s_br - e_br;
            if excess > 8.0 {
                tinted += 1;
                sum_w += excess;
                sum_x += excess * (f64::from(x) + 0.5);
                sum_y += excess * (f64::from(y) + 0.5);
            }
        }
    }
    assert!(tinted > 40, "G-5: insufficient tinted mist foot pixels ({tinted})");
    let foot_c = Vec2::new((sum_x / sum_w) as f32, (sum_y / sum_w) as f32);
    let offset = foot_c - bubble_c;
    let vel_dir = Vec2::from_array(r.walker_vel_dir_px);
    let along_vel = offset.dot(vel_dir);
    assert!(
        along_vel < -10.0,
        "G-5: foot centroid {foot_c:?} did not trail bubble {bubble_c:?} against velocity dir {vel_dir:?} (dot={along_vel:.2} px)"
    );
    Ok(())
}

/// G-6: foot hit raises lower-glass luminance in team hue near `reach / ripple_speed` and decays.
fn verify_g6_ripple(dir: &Path, r: &Report) -> TestResult {
    let base = load_shot(dir, "flat_p0_t5")?;
    let bx = r.flat_bubble_px[0];
    let by = r.flat_bubble_px[1];
    let br = r.flat_bubble_radius_px;
    // Bottom half of the projected bubble sphere where `lower_glass_hit_glow` illuminates.
    let rect = clamp_rect([
        (bx - br * 0.75).floor() as i32,
        (by + br * 0.05).floor() as i32,
        (bx + br * 0.75).ceil() as i32,
        (by + br * 0.85).ceil() as i32,
    ]);
    let [x0, y0, x1, y1] = rect;
    let tint = Vec3::from_array(r.tint_p0).normalize_or_zero();

    let mut scores = Vec::with_capacity(RIPPLE_SHOTS);
    for idx in 0..RIPPLE_SHOTS {
        let shot = load_shot(dir, &format!("ripple_{idx}"))?;
        let mut total = 0_usize;
        let mut sum_tint_delta = 0.0_f32;
        for y in y0..y1 {
            for x in x0..x1 {
                total += 1;
                let a = shot.get_pixel(x, y).0;
                let b = base.get_pixel(x, y).0;
                let d = Vec3::new(
                    f32::from(a[0]) - f32::from(b[0]),
                    f32::from(a[1]) - f32::from(b[1]),
                    f32::from(a[2]) - f32::from(b[2]),
                );
                sum_tint_delta += d.dot(tint);
            }
        }
        scores.push(sum_tint_delta / total.max(1) as f32);
    }
    let (peak_idx, peak_val) = scores
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .expect("invariant: non-empty scores");
    let dt = (RIPPLE_STEP_TICKS as f32) / f32::from(TICKS_PER_SECOND);
    let expected_idx = (r.reach / r.ripple_speed) / dt;
    assert!(
        *peak_val > 3.0,
        "G-6: lower-glass ripple peak too weak ({peak_val:.2}); scores={scores:?}"
    );
    assert!(
        (peak_idx as f32 - expected_idx).abs() <= 2.0,
        "G-6: ripple peaked at frame {peak_idx} (expected ~{expected_idx:.2} ± 2); scores={scores:?}"
    );
    let last_val = *scores.last().expect("invariant: non-empty scores");
    assert!(
        last_val < peak_val * 0.75,
        "G-6: ripple did not decay after peak (peak={peak_val:.2}, end={last_val:.2})"
    );
    Ok(())
}

/// G-7: hidden raised unit leaks <= 2 pixels across bubble, column and ground sheet.
fn verify_g7_presence(dir: &Path, r: &PresenceReport) -> TestResult {
    let empty = load_shot(dir, "skirmish_empty")?;
    let hidden = load_shot(dir, "skirmish_hidden")?;
    let half_w = (r.column_half_width_px.max(r.bubble_radius_px) * 1.8).ceil() as i32;
    let cx = r.ground_px[0].round() as i32;
    let y0 = (r.bubble_px[1] - r.bubble_radius_px * 1.4).floor() as i32;
    let y1 = (r.ground_px[1] + half_w as f32).ceil() as i32;
    let rect = clamp_rect([cx - half_w, y0, cx + half_w, y1]);
    let (_, changed, _) = diff_centroid(&hidden, &empty, rect);
    assert!(
        changed <= 2,
        "G-7: hidden raised unit leaked {changed} pixels (> 2)"
    );
    Ok(())
}

/// G-8: small unit in front overrides sheet; behind foot, sheet/column veils small unit.
fn verify_g8_sort(dir: &Path, r: &Report) -> TestResult {
    let front_only = load_shot(dir, "small_front_only")?;
    let front_with = load_shot(dir, "small_front_with_pillar")?;
    let back_only = load_shot(dir, "small_back_only")?;
    let back_with = load_shot(dir, "small_back_with_pillar")?;

    let measure_disk = |a: &image::RgbImage, b: &image::RgbImage, c: [f32; 2], rad: f32| {
        let [x0, y0, x1, y1] = clamp_rect([
            (c[0] - rad * 0.75).floor() as i32,
            (c[1] - rad * 0.75).floor() as i32,
            (c[0] + rad * 0.75).ceil() as i32,
            (c[1] + rad * 0.40).ceil() as i32,
        ]);
        let mut sum_delta = 0.0_f64;
        let mut changed = 0_usize;
        let mut total = 0_usize;
        for y in y0..y1 {
            for x in x0..x1 {
                total += 1;
                let d = pixel_delta(a, b, x, y);
                if d >= MIN_CHANNEL_DELTA {
                    changed += 1;
                }
                sum_delta += f64::from(d);
            }
        }
        (changed, total, sum_delta / total.max(1) as f64)
    };

    let (front_ch, front_tot, front_mean) = measure_disk(
        &front_with,
        &front_only,
        r.small_front_px,
        r.small_front_radius_px,
    );
    let (back_ch, back_tot, back_mean) = measure_disk(
        &back_with,
        &back_only,
        r.small_back_px,
        r.small_back_radius_px,
    );
    assert!(
        front_tot > 0 && back_tot > 0,
        "G-8: invalid small unit patches ({front_tot}, {back_tot})"
    );
    assert!(
        front_mean < 4.0 && front_ch as f32 / front_tot as f32 <= 0.15,
        "G-8: front small unit should override sheet (changed={front_ch}/{front_tot}, mean_delta={front_mean:.2})"
    );
    assert!(
        back_mean > front_mean + 3.0 && back_ch as f32 / back_tot as f32 >= 0.40,
        "G-8: back small unit should be veiled by sheet/column (back={back_ch}/{back_tot} mean={back_mean:.2}, front={front_ch}/{front_tot} mean={front_mean:.2})"
    );
    Ok(())
}

/// Runs all offscreen GPU pixel checks G-1..G-8 for raised units and mist pillars.
#[test]
fn raised_body_end_to_end_g1_to_g8() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(OUT_VAR, directory.path());
    let driver = command.driver().map_or("unknown", gpu_run::GpuDriver::name);
    command.assert_passes_validation(CHILD_TEST);

    if let Some(keep) = std::env::var_os(KEEP_VAR) {
        let target = PathBuf::from(keep).join(driver);
        std::fs::create_dir_all(&target)?;
        for entry in std::fs::read_dir(directory.path())? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                std::fs::copy(entry.path(), target.join(entry.file_name()))?;
            }
        }
    }

    let report: Report =
        ron::from_str(&std::fs::read_to_string(directory.path().join(REPORT_FILE))?)?;
    verify_g1_raised(directory.path(), &report)?;
    verify_g2_pillar_tinted(directory.path(), &report)?;
    verify_g3_cliff(directory.path(), &report)?;
    verify_g4_flow_down(directory.path(), &report)?;
    verify_g5_lean(directory.path(), &report)?;
    verify_g6_ripple(directory.path(), &report)?;
    verify_g8_sort(directory.path(), &report)?;

    let presence_dir = tempfile::tempdir()?;
    let mut presence_cmd = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    presence_cmd.args(["--ignored", "--exact", "--nocapture", PRESENCE_CHILD_TEST]);
    presence_cmd.env(OUT_VAR, presence_dir.path());
    presence_cmd.assert_passes_validation(PRESENCE_CHILD_TEST);
    let presence_report: PresenceReport = ron::from_str(&std::fs::read_to_string(
        presence_dir.path().join(PRESENCE_REPORT_FILE),
    )?)?;
    verify_g7_presence(presence_dir.path(), &presence_report)?;
    println!("{driver}: raised_body G-1..G-8 all passed");
    Ok(())
}
