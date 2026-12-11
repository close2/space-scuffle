//! A burrowed stance that moves by research, on a real GPU (plan `2026-12-08-zerg-burrow` §10
//! C-3, D-8, register entry B-345).
//!
//! # Responsibility
//! Proves the burrowed mover's presentation all the way to pixels in the production client
//! playing the shipped skirmish. The child stages three shots of one of the player's units whose
//! burrowed stance may move at an authored speed of zero (rule M; the Roach analogue), on open
//! ground the player sees:
//! - **standing**: the unit in its default stance, its Burrow researched;
//! - **burrowed**: the same unit after a real Burrow command, its channel ended: drawn from its
//!   own clips with the burrow looks (no clip of its own exists for the stance, B-345), and
//!   standing still, so no trail;
//! - **moving**: its motion researched, a real Move command walks it underground; the clock
//!   stops while it moves.
//!
//! The parent checks what was published (the stance, the concealment, the velocity), that the
//! stance's `moving` trail was laid only while it moved, and that each shot changes the unit's
//! screen patch against the one before. With `SPACE_SCUFFLE_BURROW_EVIDENCE_DIR` set, the parent
//! copies the shots there, named by the driver, for the evidence file.
//!
//! # How it fits
//! The pixel test re-executes this test binary on the GPU through `support/gpu_run.rs` (charter
//! §7, check C21), as `concealment_gpu_tests.rs` does. The unit and its researches are found by
//! catalog properties; no catalog identity is named.
//!
//! # Invariants verified
//! - The staging published what it claims: the stance, the concealment and the velocity of
//!   each shot, and the number of trails laid by each.
//! - Each world change is published by a tick before the clock stops for its shot.
//! - No shot is taken before the scene could be drawn whole for some frames
//!   (`support/shot_ready.rs`, B-262).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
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
#[path = "support/gpu_run.rs"]
mod gpu_run;
#[path = "support/shot_ready.rs"]
mod shot_ready;

use std::path::{Path, PathBuf};

use battle_harness::{assets, presentable, sim_position};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use client::battle_pipeline::commands::{mode_of_ability, ModeDirection};
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::session::BattleSession;
use client::battle_pipeline::BattleSet;
use client::bubble_shader::BubbleInstance;
use client::effects::catalog::UnitEffectTables;
use client::effects::runtime::EffectRuntime;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::scene_controller::LiveBattleBubble;
use client::{ClientMode, LabState, RtsCamera};
use serde::{Deserialize, Serialize};
use sim_core::{SimWorld, UnitArchetype};
use sim_map::CellFlags;
use sim_types::{Concealment, EntityId, PlayerId, SimScalar, UnitOrder, UnitTypeId, UpgradeEffect};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the child writes to.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_BURROW_MOVER_CHILD_OUT";
/// Environment variable naming a directory the parent copies its shots to.
const EVIDENCE_VAR: &str = "SPACE_SCUFFLE_BURROW_EVIDENCE_DIR";
/// Name of the libtest entry the pixel test launches.
const CHILD_TEST: &str = "burrow_mover_child";
/// Frame cap that makes the media policy strict. The GPU run's own deadline ends a stuck child.
const CHILD_FRAME_LIMIT: u64 = 100_000;
/// File the child writes its [`MoverReport`] to.
const REPORT_FILE: &str = "report.ron";

/// The viewer: the skirmish's first seat.
const VIEWER: PlayerId = PlayerId(0);

/// Rendered frames between a published change and its capture, counted once the scene could be
/// drawn whole for [`shot_ready::IDLE_FRAMES`] frames (B-262).
const SETTLE_FRAMES: u32 = 3;
/// Frames the camera's look height must hold still before the first shot.
const STILL_CAMERA_FRAMES: u32 = 3;
/// Ticks the clock runs after the Burrow command before the burrowed shot: the channel (at most
/// 10 ticks plus its random delay, plan §2.3) and the dig's own span on screen.
const BURROW_TICKS: u32 = 50;
/// Ticks the clock runs after the Move command before the moving shot: long enough to lay
/// several trails (one every 0.2 s), short enough to stay near the spot.
const MOVE_TICKS: u32 = 20;
/// World units from the spot to the Move command's target.
const MOVE_DISTANCE: f32 = 5.0;
/// Distances from the camera's target, in world units, at which the spot is sought.
const SPOT_DISTANCES: [f32; 5] = [5.0, 6.0, 7.0, 8.0, 4.0];
/// Clearance around the spot, in world units, from any unit, structure or resource node.
const SPOT_CLEARANCE: f32 = 3.5;
/// The patch is the square around the projected sphere, this many radii from its centre: wide
/// enough for the mound round a burrowed body.
const PATCH_RADII: f32 = 2.0;

