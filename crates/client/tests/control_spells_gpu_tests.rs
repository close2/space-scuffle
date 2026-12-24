//! GPU captures of Graviton Beam's lift, Neural Parasite's control and Microbial Shroud's cloud in
//! the production client (plan `2026-12-08-control-spells` §7 "Client (WP5)", D-11).
//!
//! # Responsibility
//! When `SPACE_SCUFFLE_CONTROL_SPELLS_OUT` names a directory, the ignored parent
//! [`control_spells_captures`] runs one offscreen GPU child through `support/gpu_run.rs` (charter
//! §7; the harness takes the GPU lock for the child alone) that boots the production client on
//! the shipped battle (`support/gpu_battle.rs`), clears the mobile units and stages three scenes on
//! open ground, capturing each into `<directory>/<driver>/`:
//! - `lifted`: a caster holds an enemy unit with Graviton Beam; once the rise has run the child
//!   checks the presented record is drawn the status's lift height above its ground (its shadow
//!   on `ground_z`) and captures the raised unit, its look and the beam;
//! - `controlled`: a caster takes an enemy unit with Neural Parasite; once the tentacle has
//!   landed the child checks the presented record is the viewer's with the `controlled` flag and
//!   captures it in the viewer's colour, its look and the tentacle;
//! - `shroud`: a caster opens Microbial Shroud over a unit of each side; the child checks the
//!   cloud is presented as an area and captures it.
//!
//! Without the variable the parent does nothing, and both tests are ignored, so the gate runs
//! nothing here. The assertions on what the simulation publishes are
//! `sim_core/tests/control_spells_snapshot_tests.rs`; the lift's ease is unit-tested in
//! `client::raised::status_lift`.
//!
//! # How it fits
//! The shipped casters have no media, so, as `area_link_gpu_tests.rs` does, a presentable ground
//! unit type gets copies of the abilities whose looks the shipped blocks name among
//! [`STAGED_LOOKS`], in the test world's catalog only; the casters and their targets are found by
//! catalog properties and media, never by name (C5).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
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
use client::effects::catalog::{EffectCatalog, UnitEffectTables};
use client::runtime_battle::DEFAULT_BATTLE_SCENARIO;
use sim_core::SimWorld;
use sim_map::CellFlags;
use sim_types::{
    AbilityTargetKind, AttributeFlags, EntityId, MoverType, PlayerId, ShapeKind, SimScalar,
    UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the captures go to; the parent does nothing
/// without it.
const CAPTURE_VAR: &str = "SPACE_SCUFFLE_CONTROL_SPELLS_OUT";

/// Environment variable carrying the child's output directory.
const CAPTURE_CHILD_VAR: &str = "SPACE_SCUFFLE_CONTROL_SPELLS_CHILD_OUT";

/// The child.
const CAPTURE_CHILD: &str = "control_spells_capture_child";

/// Capture size.
const CAPTURE_SIZE: UVec2 = UVec2::new(1280, 720);

/// The enemy.
const ENEMY: PlayerId = PlayerId(1);

/// The looks of plan `2026-12-08-control-spells` D-11 whose abilities are staged: the lift's
/// beam, the tentacle and the cloud.
const STAGED_LOOKS: [&str; 3] = ["graviton_beam", "neural_tentacle", "microbial_shroud"];

/// Camera distance, world units: the caster, its target and the look in one view.
const CAMERA_DISTANCE: f32 = 11.0;

/// Frames for the camera's look height to ease after it moves.
const SETTLE_FRAMES: usize = 40;

/// Ticks run after a cast before its capture: the lift's rise (18 ticks), the tentacle's flight
/// and the cloud's coming in, with room to spare.
const CAST_TICKS: u32 = 40;

/// Centre-to-centre distance of a caster and its target, world units: inside Graviton Beam's
/// range of 4 and Neural Parasite's of 8, edge to edge.
const TARGET_DISTANCE: f32 = 3.2;

/// Half side of the open ground a scene needs, world units.
const SCENE_REACH: f32 = 5.0;

/// Distance between two scenes, world units, so a look of one stays out of the next.
const SCENE_SPACING: f32 = 14.0;

/// Tolerance on the lifted record's height above its ground, world units.
const HEIGHT_TOLERANCE: f32 = 1e-3;

/// A presentable ground unit type that is a valid target of every staged ability: not massive,
/// not heroic. Returns it with copies of the staged abilities and their looks, a deep energy
/// pool and no weapon, and each copied ability's `(look, index, target kind)`.
fn caster_type(world: &mut SimWorld) -> (UnitTypeId, Vec<(String, u8, AbilityTargetKind)>) {
    let mut copied: Vec<(sim_types::AbilitySpec, String)> = Vec::new();
    for arch in world.catalog.archetypes() {
        for (name, look) in &arch.effects.abilities {
            // Several types can carry one ability (a unit and its other forms): one copy a look.
            if !STAGED_LOOKS.contains(&look.as_str())
                || copied.iter().any(|(_, staged)| staged == look)
            {
                continue;
            }
            if let Some(spec) = arch.abilities.iter().find(|spec| spec.name == *name) {
                copied.push((spec.clone(), look.clone()));
            }
        }
    }
    assert_eq!(
        copied.len(),
        STAGED_LOOKS.len(),
        "a shipped block names each staged look: {copied:?}"
    );
    let assets = battle_harness::assets();
    let id = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.default_locomotion.mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.modes.is_empty()
                && arch.abilities.is_empty()
                && !arch
                    .attributes
                    .intersects(AttributeFlags::MASSIVE | AttributeFlags::HEROIC)
                && battle_harness::presentable(&assets, &arch.slug)
        })
        .map(|arch| arch.unit_type_id)
        .next()
        .expect("the catalog ships a presentable ground unit");
    let archetype = world
        .catalog
        .get_mut(id)
        .expect("invariant: the type was just found in this catalog");
    archetype.max_energy = SimScalar::from_num(1000);
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    let mut abilities = Vec::new();
    for (spec, look) in copied {
        let index = u8::try_from(archetype.abilities.len()).expect("a few abilities");
        abilities.push((look.clone(), index, spec.target_kind));
        archetype.effects.abilities.insert(spec.name.clone(), look);
        archetype.abilities.push(spec);
    }
    (id, abilities)
}

