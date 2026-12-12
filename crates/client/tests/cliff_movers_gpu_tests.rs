//! GPU captures of a cliff walker gliding down a cliff and a cliff jumper in flight, in the
//! production client (plan `2026-12-10-cliff-walkers-and-jumpers` P-15, D-9).
//!
//! # Responsibility
//! When `SPACE_SCUFFLE_CLIFF_MOVERS_OUT` names a directory, the ignored parent
//! [`cliff_movers_captures`] runs two offscreen GPU children through `support/gpu_run.rs`, one
//! per capture (charter §7: the harness takes the GPU lock for each child alone). Each boots the
//! production client on the shipped battle (`support/gpu_battle.rs`), clears the mobile units,
//! finds a straight one-level cliff edge on the map with open ground on both sides, and stages
//! one scene there, captured into `<directory>/<driver>/`:
//! - `walker_glide`: a walker ordered from the high side straight down across the edge; on the
//!   first presented tick after its centre has crossed, the child checks the record is drawn
//!   above its new, lower ground and below the high side (the glide, D-9) and captures it;
//! - `jumper_flight`: the shipped jumper ordered from the low side straight up across the edge;
//!   once the presented record is in flight at least two fifths of the way, the child checks it
//!   plays its Walk clip and is drawn above the higher side (the arc, D-9) and captures it.
//!
//! Without the variable the parent does nothing, and both tests are ignored, so the gate runs
//! nothing here. The arc and the glide themselves are unit-tested
//! (`sim_core::world::snapshot`, `client::raised::cliff_glide`) and the published arc over a
//! real jump is `sim_core/tests/cliff_traversal_tests.rs`.
//!
//! # How it fits
//! The shipped walker has no media yet, and the client refuses to present a unit without media.
//! As `battle_harness::burrower` does for the burrower, the walker scene therefore gives a
//! presentable mobile ground archetype the walker's capability by data (`cliff_traversal` with
//! the shipped walker's step and no jump), in the test world's catalog only; no file changes and
//! no unit is named (C5). The jumper is the shipped jumper, unchanged, played with its own
//! existing Walk clip (Q0209 default: no new clip).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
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
#[path = "support/gpu_battle.rs"]
mod gpu_battle;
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
#[path = "support/unit_cycling.rs"]
mod unit_cycling;

use std::path::Path;

use battle_harness::{sim_position, Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::battle_pipeline::session::BattleSession;
use client::runtime_battle::DEFAULT_BATTLE_SCENARIO;
use sim_core::SimWorld;
use sim_map::{CellFlags, TerrainClass};
use sim_types::{
    AnimState, AttributeFlags, CliffJumpPhaseView, CliffTraversalSpec, EntityId, MoverType,
    ShapeKind, SimScalar, UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the captures go to; the parent does nothing
/// without it.
const CAPTURE_VAR: &str = "SPACE_SCUFFLE_CLIFF_MOVERS_OUT";

/// Environment variable carrying the child's output directory.
const CAPTURE_CHILD_VAR: &str = "SPACE_SCUFFLE_CLIFF_MOVERS_CHILD_OUT";

/// Environment variable naming the scene a child stages: [`WALKER_SCENE`] or [`JUMPER_SCENE`].
const SCENE_VAR: &str = "SPACE_SCUFFLE_CLIFF_MOVERS_SCENE";

/// The walker's scene and capture name.
const WALKER_SCENE: &str = "walker_glide";

/// The jumper's scene and capture name.
const JUMPER_SCENE: &str = "jumper_flight";

/// The child.
const CAPTURE_CHILD: &str = "cliff_movers_capture_child";

/// Capture size.
const CAPTURE_SIZE: UVec2 = UVec2::new(1280, 720);

/// Camera distance, world units: both sides of the edge and the mover in one view.
const CAMERA_DISTANCE: f32 = 10.0;

/// Frames for the camera's look height to ease after it moves.
const SETTLE_FRAMES: usize = 40;

/// Cells of open ground the scene needs on each side of the edge, along the crossing.
const SIDE_CELLS: i64 = 4;

/// Cells of open ground the scene needs beside the crossing line, on each side of it.
const LANE_CELLS: i64 = 2;

/// How far from the edge, world units, a mover starts and is sent to.
const START_OFFSET: f32 = 3.0;

/// Ticks a mover may take to reach the moment its scene captures.
const MAX_TICKS: u32 = 400;

/// The share of the flight the jumper must have flown before its capture.
const FLIGHT_SHARE: f32 = 0.4;

/// A straight one-level cliff edge with open ground on both sides: the centre of the high cell
/// and of the low cell it borders, world units.
#[derive(Clone, Copy, Debug)]
struct Edge {
    high: Vec2,
    low: Vec2,
}

impl Edge {
    /// The unit direction from the high side to the low side.
    fn down(self) -> Vec2 {
        (self.low - self.high).normalize()
    }

    /// The point on the edge between the two cells.
    fn middle(self) -> Vec2 {
        (self.high + self.low) * 0.5
    }
}

/// Whether the cell `(x, y)` is open, walkable, flat ground of `level` with no structure, node
/// or unit on it.
fn open_cell(world: &SimWorld, x: i64, y: i64, level: u8) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
        return false;
    };
    let Ok(cell) = world.map.cell(x, y) else {
        return false;
    };
    let centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    cell.cliff_level.0 == level
        && cell.flags.contains(CellFlags::GROUND_PATHABLE)
        && !cell.flags.intersects(
            CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF | CellFlags::RAMP,
        )
        && world
            .map
            .resources()
            .iter()
            .all(|node| Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32()).distance(centre) > 3.0)
        && world.entities.values().all(|unit| {
            Vec2::new(unit.position.x.to_f32(), unit.position.y.to_f32()).distance(centre) > 3.0
        })
}