/// A pixel counts as changed when one of its channels moves by more than this, in levels of 255
/// (`concealment_gpu_tests.rs`' measure).
const CHANGE_LEVEL: u8 = 12;
/// Share of the patch the burrow must change against the standing unit, and the walk against the
/// burrowed one: the burrow looks and the body's move are plainly on screen.
const CHANGE_SHARE: f64 = 0.1;

/// The three shots, in order.
const SHOTS: [&str; 3] = ["standing", "burrowed", "moving"];

/// What the child published for one shot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ShotFacts {
    /// The unit's published concealment.
    concealment: Option<Concealment>,
    /// The published speed, world units per tick.
    speed: f32,
    /// Whether the simulation holds the unit in its burrowed mode, its channel ended.
    burrowed: bool,
    /// Trails of the stance laid since the runtime was made.
    trails: u32,
}

/// What the child saw.
#[derive(Debug, Default, Serialize, Deserialize)]
struct MoverReport {
    /// The patch round the spot in physical window pixels: `[left, top, right, bottom]`, right and
    /// bottom exclusive.
    patch: [u32; 4],
    /// One entry per shot.
    shots: Vec<ShotFacts>,
}

#[test]
fn a_burrowed_mover_digs_in_stands_and_trails_on_screen() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("burrowed mover");

    let report: MoverReport = ron::from_str(&std::fs::read_to_string(
        directory.path().join(REPORT_FILE),
    )?)?;
    let [standing, burrowed, moving] = report.shots.as_slice() else {
        panic!("three shots: {report:?}");
    };
    assert_eq!(standing.concealment, Some(Concealment::None), "{report:?}");
    assert!(!standing.burrowed && standing.trails == 0, "{report:?}");
    assert_eq!(
        burrowed.concealment,
        Some(Concealment::Burrowed),
        "{report:?}"
    );
    assert!(
        burrowed.burrowed,
        "the Burrow command burrowed it: {report:?}"
    );
    assert!(burrowed.speed < 1e-4, "it stands still: {report:?}");
    assert_eq!(burrowed.trails, 0, "no trail while it stands: {report:?}");
    assert_eq!(
        moving.concealment,
        Some(Concealment::Burrowed),
        "{report:?}"
    );
    assert!(moving.burrowed, "it moves burrowed: {report:?}");
    assert!(moving.speed > 0.01, "it moves: {report:?}");
    assert!(
        moving.trails >= 2,
        "it lays its trail while it moves: {report:?}"
    );

    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let images = [shot(SHOTS[0])?, shot(SHOTS[1])?, shot(SHOTS[2])?];
    let pixels = patch_pixels(report.patch, &images[0]);
    assert!(pixels > 100, "the patch is on screen: {report:?}");
    let dug = changed(&images[0], &images[1], report.patch);
    let walked = changed(&images[1], &images[2], report.patch);
    eprintln!(
        "driver {}: patch {:?} of {pixels} pixels; standing vs burrowed {dug} changed, \
         burrowed vs moving {walked} changed; trails {}",
        gpu_run::selected_driver().driver,
        report.patch,
        moving.trails
    );
    assert!(
        dug as f64 >= CHANGE_SHARE * pixels as f64,
        "the burrow changed only {dug} of {pixels} pixels"
    );
    assert!(
        walked as f64 >= CHANGE_SHARE * pixels as f64,
        "the walk underground changed only {walked} of {pixels} pixels"
    );
    if let Some(target) = std::env::var_os(EVIDENCE_VAR) {
        let target = PathBuf::from(target);
        std::fs::create_dir_all(&target)?;
        let driver = gpu_run::selected_driver().driver;
        for name in SHOTS {
            std::fs::copy(
                directory.path().join(format!("{name}.png")),
                target.join(format!("{driver}_burrow_mover_{name}.png")),
            )?;
        }
        std::fs::copy(
            directory.path().join(REPORT_FILE),
            target.join(format!("{driver}_burrow_mover_report.ron")),
        )?;
    }
    Ok(())
}