/// The index of the copied ability whose look is `look`.
fn ability(abilities: &[(String, u8, AbilityTargetKind)], look: &str) -> u8 {
    abilities
        .iter()
        .find(|(name, ..)| name == look)
        .map(|(_, index, _)| *index)
        .expect("the look's ability was copied")
}

/// Rebuilds the client's effect tables from the session's catalog, which the staging edited.
fn rebuild_tables(harness: &mut Harness) {
    let world = harness.app.world_mut();
    let units = world
        .resource::<BattleSession>()
        .world()
        .map(|sim| sim.catalog.clone())
        .expect("a ready battle has a world");
    let effects = world
        .get_resource::<EffectCatalog>()
        .cloned()
        .expect("the vocabulary is loaded with the battle");
    let tables = UnitEffectTables::build(&units, &effects).expect("the shipped blocks resolve");
    world.insert_resource(tables);
}

/// Whether the square of half side [`SCENE_REACH`] round `point` is open, walkable ground on the
/// map, with no unit, structure or node on it.
fn open(world: &SimWorld, point: Vec2) -> bool {
    let map = &world.map;
    let reach = SCENE_REACH as i32;
    let ground = (-reach..=reach).all(|x| {
        (-reach..=reach).all(|y| {
            map.world_to_cell(sim_position(point + Vec2::new(x as f32, y as f32)))
                .ok()
                .and_then(|(cx, cy)| map.cell(cx, cy).ok())
                .is_some_and(|cell| {
                    cell.flags.contains(CellFlags::GROUND_PATHABLE)
                        && !cell.flags.intersects(
                            CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF,
                        )
                })
        })
    });
    let reach = SCENE_REACH * std::f32::consts::SQRT_2;
    let units = world.entities.values().all(|unit| {
        Vec2::new(unit.position.x.to_f32(), unit.position.y.to_f32()).distance(point) > reach
    });
    let nodes =
        world.map.resources().iter().all(|node| {
            Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32()).distance(point) > reach
        });
    ground && units && nodes
}