/// Whether stepping from cell `a` to cell `b` is joined under `class`.
fn joined(world: &SimWorld, class: TerrainClass, a: (i64, i64), b: (i64, i64)) -> bool {
    let cell = |(x, y): (i64, i64)| Some((u32::try_from(x).ok()?, u32::try_from(y).ok()?));
    match (cell(a), cell(b)) {
        (Some(a), Some(b)) => world.map.terrain_step_is_connected_in(class, a, b),
        _ => false,
    }
}

/// The scene's edge: the first cardinal edge, nearest `around`, between a high and a low flat
/// cell one level apart that a one-level walker crosses and a ground unit does not, with
/// [`SIDE_CELLS`] of open ground of each level on its side along the crossing and
/// [`LANE_CELLS`] of it on both sides of the crossing line.
fn find_edge(world: &SimWorld, around: Vec2) -> Edge {
    let width = i64::from(world.map.width());
    let height = i64::from(world.map.height());
    let walker = TerrainClass::with_step(1);
    let mut best: Option<(f32, Edge)> = None;
    for y in 0..height {
        for x in 0..width {
            for (dx, dy) in [(1_i64, 0_i64), (-1, 0), (0, 1), (0, -1)] {
                let high = (x, y);
                let low = (x + dx, y + dy);
                let Some(level) = world
                    .map
                    .cell(x as u32, y as u32)
                    .ok()
                    .map(|cell| cell.cliff_level.0)
                else {
                    continue;
                };
                if level == 0
                    || !joined(world, walker, high, low)
                    || joined(world, TerrainClass::GROUND, high, low)
                {
                    continue;
                }
                let (side_x, side_y) = (-dy, dx);
                let lane_open = |from: (i64, i64), sign: i64, level: u8| {
                    (0..SIDE_CELLS).all(|along| {
                        (-LANE_CELLS..=LANE_CELLS).all(|across| {
                            let cx = from.0 + sign * dx * along + side_x * across;
                            let cy = from.1 + sign * dy * along + side_y * across;
                            open_cell(world, cx, cy, level)
                        })
                    })
                };
                if !lane_open(high, -1, level) || !lane_open(low, 1, level - 1) {
                    continue;
                }
                let edge = Edge {
                    high: Vec2::new(high.0 as f32 + 0.5, high.1 as f32 + 0.5),
                    low: Vec2::new(low.0 as f32 + 0.5, low.1 as f32 + 0.5),
                };
                let distance = edge.middle().distance(around);
                if best.is_none_or(|(nearest, _)| distance < nearest) {
                    best = Some((distance, edge));
                }
            }
        }
    }
    best.map(|(_, edge)| edge)
        .expect("the shipped battle map has a straight one-level cliff with open ground round it")
}

