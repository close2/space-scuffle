//! A unit behind the edge of higher ground shows through it, and one the player may not see does
//! not (Q0287), on the real shaders.
//!
//! # Responsibility
//! One offscreen child per profile boots the production client and looks at a straight terrace
//! edge from the south, as a match does. It captures the empty scene, then the same scene with an
//! enemy unit and an enemy structure on the low ground right behind the edge. For each it writes
//! a mask: the pixels of the bubble's disc whose sight line meets the terrain first. The
//! parent compares the captures inside the mask:
//! - in the sandbox, which shows every unit, the covered part of the bubble changes the picture;
//! - under the `Player` profile, where fog hides the same enemy, it changes nothing.
//!
//! # How it fits
//! The children run under `support/gpu_run.rs` (charter §7) on `support/gpu_battle.rs`. With
//! `SPACE_SCUFFLE_BEHIND_TERRAIN_OUT` naming a directory, the ignored [`behind_terrain_review`]
//! writes staged scenes with and without the image, for a person to judge.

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

use std::path::{Path, PathBuf};

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::behind_terrain::BehindTerrainImage;
use client::bubble_shader::BubbleInstance;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::scene_controller::LiveBattleBubble;
use client::terrain::pick_terrain;
use client::ClientMode;
use sim_types::{EntityId, MoverType, PlayerId, ShapeKind, SimScalar, UnitTypeId};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_BEHIND_TERRAIN_CHILD_OUT";
/// Environment variable that makes the child run the `Player` profile, with its fog.
const CHILD_FOG_VAR: &str = "SPACE_SCUFFLE_BEHIND_TERRAIN_CHILD_FOG";
/// Environment variable naming the directory of the review captures.
const REVIEW_VAR: &str = "SPACE_SCUFFLE_BEHIND_TERRAIN_OUT";
/// The scenario of the review captures; the shipped skirmish without it.
const REVIEW_SCENARIO_VAR: &str = "SPACE_SCUFFLE_BEHIND_TERRAIN_SCENARIO";
/// The children's libtest names.
const CHILD_TEST: &str = "behind_terrain_child";
const REVIEW_CHILD_TEST: &str = "behind_terrain_review_child";

const ENEMY: PlayerId = PlayerId(1);
/// Canvas size in physical pixels.
const SIZE: UVec2 = UVec2::new(1280, 720);
/// Frames the camera's look height gets to settle.
const SETTLE_FRAMES: usize = 20;
/// Cells of straight edge, and flat cells on both of its sides, the scene needs.
const EDGE_CELLS: u32 = 7;
const DEPTH_CELLS: u32 = 4;
/// The staged subjects, by mask name.
const SUBJECTS: [&str; 2] = ["unit", "structure"];
/// The capture that shows them.
const STAGED: &str = "staged";

/// A channel that differs by this many levels of 255 counts as changed: above the drift of the
/// fog's haze and the glass between two captures.
const CHANGED_LEVELS: u8 = 8;
/// Least pixels a mask must hold for its share to mean anything.
const MIN_MASK: usize = 100;
/// Least share of the covered pixels a shown bubble changes: a small unit fills only about half of
/// its glass, and clear glass changes little.
const SHOWN_SHARE: f64 = 0.35;
/// Largest share of them that may change where nothing may be shown.
const UNSEEN_SHARE: f64 = 0.005;

/// Share of `subject`'s mask that differs between the staged and the empty scene.
fn changed_share(directory: &Path, subject: &str) -> TestResult<f64> {
    let open = |name: &str| image::open(directory.join(format!("{name}.png")));
    let (empty, staged) = (open("empty")?.to_rgb8(), open(STAGED)?.to_rgb8());
    let mask = open(&format!("{subject}-mask"))?.to_luma8();
    let covered: Vec<(u32, u32)> = mask
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0[0] > 0)
        .map(|(x, y, _)| (x, y))
        .collect();
    assert!(
        covered.len() >= MIN_MASK,
        "{subject}: the edge covers only {} pixels",
        covered.len()
    );
    let changed = covered
        .iter()
        .filter(|(x, y)| {
            let (a, b) = (empty.get_pixel(*x, *y).0, staged.get_pixel(*x, *y).0);
            a.iter()
                .zip(b)
                .any(|(a, b)| a.abs_diff(b) >= CHANGED_LEVELS)
        })
        .count();
    let share = changed as f64 / covered.len() as f64;
    eprintln!(
        "{subject}: {changed} of {} covered pixels changed",
        covered.len()
    );
    Ok(share)
}