/// Pixels of `patch` inside `image`.
fn patch_pixels(patch: [u32; 4], image: &image::RgbImage) -> usize {
    let [left, top, right, bottom] = clamp_patch(patch, image);
    ((right - left) * (bottom - top)) as usize
}

/// `patch` cut to the image's bounds.
fn clamp_patch(patch: [u32; 4], image: &image::RgbImage) -> [u32; 4] {
    let [left, top, right, bottom] = patch;
    [
        left.min(image.width()),
        top.min(image.height()),
        right.min(image.width()),
        bottom.min(image.height()),
    ]
}

/// Pixels of `patch` with a channel changed by more than [`CHANGE_LEVEL`] between `a` and `b`.
fn changed(a: &image::RgbImage, b: &image::RgbImage, patch: [u32; 4]) -> usize {
    let [left, top, right, bottom] = clamp_patch(patch, a);
    (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            (0..3).any(|c| p[c].abs_diff(q[c]) > CHANGE_LEVEL)
        })
        .count()
}

// ---------------------------------------------------------------------------------------------
// The child
// ---------------------------------------------------------------------------------------------

/// What the child is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    /// The battle has not committed or published its second tick.
    #[default]
    Boot,
    /// The camera's look height has held at `height` for `still` frames.
    Booting { still: u32, height: f32 },
    /// The world was changed for shot `shot` while tick `since` was published; the clock runs
    /// until tick `until` is.
    Publishing { shot: usize, until: u32 },
    /// The change is published and the clock stopped; `frames` have been rendered since.
    Settling { shot: usize, frames: u32 },
    /// Shot `shot` was requested and is being written.
    Capturing { shot: usize },
    /// Every shot is written.
    Done,
}

/// The child's staging.
#[derive(Resource, Default)]
struct Staging {
    directory: PathBuf,
    phase: Phase,
    /// Map position of the spot the unit stands on, in world units.
    spot: Vec2,
    /// Where the Move command sends it, in world units.
    target: Vec2,
    /// The unit, its type and the index of its burrowed mode, once spawned.
    unit: Option<(EntityId, UnitTypeId, u8)>,
    /// The name of that mode.
    mode: String,
    report: MoverReport,
}

/// The latest tick the session published, or 0 before the first.
fn published_tick(session: &BattleSession) -> u32 {
    session.published().map_or(0, |published| published.tick)
}

/// The index of `arch`'s burrowed mode whose stance may move at an authored speed of zero (rule
/// M of plan `2026-12-08-zerg-burrow` D-5), and the name of the ability that switches into it.
fn research_mover_mode(arch: &UnitArchetype) -> Option<(u8, String)> {
    arch.abilities.iter().find_map(|ability| {
        let mode = mode_of_ability(arch, ability)?;
        let index = arch.modes.iter().position(|spec| {
            spec.mode_name == mode
                && spec.burrowed
                && !spec.is_immobile
                && spec
                    .locomotion
                    .is_some_and(|locomotion| locomotion.max_speed == SimScalar::ZERO)
        })?;
        Some((u8::try_from(index).ok()?, mode.to_owned()))
    })
}

/// A presentable unit type of `world` with a [`research_mover_mode`], that mode's index and
/// name.
fn mover_type(world: &SimWorld) -> (UnitTypeId, u8, String) {
    world
        .catalog
        .archetypes()
        .find_map(|arch| {
            let (index, mode) = research_mover_mode(arch)?;
            presentable(&assets(), &arch.slug).then_some((arch.unit_type_id, index, mode))
        })
        .expect("the shipped catalog has a presentable unit whose burrow moves by research")
}