/// The walker scene's unit type: the shipped walker when it is presentable, else a presentable
/// mobile ground archetype given the shipped walker's capability by data, in this world's
/// catalog only.
fn walker_type(world: &mut SimWorld) -> UnitTypeId {
    let assets = battle_harness::assets();
    let shipped: CliffTraversalSpec = world
        .catalog
        .archetypes()
        .find_map(|arch| {
            arch.capabilities
                .cliff_traversal
                .filter(|spec| !spec.is_jumper())
        })
        .expect("the shipped catalog has a cliff walker");
    if let Some(arch) = world.catalog.archetypes().find(|arch| {
        arch.capabilities
            .cliff_traversal
            .is_some_and(|spec| !spec.is_jumper())
            && battle_harness::presentable(&assets, &arch.slug)
    }) {
        return arch.unit_type_id;
    }
    let id = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.default_locomotion.mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.modes.is_empty()
                && arch.capabilities.cliff_traversal.is_none()
                && !arch.attributes.intersects(AttributeFlags::HEROIC)
                && battle_harness::presentable(&assets, &arch.slug)
        })
        .map(|arch| arch.unit_type_id)
        .next()
        .expect("the catalog ships a presentable ground unit");
    let archetype = world
        .catalog
        .get_mut(id)
        .expect("invariant: the type was just found in this catalog");
    archetype.capabilities.cliff_traversal = Some(shipped);
    id
}

/// The shipped jumper, which must be presentable.
fn jumper_type(world: &SimWorld) -> UnitTypeId {
    let assets = battle_harness::assets();
    let arch = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities
                .cliff_traversal
                .is_some_and(|spec| spec.is_jumper())
        })
        .expect("the shipped catalog has a cliff jumper");
    assert!(
        battle_harness::presentable(&assets, &arch.slug),
        "the shipped jumper has media"
    );
    arch.unit_type_id
}

/// Spawns a unit of `kind` for the viewer at `from` and orders it straight to `to`.
fn send(world: &mut SimWorld, kind: UnitTypeId, from: Vec2, to: Vec2) -> EntityId {
    let id = world
        .spawn_unit(kind, LOCAL_PLAYER, sim_position(from))
        .expect("open ground");
    world
        .entities
        .get_mut(&id)
        .expect("just spawned")
        .issue_order(
            UnitOrder::Move {
                target: sim_position(to),
            },
            false,
        )
        .expect("move admitted");
    id
}

/// Points the camera at `target` and lets it settle, with the battle paused.
fn aim(harness: &mut Harness, target: Vec2) {
    {
        let world = harness.app.world_mut();
        let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
        camera.target = target;
        camera.distance = CAMERA_DISTANCE;
    }
    harness.step(SETTLE_FRAMES);
}

/// The presented record of `id`.
fn presented(harness: &Harness, id: EntityId) -> sim_types::BubbleRenderInstance {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .frames
        .presented()
        .bubbles
        .iter()
        .find(|bubble| bubble.entity_id == id)
        .cloned()
        .expect("the record is presented")
}

/// The terrain height of the cell centre `point`, world units.
fn terrain(harness: &Harness, point: Vec2) -> f32 {
    harness.world().map.terrain_altitude_at(sim_position(point))
}

/// The walker scene: a walker sent down across `edge`, captured on its first presented tick
/// below the edge, gliding.
fn walker_glide(harness: &mut Harness, edge: Edge, directory: &Path) {
    let kind = walker_type(harness.world_mut());
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSession>()
        .refresh_glide_walkers();
    let from = edge.middle() - edge.down() * START_OFFSET;
    let to = edge.middle() + edge.down() * START_OFFSET;
    let id = send(harness.world_mut(), kind, from, to);
    aim(harness, edge.middle());
    let (high, low) = (terrain(harness, edge.high), terrain(harness, edge.low));
    assert!(high > low, "premise: the edge drops from {high} to {low}");
    for _ in 0..MAX_TICKS {
        gpu_battle::run_ticks(harness, 1);
        let record = presented(harness, id);
        if record.ground_z > low + 1e-3 {
            continue;
        }
        let drawn = record.world_pos[2];
        assert!(
            drawn > low + 1e-3 && drawn < high,
            "the walker glides down: drawn {drawn} between {low} and {high}"
        );
        assert_eq!(record.cliff_jump, None, "a walker does not jump");
        harness.step(SETTLE_FRAMES / 4);
        gpu_battle::capture(harness, directory, WALKER_SCENE);
        return;
    }
    panic!("the walker never crossed the edge");
}

