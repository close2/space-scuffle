//! Review capture of a consumed builder becoming its building (plan
//! `docs/plans/2026-12-10-faction-construction.md` §10, WP5): pictures for the owner, not a test
//! of the gate.
//!
//! # Responsibility
//! When `SPACE_SCUFFLE_FACTION_REVIEW_OUT` names a directory, the ignored parent
//! [`faction_construction_review`] runs one offscreen GPU child through `support/gpu_run.rs`
//! (charter §7) that boots the production client on the shipped battle (`support/gpu_battle.rs`)
//! under the `Player` profile, as a person playing sees it, and captures into
//! `<directory>/<driver>/`:
//! - `01-walking`: the builder ordered to build, on its way to the site;
//! - `02-laid`: the tick after it laid the foundation: the builder is inside, hidden;
//! - `03-half`: the foundation halfway, raising itself with its row's `Constructing` media;
//! - `04-complete`: the completed structure, with the builder gone.
//!
//! The child asserts what the pictures are for: from the tick it is laid until completion the
//! builder is hidden inside the foundation, published `housed`, and neither its bubble nor
//! anything hanging from it would be drawn; at completion it is gone.
//!
//! # Staging
//! The Drone analogue, the shipped consumed builder, has no flipbook yet, and the client refuses
//! to present a unit without media (charter §1.2), so it cannot be set down in a presented
//! battle. The construction model is a capability of the builder's row (plan D-1, C6: data only),
//! so the child gives the consumed rule (`PeonRule::Consumed`, `BuildApproach::Centre`) to the
//! first worker row whose flipbook ships, found by its capabilities and media, never by name,
//! as `creep_gpu_tests.rs` gives a creep source to a town hall with media. Everything drawn is
//! shipped media; only the worker that carries the rule is another faction's. No new media is
//! made (Q0207 U-28).
//!
//! Without the variable the parent does nothing, and both tests are ignored, so the gate runs
//! nothing here. The simulation's half is `sim_core`'s `faction_construction_tests.rs`, and the
//! client's filters are unit-tested in `battle_pipeline::fog` and `battle_input::context_order`.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::too_many_lines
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

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::battle_pipeline::session::BattleSession;
use client::runtime_battle::DEFAULT_BATTLE_SCENARIO;
use client::scene_controller::RenderEntityMap;
use sim_map::CellFlags;
use sim_types::{
    BuildApproach, BuilderSpec, EntityId, PeonRule, PlayerSlot, ShapeKind, UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the review captures go to; the review parent does
/// nothing without it.
const REVIEW_VAR: &str = "SPACE_SCUFFLE_FACTION_REVIEW_OUT";

/// Environment variable carrying the review child's output directory.
const REVIEW_CHILD_VAR: &str = "SPACE_SCUFFLE_FACTION_REVIEW_CHILD_OUT";

/// The review child.
const REVIEW_CHILD: &str = "faction_construction_review_child";

/// Review capture size.
const REVIEW_SIZE: UVec2 = UVec2::new(1280, 720);

/// Camera distance of the review captures, world units: the site and the builder's walk.
const REVIEW_DISTANCE: f32 = 14.0;

/// Frames between a staged change and its capture (the camera's look height eases).
const REVIEW_SETTLE_FRAMES: usize = 40;

/// Cells between the builder's start and the site's corner.
const WALK_CELLS: u32 = 5;

/// Ticks the builder walks before the first capture.
const WALK_TICKS: u32 = 10;

/// Most ticks the walk to the site may take.
const MOST_WALK_TICKS: u32 = 800;

/// The staged roles: a worker row with media, and a structure of its faction it raises on plain
/// ground with no prerequisite, with media.
struct Roles {
    worker: UnitTypeId,
    structure: UnitTypeId,
    /// The structure's footprint, cells.
    footprint: (u32, u32),
}

/// Finds the roles by capability and media, never by name.
fn roles(harness: &Harness) -> Roles {
    let assets = battle_harness::assets();
    let catalog = &harness.world().catalog;
    let presentable = |slug: &str| battle_harness::presentable(&assets, slug);
    let (worker, structure, footprint) = catalog
        .archetypes()
        .filter(|a| {
            a.capabilities.harvester.is_some()
                && a.capabilities.can_construct()
                && !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && presentable(&a.slug)
        })
        .find_map(|worker| {
            catalog.archetypes().find_map(|s| {
                let ShapeKind::BuildingDome {
                    footprint_w,
                    footprint_h,
                    ..
                } = s.shape
                else {
                    return None;
                };
                (worker.can_raise(s)
                    && s.requires_structures.is_empty()
                    && s.placement_requires.is_empty()
                    && s.capabilities.power_user.is_none()
                    && !s.capabilities.is_resource_dropoff
                    && !s.capabilities.is_gas_extractor
                    && presentable(&s.slug))
                .then_some((
                    worker.unit_type_id,
                    s.unit_type_id,
                    (u32::from(footprint_w), u32::from(footprint_h)),
                ))
            })
        })
        .expect("premise: a worker with media raises a plain structure with media");
    Roles {
        worker,
        structure,
        footprint,
    }
}

/// The site nearest the map's middle that the local player may order, with its builder's
/// start [`WALK_CELLS`] west of it; returns the corner and the start.
///
/// A site the preview admits may still be one no ground unit reaches: the shipped battle map
/// has a mesa without a ramp (evidence §5.2). So every cell of the site, of the ring round it
/// and of the row walked from the start to it must be open ground on one cliff level: the walk
/// then crosses no cliff, and the builder reaches the site's centre.
fn site(harness: &Harness, roles: &Roles) -> ((u32, u32), Vec2) {
    let map = &harness.world().map;
    let (width, height) = (map.width(), map.height());
    let middle = (width / 2, height / 2);
    let walk = WALK_CELLS;
    let mut candidates: Vec<(u32, u32)> = (2..height.saturating_sub(roles.footprint.1 + 2))
        .flat_map(|y| (walk + 1..width.saturating_sub(roles.footprint.0 + 2)).map(move |x| (x, y)))
        .collect();
    candidates.sort_by_key(|&(x, y)| x.abs_diff(middle.0) + y.abs_diff(middle.1));
    let level_of_open = |x: u32, y: u32| {
        map.cell(x, y).ok().and_then(|cell| {
            (cell.flags.contains(CellFlags::GROUND_PATHABLE)
                && !cell
                    .flags
                    .intersects(CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF))
            .then_some(cell.cliff_level)
        })
    };
    candidates
        .into_iter()
        .find(|&(x, y)| {
            if harness
                .world()
                .preview_site(LOCAL_PLAYER, roles.structure, x, y)
                .is_err()
            {
                return false;
            }
            // The preview counts only structures the player knows of; the truth must be free
            // too, on the start's level.
            let Some(level) = level_of_open(x - walk, y) else {
                return false;
            };
            let ring = (x - 1..=x + roles.footprint.0)
                .flat_map(|cx| (y - 1..=y + roles.footprint.1).map(move |cy| (cx, cy)));
            let row = (x - walk..x).map(|cx| (cx, y));
            ring.chain(row)
                .all(|(cx, cy)| level_of_open(cx, cy) == Some(level))
        })
        .map(|(x, y)| ((x, y), Vec2::new((x - walk) as f32 + 0.5, y as f32 + 0.5)))
        .expect("premise: the battle map has an open site reachable on one level")
}

/// Points the camera at `target` from [`REVIEW_DISTANCE`] and lets it settle.
fn review_camera(harness: &mut Harness, target: Vec2) {
    {
        let world = harness.app.world_mut();
        let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
        camera.target = target;
        camera.distance = REVIEW_DISTANCE;
    }
    harness.step(REVIEW_SETTLE_FRAMES);
}

/// Asserts that neither the bubble of `id` nor anything hanging from it would be drawn.
fn assert_nothing_of_it_is_drawn(harness: &Harness, id: EntityId) {
    let world = harness.app.world();
    let bubble = world
        .resource::<RenderEntityMap>()
        .get(id)
        .expect("the hidden builder keeps its render entity");
    let mut pending = vec![bubble];
    while let Some(entity) = pending.pop() {
        assert!(
            !world
                .get::<InheritedVisibility>(entity)
                .is_some_and(|visible| visible.get()),
            "a part of the hidden builder {id:?} would be drawn: {entity:?} (bubble {bubble:?}), \
             visibility {:?}, housed {:?}, sim inside {:?}",
            world.get::<Visibility>(entity),
            world
                .get::<client::bubble_shader::BubbleInstance>(bubble)
                .map(|b| b.0.housed),
            harness
                .world()
                .entities
                .get(&id)
                .map(sim_core::Entity::is_inside_foundation),
        );
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter().copied());
        }
    }
}