/// Researches for the viewer every upgrade with an effect `wanted` accepts for `slug`.
fn research_where(world: &mut SimWorld, slug: &str, wanted: impl Fn(&UpgradeEffect, &str) -> bool) {
    let upgrades: Vec<String> = world
        .upgrade_catalog
        .upgrades()
        .filter(|upgrade| upgrade.effects.iter().any(|effect| wanted(effect, slug)))
        .map(|upgrade| upgrade.slug.clone())
        .collect();
    assert!(!upgrades.is_empty(), "{slug}: a research to make");
    for upgrade in upgrades {
        world
            .research_upgrade(VIEWER, &upgrade)
            .expect("the shipped research completes");
    }
}

/// Whether the 3 by 3 cells around `point` are open, walkable ground.
fn open(world: &SimWorld, point: Vec2) -> bool {
    let map = &world.map;
    (-1..=1).all(|x: i32| {
        (-1..=1).all(|y: i32| {
            let probe = point + Vec2::new(x as f32, y as f32);
            map.world_to_cell(sim_position(probe))
                .ok()
                .and_then(|(cx, cy)| map.cell(cx, cy).ok())
                .is_some_and(|cell| {
                    cell.flags.contains(CellFlags::GROUND_PATHABLE)
                        && !cell.flags.intersects(
                            CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF,
                        )
                })
        })
    })
}

/// Open ground in the viewer's sight near `around`, clear of every unit and node, and an open
/// point [`MOVE_DISTANCE`] from it in sight too: the spot and the Move command's target.
fn find_spot(world: &SimWorld, fog: &BattleFog, around: Vec2) -> (Vec2, Vec2) {
    let clear = |point: Vec2| {
        let units = world.entities.values().all(|unit| {
            let at = Vec2::new(unit.position.x.to_f32(), unit.position.y.to_f32());
            at.distance(point) > SPOT_CLEARANCE
        });
        let nodes = world.map.resources().iter().all(|node| {
            let at = Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32());
            at.distance(point) > SPOT_CLEARANCE
        });
        units && nodes
    };
    let ground = |point: Vec2| open(world, point) && clear(point) && fog.sees(point.x, point.y);
    let directions = |step: i32| Vec2::from_angle(step as f32 * std::f32::consts::TAU / 16.0);
    SPOT_DISTANCES
        .iter()
        .flat_map(|distance| (0..16).map(move |step| around + directions(step) * *distance))
        .filter(|spot| ground(*spot))
        .find_map(|spot| {
            (0..16)
                .map(|step| spot + directions(step) * MOVE_DISTANCE)
                .find(|target| ground(*target))
                .map(|target| (spot, target))
        })
        .expect("the start area has open ground in sight")
}

/// Holds the viewer's own mobile units, so no worker walks through the patch between shots.
fn hold_own_units(session: &mut BattleSession) {
    let world = session.world().expect("a ready session has a world");
    let own: Vec<EntityId> = world
        .entities
        .values()
        .filter(|unit| unit.owner == VIEWER && !unit.is_immobile)
        .map(|unit| unit.id)
        .collect();
    let (world, queue) = session.world_and_commands();
    queue
        .submit_selection(
            world.expect("a ready session has a world"),
            VIEWER,
            &own,
            UnitOrder::HoldPosition,
            false,
        )
        .expect("the client admits Hold Position for the viewer's own units");
}