/// The jumper scene: the shipped jumper sent up across `edge`, captured in flight.
fn jumper_flight(harness: &mut Harness, edge: Edge, directory: &Path) {
    let kind = jumper_type(harness.world());
    let from = edge.middle() + edge.down() * START_OFFSET;
    let to = edge.middle() - edge.down() * START_OFFSET;
    let id = send(harness.world_mut(), kind, from, to);
    aim(harness, edge.middle());
    let high = terrain(harness, edge.high);
    for _ in 0..MAX_TICKS {
        gpu_battle::run_ticks(harness, 1);
        let record = presented(harness, id);
        let Some(view) = record.cliff_jump else {
            continue;
        };
        if view.phase != CliffJumpPhaseView::Flight || view.progress < FLIGHT_SHARE {
            continue;
        }
        assert_eq!(record.anim_state, AnimState::Walk, "it plays its Walk clip");
        assert!(
            record.world_pos[2] > high,
            "the jumper flies above the high side: {} over {high}",
            record.world_pos[2]
        );
        assert!(
            record.ground_z < record.world_pos[2],
            "its shadow stays down"
        );
        gpu_battle::capture(harness, directory, JUMPER_SCENE);
        return;
    }
    panic!("the jumper never flew across the edge");
}

/// The child: the scene [`SCENE_VAR`] names, on the cliff edge nearest the start.
fn run_capture_child() {
    let Some(directory) = std::env::var_os(CAPTURE_CHILD_VAR).map(std::path::PathBuf::from) else {
        println!("{CAPTURE_CHILD_VAR} is not set: this child runs only under its parent");
        return;
    };
    let scene = std::env::var(SCENE_VAR).expect("the parent names the scene");
    let mut harness = gpu_battle::boot_on_gpu(DEFAULT_BATTLE_SCENARIO, CAPTURE_SIZE);
    gpu_battle::ready(&mut harness);
    unit_cycling::kill_mobile_units(harness.world_mut());
    gpu_battle::run_ticks(&mut harness, 2);
    let around = {
        let world = harness.app.world_mut();
        world.query::<&client::RtsCamera>().single(world).target
    };
    let edge = find_edge(harness.world(), around);
    match scene.as_str() {
        WALKER_SCENE => walker_glide(&mut harness, edge, &directory),
        JUMPER_SCENE => jumper_flight(&mut harness, edge, &directory),
        other => panic!("unknown scene {other}"),
    }
}

#[test]
#[ignore = "a GPU child of cliff_movers_captures"]
fn cliff_movers_capture_child() {
    run_capture_child();
}

/// The WP4 captures (plan P-15): set [`CAPTURE_VAR`] to a directory and run this ignored test;
/// the captures land in `<directory>/<driver>/`, one GPU child (and one lock) per capture.
#[test]
#[ignore = "captures only: run with SPACE_SCUFFLE_CLIFF_MOVERS_OUT set"]
fn cliff_movers_captures() -> TestResult {
    let Some(out) = std::env::var_os(CAPTURE_VAR).map(std::path::PathBuf::from) else {
        println!("{CAPTURE_VAR} is not set: nothing to capture");
        return Ok(());
    };
    for scene in [WALKER_SCENE, JUMPER_SCENE] {
        let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
        command.args(["--ignored", "--exact", "--nocapture", CAPTURE_CHILD]);
        let driver = command.driver().map_or("unknown", gpu_run::GpuDriver::name);
        let directory = out.join(driver);
        std::fs::create_dir_all(&directory)?;
        command.env(CAPTURE_CHILD_VAR, &directory);
        command.env(SCENE_VAR, scene);
        command.assert_passes_validation(CAPTURE_CHILD);
    }
    Ok(())
}