/// Runs the child, under the `Player` profile with `fog`, and returns each subject's share.
fn shares(fog: bool) -> TestResult<Vec<(&'static str, f64)>> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    if fog {
        command.env(CHILD_FOG_VAR, "1");
    }
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("behind the terrain");
    SUBJECTS
        .into_iter()
        .map(|subject| Ok((subject, changed_share(directory.path(), subject)?)))
        .collect()
}

#[test]
fn a_bubble_behind_an_edge_shows_through_it() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    for (subject, share) in shares(false)? {
        assert!(share >= SHOWN_SHARE, "{subject}: only {share:.3} shows");
    }
    Ok(())
}

#[test]
fn an_unseen_enemy_behind_an_edge_leaves_no_trace() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    for (subject, share) in shares(true)? {
        assert!(share <= UNSEEN_SHARE, "{subject}: {share:.4} gives it away");
    }
    Ok(())
}

/// The review captures: set [`REVIEW_VAR`] to a directory and run this ignored test.
#[test]
#[ignore = "review captures only: run with SPACE_SCUFFLE_BEHIND_TERRAIN_OUT set"]
fn behind_terrain_review() -> TestResult {
    let Some(out) = std::env::var_os(REVIEW_VAR) else {
        println!("{REVIEW_VAR} is not set: nothing to capture");
        return Ok(());
    };
    std::fs::create_dir_all(&out)?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", REVIEW_CHILD_TEST]);
    command.env(CHILD_OUT_VAR, out);
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("behind the terrain, review");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The children
// ---------------------------------------------------------------------------------------------

/// The first high cell `(x, y)` of the straight edge farthest from the local player's units:
/// [`EDGE_CELLS`] wide, one level or more high, with [`DEPTH_CELLS`] flat, free cells on both
/// sides and the high ground towards the camera.
fn edge(harness: &Harness) -> UVec2 {
    let world = harness.world();
    let map = &world.map;
    let flat = |x: u32, y: u32| {
        map.cell(x, y).ok().filter(|cell| {
            cell.ramp.is_none()
                && cell.occupying_structure.is_none()
                && cell.occupying_resource.is_none()
                && cell.flags.contains(sim_map::CellFlags::GROUND_PATHABLE)
        })
    };
    let side = |x: u32, rows: std::ops::Range<u32>| {
        let level = flat(x, rows.start)?.cliff_level;
        rows.clone()
            .all(|y| {
                (x..x + EDGE_CELLS).all(|x| flat(x, y).is_some_and(|c| c.cliff_level == level))
            })
            .then_some(level)
    };
    let own: Vec<Vec2> = world
        .entities
        .values()
        .filter(|entity| entity.owner == LOCAL_PLAYER)
        .map(|entity| Vec2::new(entity.position.x.to_f32(), entity.position.y.to_f32()))
        .collect();
    let clearance = |at: &UVec2| {
        own.iter()
            .map(|own| own.distance(at.as_vec2()))
            .fold(f32::MAX, f32::min)
    };
    (0..map.width() - EDGE_CELLS)
        .flat_map(|x| (DEPTH_CELLS..map.height() - DEPTH_CELLS).map(move |y| UVec2::new(x, y)))
        .filter(|at| {
            side(at.x, at.y - DEPTH_CELLS..at.y)
                .zip(side(at.x, at.y..at.y + DEPTH_CELLS))
                .is_some_and(|(low, high)| high > low)
        })
        .max_by(|a, b| clearance(a).total_cmp(&clearance(b)))
        .expect("the map has a straight edge facing away from the camera")
}

/// The smallest armed ground unit, or the smallest structure, that has media, disarmed.
fn subject(harness: &mut Harness, structure: bool) -> UnitTypeId {
    let assets = battle_harness::assets();
    let world = harness.world_mut();
    let (_, kind) = world
        .catalog
        .archetypes()
        .filter(|a| {
            let dome = matches!(a.shape, ShapeKind::BuildingDome { .. });
            a.selectable
                && dome == structure
                && battle_harness::presentable(&assets, &a.slug)
                && a.placement_requires.is_empty()
                && !a.is_resource_dropoff
                && !a.capabilities.is_gas_extractor
                && (dome
                    || (a.default_locomotion.mover_type == MoverType::Ground
                        && a.default_locomotion.max_speed > SimScalar::ZERO
                        && (a.weapon.is_some() || a.ground_weapon.is_some())))
        })
        .map(|a| (a.drawn_radius(), a.unit_type_id))
        .min()
        .expect("the catalog ships one with media");
    let archetype = world.catalog.get_mut(kind).expect("just picked");
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    kind
}

/// Writes the mask of bubble `(centre, radius)`: the pixels of its disc whose sight line meets
/// the terrain before the bubble.
fn write_mask(harness: &mut Harness, path: &Path, (centre, radius): (Vec3, f32), foot: f32) {
    let middle = harness.screen_position(centre);
    let reach = middle.distance(harness.screen_position(centre + Vec3::X * radius));
    let mut mask = image::GrayImage::new(SIZE.x, SIZE.y);
    for (x, y, pixel) in mask.enumerate_pixels_mut() {
        let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        // The rim's last pixels are the multisampled edge.
        if at.distance(middle) > reach - 1.5 {
            continue;
        }
        let ray = harness.pixel_ray(at);
        let Some(near) = client::ray_sphere_intersect(ray.origin, *ray.direction, centre, radius)
        else {
            continue;
        };
        let covered = pick_terrain(&harness.world().map, ray.origin, *ray.direction)
            .is_some_and(|hit| hit.point.distance(ray.origin) < near - 0.05);
        if covered && ray.get_point(near).y > foot + 0.05 {
            pixel.0 = [255];
        }
    }
    mask.save(path).expect("the parent's directory is writable");
}

/// The staged bubble's centre, radius and foot height, from the record the simulation publishes.
fn bubble(harness: &Harness, id: EntityId) -> ((Vec3, f32), f32) {
    let entity = &harness.world().entities[&id];
    let at = harness.simulated_position(id);
    let foot = harness
        .world()
        .map
        .terrain_altitude_scalar(battle_harness::sim_position(at))
        .to_f32();
    let archetype = harness
        .world()
        .catalog
        .get(entity.unit_type_id)
        .expect("a shipped type");
    let radius = archetype.drawn_radius().to_f32();
    let lift = if matches!(archetype.shape, ShapeKind::BuildingDome { .. }) {
        0.0
    } else {
        radius
    };
    ((Vec3::new(at.x, foot + lift, at.y), radius), foot)
}

/// The child of the two tests.
#[test]
#[ignore = "a GPU child of the tests above"]
fn behind_terrain_child() {
    let Some(directory) = std::env::var_os(CHILD_OUT_VAR).map(PathBuf::from) else {
        println!("{CHILD_OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let mode = if std::env::var_os(CHILD_FOG_VAR).is_some() {
        ClientMode::Skirmish
    } else {
        ClientMode::LiveBattle
    };
    let mut harness = gpu_battle::boot_on_gpu_in(SKIRMISH_SCENARIO, SIZE, mode);
    gpu_battle::ready(&mut harness);
    let edge = edge(&harness);
    let middle = edge.x as f32 + EDGE_CELLS as f32 * 0.5;
    harness.look_at(Vec2::new(middle, edge.y as f32 - 1.0));
    gpu_battle::run_ticks(&mut harness, 2);
    harness.step(SETTLE_FRAMES);
    gpu_battle::capture(&mut harness, &directory, "empty");
    let staged = SUBJECTS.map(|name| {
        let structure = name == "structure";
        let kind = subject(&mut harness, structure);
        let world = harness.world_mut();
        let id = if structure {
            world.spawn_structure(kind, ENEMY, edge.x + 4, edge.y - 2)
        } else {
            let at = Vec2::new(edge.x as f32 + 1.5, edge.y as f32 - 0.6);
            world.spawn_unit(kind, ENEMY, battle_harness::sim_position(at))
        };
        (name, id.expect("the low ground is free"))
    });
    gpu_battle::run_ticks(&mut harness, 2);
    harness.step(SETTLE_FRAMES);
    gpu_battle::capture(&mut harness, &directory, STAGED);
    for (name, id) in staged {
        let (sphere, foot) = bubble(&harness, id);
        let path = directory.join(format!("{name}-mask.png"));
        write_mask(&mut harness, &path, sphere, foot);
    }
}

/// The child of [`behind_terrain_review`]: a group of own units and one enemy behind an edge, a
/// structure and a flyer, each captured without and with the image.
#[test]
#[ignore = "a GPU child of the review above"]
fn behind_terrain_review_child() {
    let Some(directory) = std::env::var_os(CHILD_OUT_VAR).map(PathBuf::from) else {
        println!("{CHILD_OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let scenario =
        std::env::var(REVIEW_SCENARIO_VAR).unwrap_or_else(|_| SKIRMISH_SCENARIO.to_owned());
    let mut harness = gpu_battle::boot_on_gpu(&scenario, SIZE);
    gpu_battle::ready(&mut harness);
    let edge = edge(&harness);
    let soldier = subject(&mut harness, false);
    let structure = subject(&mut harness, true);
    let mut own = Vec::new();
    for index in 0..14_u32 {
        let (column, row) = (index % 7, index / 7);
        let at = Vec2::new(
            edge.x as f32 + 0.5 + column as f32,
            edge.y as f32 - 0.6 - row as f32 * 1.1,
        );
        let owner = if index == 3 { ENEMY } else { LOCAL_PLAYER };
        let id = harness
            .world_mut()
            .spawn_unit(soldier, owner, battle_harness::sim_position(at))
            .expect("the low ground is free");
        if owner == LOCAL_PLAYER {
            own.push(id);
        }
    }
    // One on the terrace above, for comparison.
    let above = Vec2::new(edge.x as f32 + 3.5, edge.y as f32 + 1.0);
    harness
        .world_mut()
        .spawn_unit(soldier, LOCAL_PLAYER, battle_harness::sim_position(above))
        .expect("the terrace is free");
    for (shot, selected) in [("units", false), ("units-selected", true)] {
        if selected {
            harness
                .app
                .world_mut()
                .resource_mut::<client::battle_selection::BattleSelection>()
                .extend(own.iter().copied());
        }
        for (reach, north) in [("middle", 0.0), ("top", 9.0), ("near", 0.0)] {
            harness.look_at(Vec2::new(edge.x as f32 + 3.5, edge.y as f32 + north));
            let world = harness.app.world_mut();
            let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
            camera.distance = if reach == "near" { 11.0 } else { 22.0 };
            gpu_battle::run_ticks(&mut harness, 2);
            pair(&mut harness, &directory, &format!("{shot}-{reach}"));
        }
    }
    // The structure takes the place of the crowd, which moves north.
    for entity in harness.world_mut().entities.values_mut() {
        if entity.unit_type_id == soldier && own.contains(&entity.id) {
            entity.position.y -= SimScalar::from_num(4);
        }
    }
    harness
        .world_mut()
        .spawn_structure(structure, LOCAL_PLAYER, edge.x + 2, edge.y - 2)
        .expect("the low ground is free");
    harness.look_at(Vec2::new(edge.x as f32 + 3.5, edge.y as f32));
    gpu_battle::run_ticks(&mut harness, 2);
    pair(&mut harness, &directory, "structure");
}

/// Captures the scene without the images behind the terrain (`<shot>-before`) and with them.
fn pair(harness: &mut Harness, directory: &Path, shot: &str) {
    harness.step(SETTLE_FRAMES);
    gpu_battle::capture(harness, directory, &format!("{shot}-after"));
    let world = harness.app.world_mut();
    let images: Vec<(Entity, Mesh3d)> = world
        .query_filtered::<(Entity, &Mesh3d), With<BehindTerrainImage>>()
        .iter(world)
        .map(|(entity, mesh)| (entity, mesh.clone()))
        .collect();
    for (entity, _) in &images {
        world.entity_mut(*entity).remove::<Mesh3d>();
    }
    harness.step(2);
    gpu_battle::capture(harness, directory, &format!("{shot}-before"));
    for (entity, mesh) in images {
        harness.app.world_mut().entity_mut(entity).insert(mesh);
    }
    let world = harness.app.world_mut();
    let shown = world
        .query_filtered::<&BubbleInstance, With<LiveBattleBubble>>()
        .iter(world)
        .count();
    eprintln!("{shot}: {shown} bubbles");
}