/// Three scene centres of open ground, [`SCENE_SPACING`] apart, nearest first to `around` on a
/// spiral of whole cells.
fn scenes(world: &SimWorld, around: Vec2) -> [Vec2; 3] {
    let mut found: Vec<Vec2> = Vec::new();
    for ring in 0..60_i32 {
        for step in 0..(8 * ring.max(1)) {
            let angle = step as f32 * std::f32::consts::TAU / (8 * ring.max(1)) as f32;
            let point = (around + Vec2::from_angle(angle) * ring as f32).round() + Vec2::splat(0.5);
            if open(world, point)
                && found
                    .iter()
                    .all(|scene| scene.distance(point) >= SCENE_SPACING)
            {
                found.push(point);
                if let Ok(scenes) = <[Vec2; 3]>::try_from(found.as_slice()) {
                    return scenes;
                }
            }
        }
    }
    panic!("the map has three open scenes near the start: {found:?}");
}

/// Spawns a unit of `kind` for `owner` at `at` that holds its place, full of energy.
fn spawn_still(world: &mut SimWorld, kind: UnitTypeId, owner: PlayerId, at: Vec2) -> EntityId {
    let id = world
        .spawn_unit(kind, owner, sim_position(at))
        .expect("open ground");
    let unit = world.entities.get_mut(&id).expect("just spawned");
    unit.energy = SimScalar::from_num(1000);
    unit.issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// Points the camera at `target` and lets it settle.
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

/// The camera's target when the battle is ready.
fn camera_target(harness: &mut Harness) -> Vec2 {
    let world = harness.app.world_mut();
    world.query::<&client::RtsCamera>().single(world).target
}

/// The lift scene: Graviton Beam on an enemy, captured once risen.
fn lifted(
    harness: &mut Harness,
    kind: UnitTypeId,
    index: u8,
    at: Vec2,
    directory: &Path,
) -> EntityId {
    let world = harness.world_mut();
    let caster = spawn_still(world, kind, LOCAL_PLAYER, at);
    let target = spawn_still(world, kind, ENEMY, at + Vec2::new(TARGET_DISTANCE, 0.0));
    // One tick computes the caster's sight of its target, which a cast on an enemy needs.
    gpu_battle::run_ticks(harness, 1);
    assert!(
        harness
            .world_mut()
            .execute_ability(caster, index, None, Some(target)),
        "Graviton Beam is admitted"
    );
    gpu_battle::run_ticks(harness, CAST_TICKS);
    aim(harness, at + Vec2::new(TARGET_DISTANCE * 0.5, 0.0));
    let record = presented(harness, target);
    let height = harness
        .world()
        .catalog
        .spells()
        .status_id("graviton_lift")
        .and_then(|id| harness.world().catalog.spells().status(id))
        .and_then(|status| status.spec.lift)
        .expect("the lift's status has a lift")
        .height
        .to_f32();
    let raised = record.world_pos[2] - record.ground_z;
    assert!(record.status.lifted, "the target is lifted");
    assert!(
        (raised - height).abs() < HEIGHT_TOLERANCE,
        "drawn {raised} above its ground, the lift is {height}"
    );
    gpu_battle::capture(harness, directory, "lifted");
    caster
}

/// The control scene: Neural Parasite on an enemy, captured once it has landed.
fn controlled(harness: &mut Harness, kind: UnitTypeId, index: u8, at: Vec2, directory: &Path) {
    let world = harness.world_mut();
    let caster = spawn_still(world, kind, LOCAL_PLAYER, at);
    let target = spawn_still(world, kind, ENEMY, at + Vec2::new(TARGET_DISTANCE, 0.0));
    // One tick computes the caster's sight of its target, which a cast on an enemy needs.
    gpu_battle::run_ticks(harness, 1);
    assert!(
        harness
            .world_mut()
            .execute_ability(caster, index, None, Some(target)),
        "Neural Parasite is admitted"
    );
    gpu_battle::run_ticks(harness, CAST_TICKS);
    aim(harness, at + Vec2::new(TARGET_DISTANCE * 0.5, 0.0));
    let record = presented(harness, target);
    assert_eq!(
        record.owner, LOCAL_PLAYER,
        "drawn in its controller's colour"
    );
    assert!(record.status.controlled, "the controlled look is raised");
    gpu_battle::capture(harness, directory, "controlled");
}

/// The cloud scene: Microbial Shroud over a unit of each side, captured once it has come in.
fn shroud(harness: &mut Harness, kind: UnitTypeId, index: u8, at: Vec2, directory: &Path) {
    let world = harness.world_mut();
    let caster = spawn_still(world, kind, LOCAL_PLAYER, at);
    let centre = at + Vec2::new(TARGET_DISTANCE, 0.0);
    spawn_still(world, kind, LOCAL_PLAYER, centre + Vec2::new(0.0, 1.2));
    spawn_still(world, kind, ENEMY, centre + Vec2::new(0.0, -1.2));
    world
        .entities
        .get_mut(&caster)
        .expect("the caster stands")
        .issue_order(
            UnitOrder::CastAbility {
                ability_index: index,
                target_pos: Some(sim_position(centre)),
                target_entity: None,
            },
            false,
        )
        .expect("Microbial Shroud is admitted");
    gpu_battle::run_ticks(harness, CAST_TICKS);
    aim(harness, centre);
    let areas = harness
        .app
        .world()
        .resource::<BattleSession>()
        .frames
        .presented_effect_views()
        .0
        .len();
    assert_eq!(areas, 1, "the cloud is presented");
    gpu_battle::capture(harness, directory, "shroud");
}

/// The child: the three scenes, one after another, each on its own open ground.
fn run_capture_child() {
    let Some(directory) = std::env::var_os(CAPTURE_CHILD_VAR).map(std::path::PathBuf::from) else {
        println!("{CAPTURE_CHILD_VAR} is not set: this child runs only under its parent");
        return;
    };
    let mut harness = gpu_battle::boot_on_gpu(DEFAULT_BATTLE_SCENARIO, CAPTURE_SIZE);
    gpu_battle::ready(&mut harness);
    unit_cycling::kill_mobile_units(harness.world_mut());
    gpu_battle::run_ticks(&mut harness, 2);
    let around = camera_target(&mut harness);
    let (kind, abilities) = caster_type(harness.world_mut());
    rebuild_tables(&mut harness);
    let [first, second, third] = scenes(harness.world(), around);
    let beam = lifted(
        &mut harness,
        kind,
        ability(&abilities, "graviton_beam"),
        first,
        &directory,
    );
    // The beam's caster stops channelling, so only one channel is held at a time.
    harness
        .world_mut()
        .entities
        .get_mut(&beam)
        .expect("the caster stands")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    controlled(
        &mut harness,
        kind,
        ability(&abilities, "neural_tentacle"),
        second,
        &directory,
    );
    shroud(
        &mut harness,
        kind,
        ability(&abilities, "microbial_shroud"),
        third,
        &directory,
    );
}

#[test]
#[ignore = "a GPU child of control_spells_captures"]
fn control_spells_capture_child() {
    run_capture_child();
}

/// The WP5 captures (plan §7): set [`CAPTURE_VAR`] to a directory and run this ignored test; the
/// captures land in `<directory>/<driver>/`.
#[test]
#[ignore = "captures only: run with SPACE_SCUFFLE_CONTROL_SPELLS_OUT set"]
fn control_spells_captures() -> TestResult {
    let Some(out) = std::env::var_os(CAPTURE_VAR).map(std::path::PathBuf::from) else {
        println!("{CAPTURE_VAR} is not set: nothing to capture");
        return Ok(());
    };
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CAPTURE_CHILD]);
    let driver = command.driver().map_or("unknown", gpu_run::GpuDriver::name);
    let directory = out.join(driver);
    std::fs::create_dir_all(&directory)?;
    command.env(CAPTURE_CHILD_VAR, &directory);
    command.assert_passes_validation(CAPTURE_CHILD);
    Ok(())
}