/// The foundation of `structure` the local player has, if laid.
fn foundation(harness: &Harness, structure: UnitTypeId) -> Option<EntityId> {
    harness
        .world()
        .entities
        .values()
        .find(|e| e.owner == LOCAL_PLAYER && e.unit_type_id == structure)
        .map(|e| e.id)
}

/// The review child: a worker carrying the consumed rule walks to its site, becomes the
/// foundation, and is gone when the structure completes.
fn run_review_child() {
    let Some(directory) = std::env::var_os(REVIEW_CHILD_VAR).map(std::path::PathBuf::from) else {
        println!("{REVIEW_CHILD_VAR} is not set: this child runs only under its parent");
        return;
    };
    let mut harness = gpu_battle::boot_on_gpu_in(
        DEFAULT_BATTLE_SCENARIO,
        REVIEW_SIZE,
        client::ClientMode::Skirmish,
    );
    gpu_battle::ready(&mut harness);
    unit_cycling::kill_mobile_units(harness.world_mut());
    gpu_battle::run_ticks(&mut harness, 2);
    let roles = roles(&harness);
    harness
        .world_mut()
        .catalog
        .get_mut(roles.worker)
        .expect("the worker row")
        .capabilities
        .builder = Some(BuilderSpec {
        peon: PeonRule::Consumed,
        approach: BuildApproach::Centre,
    });
    let (corner, start) = site(&harness, &roles);
    harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = 2000;
    let builder = harness
        .world_mut()
        .spawn_unit(
            roles.worker,
            LOCAL_PLAYER,
            battle_harness::sim_position(start),
        )
        .expect("the builder stands on open ground");
    gpu_battle::run_ticks(&mut harness, 1);
    {
        let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
        let (world, queue) = session.world_and_commands();
        queue
            .submit_selection(
                world.expect("committed battle"),
                LOCAL_PLAYER,
                &[builder],
                UnitOrder::Build {
                    structure_type: roles.structure,
                    cell_x: corner.0,
                    cell_y: corner.1,
                },
                false,
            )
            .expect("the client admits the build");
    }
    let centre = Vec2::new(
        corner.0 as f32 + roles.footprint.0 as f32 * 0.5,
        corner.1 as f32 + roles.footprint.1 as f32 * 0.5,
    );
    review_camera(&mut harness, (centre + start) * 0.5);
    let mut heard = Vec::new();
    let mut walked = 0;
    let laid = loop {
        harness.resume();
        harness.step(1);
        walked += 1;
        heard.extend(
            harness
                .app
                .world()
                .resource::<BattleSession>()
                .task_events
                .iter()
                .map(|e| format!("{walked}: {e:?}")),
        );
        if let Some(laid) = foundation(&harness, roles.structure) {
            break laid;
        }
        assert!(
            walked < MOST_WALK_TICKS && !harness.world().entities[&builder].order_queue.is_empty(),
            "the foundation was never laid: site {corner:?}, start {start:?}, status {:?}, \
             events {heard:?}",
            harness.status(),
        );
        if walked == WALK_TICKS {
            harness.pause();
            gpu_battle::capture(&mut harness, &directory, "01-walking");
        }
    };
    harness.pause();
    gpu_battle::run_ticks(&mut harness, 1);
    harness.step(REVIEW_SETTLE_FRAMES);
    assert!(
        harness.world().entities[&builder].is_inside_foundation(),
        "the builder became the foundation"
    );
    assert_nothing_of_it_is_drawn(&harness, builder);
    gpu_battle::capture(&mut harness, &directory, "02-laid");

    let remaining = harness.world().entities[&laid]
        .construction
        .expect("the foundation is unfinished")
        .remaining_ticks;
    gpu_battle::run_ticks(&mut harness, remaining / 2);
    harness.step(REVIEW_SETTLE_FRAMES);
    assert_nothing_of_it_is_drawn(&harness, builder);
    gpu_battle::capture(&mut harness, &directory, "03-half");

    gpu_battle::run_ticks(&mut harness, remaining - remaining / 2 + 1);
    harness.step(REVIEW_SETTLE_FRAMES);
    assert!(harness.world().entities[&laid].is_completed);
    assert!(
        !harness.world().entities.contains_key(&builder),
        "the builder is gone at completion"
    );
    gpu_battle::capture(&mut harness, &directory, "04-complete");
}

#[test]
#[ignore = "a GPU child of faction_construction_review"]
fn faction_construction_review_child() {
    run_review_child();
}

/// The WP5 review capture (plan §10): set [`REVIEW_VAR`] to a directory and run this ignored
/// test; the captures land in `<directory>/<driver>/`.
#[test]
#[ignore = "review captures only: run with SPACE_SCUFFLE_FACTION_REVIEW_OUT set"]
fn faction_construction_review() -> TestResult {
    let Some(out) = std::env::var_os(REVIEW_VAR).map(std::path::PathBuf::from) else {
        println!("{REVIEW_VAR} is not set: nothing to capture");
        return Ok(());
    };
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", REVIEW_CHILD]);
    let driver = command.driver().map_or("unknown", gpu_run::GpuDriver::name);
    let directory = out.join(driver);
    std::fs::create_dir_all(&directory)?;
    command.env(REVIEW_CHILD_VAR, &directory);
    command.assert_passes_validation(REVIEW_CHILD);
    Ok(())
}