/// Makes the change shot `shot` shows, through real commands where the player has one: the unit
/// standing with its Burrow researched; its Burrow; its motion researched and a Move. Returns
/// the ticks the clock runs before the shot.
fn change_world(staging: &mut Staging, session: &mut BattleSession, shot: usize) -> u32 {
    match shot {
        0 => {
            hold_own_units(session);
            let world = session.world_mut().expect("a ready session has a world");
            let (unit_type, mode, name) = mover_type(world);
            let slug = world.catalog.get(unit_type).expect("found").slug.clone();
            research_where(
                world,
                &slug,
                |effect, slug| matches!(effect, UpgradeEffect::UnlockAbility { target_slug, .. } if target_slug == slug),
            );
            let id = world
                .spawn_unit(unit_type, VIEWER, sim_position(staging.spot))
                .expect("open ground");
            staging.unit = Some((id, unit_type, mode));
            staging.mode = name;
            1
        }
        1 => {
            let (id, _, _) = staging.unit.expect("the first shot spawned the unit");
            let (world, queue) = session.world_and_commands();
            queue
                .submit_mode_switch(
                    world.expect("a ready session has a world"),
                    VIEWER,
                    &[id],
                    &staging.mode,
                    (ModeDirection::Enter, None),
                    false,
                )
                .expect("the researched Burrow is admitted");
            BURROW_TICKS
        }
        _ => {
            let (id, unit_type, _) = staging.unit.expect("the first shot spawned the unit");
            let world = session.world_mut().expect("a ready session has a world");
            let slug = world.catalog.get(unit_type).expect("found").slug.clone();
            research_where(
                world,
                &slug,
                |effect, slug| matches!(effect, UpgradeEffect::ModifyModeMotion { target_slug, .. } if target_slug == slug),
            );
            let (world, queue) = session.world_and_commands();
            queue
                .submit_selection(
                    world.expect("a ready session has a world"),
                    VIEWER,
                    &[id],
                    UnitOrder::Move {
                        target: sim_position(staging.target),
                    },
                    false,
                )
                .expect("the researched burrowed stance takes a Move");
            MOVE_TICKS
        }
    }
}

/// Records what shot `shot` published for the unit; the first shot also fixes the patch.
fn record_unit(
    staging: &mut Staging,
    session: &BattleSession,
    effects: (Option<&UnitEffectTables>, Option<&EffectRuntime>),
    bubbles: &Query<'_, '_, (&BubbleInstance, &GlobalTransform), With<LiveBattleBubble>>,
    camera: (&Camera, &GlobalTransform),
) {
    let (id, unit_type, mode) = staging.unit.expect("the first shot spawned the unit");
    let (bubble, transform) = bubbles
        .iter()
        .find(|(bubble, _)| bubble.0.entity_id == id)
        .expect("the unit has a bubble");
    let world = session.world().expect("a ready session has a world");
    let unit = &world.entities[&id];
    let (tables, runtime) = effects;
    let trail = tables
        .expect("the client keeps its effect tables")
        .mode(unit_type, mode)
        .and_then(|looks| looks.moving)
        .expect("the stance names its trail");
    staging.report.shots.push(ShotFacts {
        concealment: Some(bubble.0.concealment),
        speed: bubble.0.velocity[0].hypot(bubble.0.velocity[1]),
        burrowed: unit.active_mode.is_some() && unit.channeling_remaining_ticks == 0,
        trails: runtime.map_or(0, |runtime| runtime.spawned_of(trail)),
    });
    if staging.report.shots.len() == 1 {
        staging.report.patch = patch(camera, transform.translation(), bubble.0.radius);
    }
}

/// The square of physical window pixels around a sphere at `centre` of `radius`, in Bevy world
/// space.
fn patch(camera: (&Camera, &GlobalTransform), centre: Vec3, radius: f32) -> [u32; 4] {
    let (camera, transform) = camera;
    let rectangle = camera
        .physical_viewport_rect()
        .expect("the camera renders through a viewport");
    let size = rectangle.size().as_vec2();
    let clip_from_world = camera.clip_from_view() * transform.compute_matrix().inverse();
    let to_window = |point: Vec3| {
        let ndc = clip_from_world.project_point3(point);
        rectangle.min.as_vec2() + Vec2::new(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * size
    };
    let middle = to_window(centre);
    let right = *transform.right();
    let reach = to_window(centre + right * radius * PATCH_RADII).distance(middle);
    let low = (middle - Vec2::splat(reach)).max(Vec2::ZERO);
    let high = middle + Vec2::splat(reach);
    [
        low.x as u32,
        low.y as u32,
        high.x.ceil() as u32,
        high.y.ceil() as u32,
    ]
}

/// Advances the staging by one frame: boot, then for each shot change the world, run the clock
/// for the shot's ticks, stop it, settle and capture.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_shots(
    mut commands: Commands<'_, '_>,
    mut staging: ResMut<'_, Staging>,
    mut session: ResMut<'_, BattleSession>,
    mut lab: ResMut<'_, LabState>,
    fog: Option<Res<'_, BattleFog>>,
    tables: Option<Res<'_, UnitEffectTables>>,
    runtime: Option<Res<'_, EffectRuntime>>,
    bubbles: Query<'_, '_, (&BubbleInstance, &GlobalTransform), With<LiveBattleBubble>>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform, &RtsCamera)>,
    readiness: Res<'_, shot_ready::ShotReadiness>,
) {
    let Some(fog) = fog else {
        panic!("the skirmish presents a player, so it keeps a fog");
    };
    if !session.is_ready() {
        return;
    }
    let Ok((camera, camera_transform, rts)) = cameras.get_single() else {
        return;
    };
    let tick = published_tick(&session);
    // A pipeline still compiling or a sprite still loading leaves draws out of the frame (B-262).
    let waiting = !shot_ready::ready(&readiness);
    staging.phase = match staging.phase {
        Phase::Boot if tick < 2 => Phase::Boot,
        Phase::Boot => Phase::Booting {
            still: 0,
            height: rts.look_at_y,
        },
        Phase::Booting { still, height } if still < STILL_CAMERA_FRAMES => Phase::Booting {
            still: if (rts.look_at_y - height).abs() < 1e-4 {
                still + 1
            } else {
                0
            },
            height: rts.look_at_y,
        },
        Phase::Booting { .. } => {
            let world = session.world().expect("a ready session has a world");
            (staging.spot, staging.target) = find_spot(world, &fog, rts.target);
            let ticks = change_world(&mut staging, &mut session, 0);
            lab.battle_paused = false;
            Phase::Publishing {
                shot: 0,
                until: tick + ticks,
            }
        }
        Phase::Publishing { shot, until } if tick < until => Phase::Publishing { shot, until },
        Phase::Publishing { shot, .. } => {
            lab.battle_paused = true;
            Phase::Settling { shot, frames: 0 }
        }
        Phase::Settling { shot, frames } if frames < SETTLE_FRAMES || waiting => Phase::Settling {
            shot,
            frames: if waiting { 0 } else { frames + 1 },
        },
        Phase::Settling { shot, .. } => {
            record_unit(
                &mut staging,
                &session,
                (tables.as_deref(), runtime.as_deref()),
                &bubbles,
                (camera, camera_transform),
            );
            capture(&mut commands, &staging.directory, shot);
            Phase::Capturing { shot }
        }
        Phase::Capturing { shot } => Phase::Capturing { shot },
        Phase::Done => Phase::Done,
    };
}

/// Requests shot `shot`; the observer writes it and moves the staging on.
fn capture(commands: &mut Commands<'_, '_>, directory: &Path, shot: usize) {
    let path = directory.join(format!("{}.png", SHOTS[shot]));
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>,
              mut staging: ResMut<'_, Staging>,
              mut session: ResMut<'_, BattleSession>,
              mut lab: ResMut<'_, LabState>,
              mut exit: EventWriter<'_, AppExit>| {
            trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8()
                .save(&path)
                .expect("a screenshot must be written");
            let next = shot + 1;
            if next == SHOTS.len() {
                let text = ron::to_string(&staging.report).expect("plain data");
                std::fs::write(staging.directory.join(REPORT_FILE), text)
                    .expect("the parent's directory is writable");
                staging.phase = Phase::Done;
                exit.send(AppExit::Success);
                return;
            }
            let tick = published_tick(&session);
            let ticks = change_world(&mut staging, &mut session, next);
            lab.battle_paused = false;
            staging.phase = Phase::Publishing {
                shot: next,
                until: tick + ticks,
            };
        },
    );
}

/// The child of [`a_burrowed_mover_digs_in_stands_and_trails_on_screen`].
#[test]
#[ignore = "launched by the test above on a virtual display"]
fn burrow_mover_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::Skirmish,
        Some(CHILD_FRAME_LIMIT),
        SKIRMISH_SCENARIO.as_ref(),
    )
    .expect("the shipped assets must start the client");
    shot_ready::install(&mut app);
    app.insert_resource(Staging {
        directory: Path::new(&directory).to_path_buf(),
        ..Staging::default()
    })
    .add_systems(Update, stage_shots.in_set(BattleSet::Present));
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}
