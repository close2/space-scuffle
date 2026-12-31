//! Release micro-benchmark of the minimap's CPU work (plan `2026-12-01-minimap` M-B1, Amendment 1
//! A1.11).
//!
//! # Responsibility
//! Measures, on the shipped skirmish with 400 units added (200 per player), every enemy structure
//! remembered by the local player (B-252) and the local player's real fog:
//! - `rebuild`: one marks rebuild, [`build_marks`], over the presented bubbles, the remembered
//!   structures, the map's resources and the fog, the work done once per presented tick;
//! - `fog`: one rebuild of the fog bytes from the fog's cell states, once per refill;
//! - `per_frame`: the work done on every frame whatever happened: the layout for the map and the
//!   image, and the camera's ground trapezoid (D-8): four viewport-corner rays of the shipped
//!   camera, cast as Bevy's `Camera::viewport_to_world` casts them (one inverse projection and
//!   two projected points per ray), met with the look-at plane by
//!   [`trapezoid_from_rays`](client::minimap::frustum::trapezoid_from_rays).
//!
//! Each is timed over [`ROUNDS`] passes and the median is printed in microseconds, with the
//! plan's bars (0.2 ms per rebuild, 0.02 ms per frame).
//!
//! # Invariants
//! - Wall-clock time is reported, never asserted; the binary fails only on a staging error.
//! - Inputs and outputs pass through `std::hint::black_box`.
//! - Everything is read from the real assets root, as the client reads it; no unit identity is
//!   named here. The world is staged by `tests/support/minimap_budget_stage.rs`, shared with the
//!   GPU budget child (M-B2), so both measure the same world.
//!
//! Run with `cargo bench -p client --bench minimap_prepare`.

#[allow(
    dead_code,
    reason = "shared with the GPU budget child, which uses every item; the bench uses a subset"
)]
#[path = "../tests/support/minimap_budget_stage.rs"]
mod minimap_budget_stage;

use std::error::Error;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use bevy::prelude::*;
use bevy::render::camera::CameraProjection;
use client::battle_input::order_path_bundles::OrderPathBundles;
use client::battle_pipeline::commands::SessionGeneration;
use client::battle_pipeline::fog::BattleFog;
use client::minimap::frustum::trapezoid_from_rays;
use client::minimap::layout::MinimapLayout;
use client::minimap::marks::{build_marks, MarkSources};
use client::minimap::style::MinimapStyle;
use client::minimap::ColorMode;
use client::runtime_battle::{BattleDefinition, MapObjectSnapshot, SKIRMISH_SCENARIO};
use client::RtsCamera;
use sim_core::SimWorld;
use sim_types::{PlayerId, PlayerView, Tick, TickBundle, VisibilityState};

/// Timed passes; the median is reported.
const ROUNDS: usize = 501;
/// Side of the minimap image, in pixels, as the shipped style draws it at one pixel per point.
const SIDE: f32 = 172.0;
/// Ticks the scouts watch the enemy structures before they are recalled.
const SCOUT_TICKS: usize = 3;
/// Most ticks waited for every enemy structure to be remembered once the scouts are gone.
const FORGET_TICKS: usize = 25;
/// The world viewport the HUD leaves at 1280×720 (evidence §2: `(0, 28, 1280, 512)`), logical
/// pixels.
const VIEWPORT: Vec2 = Vec2::new(1280.0, 512.0);

/// Steps `world` once with no command.
fn step(world: &mut SimWorld) -> sim_types::RenderSnapshot {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    })
}

/// The four viewport-corner rays of a camera posed at `pose` with `clip_from_view`, top-left,
/// top-right, bottom-right, bottom-left, cast as `Camera::viewport_to_world` casts them.
fn corner_rays(pose: &GlobalTransform, clip_from_view: Mat4) -> [Ray3d; 4] {
    let inner = VIEWPORT - Vec2::splat(0.5);
    [
        Vec2::ZERO,
        Vec2::new(1.0, 0.0),
        Vec2::ONE,
        Vec2::new(0.0, 1.0),
    ]
    .map(|corner| {
        let position = corner * inner;
        let ndc = Vec2::new(
            position.x * 2.0 / VIEWPORT.x - 1.0,
            1.0 - position.y * 2.0 / VIEWPORT.y,
        );
        let ndc_to_world = pose.compute_matrix() * clip_from_view.inverse();
        let near = ndc_to_world.project_point3(ndc.extend(1.0));
        let far = ndc_to_world.project_point3(ndc.extend(f32::EPSILON));
        Ray3d::new(near, Dir3::new(far - near).unwrap_or(Dir3::NEG_Y))
    })
}

/// Median of `samples`, in microseconds.
fn median_us(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

/// Times `work` over [`ROUNDS`] passes and returns the median in microseconds.
fn time(mut work: impl FnMut()) -> f64 {
    let samples = (0..ROUNDS)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    median_us(samples)
}

/// Stages the budget world (`minimap_budget_stage`): every enemy structure scouted and then
/// remembered, then the armies added. Returns the presented snapshot, the viewer's view and the
/// number of units added.
fn stage(
    world: &mut SimWorld,
    viewer: PlayerId,
) -> Result<(sim_types::RenderSnapshot, PlayerView, usize), Box<dyn Error>> {
    let scouts = minimap_budget_stage::scout_enemy_structures(world, viewer)?;
    for _ in 0..SCOUT_TICKS {
        step(world);
    }
    minimap_budget_stage::recall_scouts(world, &scouts);
    let mut view = PlayerView::default();
    for _ in 0..FORGET_TICKS {
        step(world);
        world.write_player_view(viewer, &mut view);
        if view.remembered_structures.len() == scouts.len() {
            break;
        }
    }
    let added = minimap_budget_stage::add_armies(world)?;
    let snapshot = step(world);
    world.write_player_view(viewer, &mut view);
    Ok((snapshot, view, added))
}

/// Times the work done on every frame: the layout for the map and the image, and the shipped
/// camera's ground trapezoid with the camera on the map's centre. Returns the median in
/// microseconds.
fn time_per_frame(width: u32, height: u32, style: &MinimapStyle) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a map's size in cells is far below f32's exact integer range"
    )]
    let centre = Vec2::new(width as f32, height as f32) * 0.5;
    let rts = RtsCamera {
        target: centre,
        ..RtsCamera::default()
    };
    let pose = GlobalTransform::from(rts.compute_transform());
    let clip_from_view = PerspectiveProjection {
        aspect_ratio: VIEWPORT.x / VIEWPORT.y,
        ..PerspectiveProjection::default()
    }
    .get_clip_from_view();
    let max_distance = style.frustum_max_distance;
    time(|| {
        black_box(MinimapLayout::new(
            black_box(width),
            black_box(height),
            black_box(SIDE),
        ));
        black_box(trapezoid_from_rays(
            &corner_rays(black_box(&pose), black_box(clip_from_view)),
            black_box(rts.look_at_y),
            black_box(max_distance),
        ));
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let root = client::ResolvedAssetsRoot::from_directory(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
    )?;
    let definition = BattleDefinition::load(root.as_path(), SKIRMISH_SCENARIO.as_ref())?;
    let mut world = definition.instantiate()?;
    let viewer = PlayerId(0);
    let (snapshot, view, added) = stage(&mut world, viewer)?;
    let mut fog = BattleFog::default();
    fog.refill(
        SessionGeneration::FIRST,
        &view,
        world.map.resources().iter().map(|node| node.remaining > 0),
    );
    let style = MinimapStyle::load(root.as_path())?;
    let layout = MinimapLayout::new(world.map.width(), world.map.height(), SIDE)
        .ok_or("invariant: the skirmish map has a size")?;
    let objects: Vec<MapObjectSnapshot> = world
        .map
        .resources()
        .iter()
        .map(|node| MapObjectSnapshot {
            position: Vec3::new(node.pos.x.to_f32(), 0.0, node.pos.y.to_f32()),
            visible: node.remaining > 0,
            covered: false,
            owner: None,
            ownership_tint: false,
            size: 1.0,
        })
        .collect();
    let sources = MarkSources {
        layout,
        style: &style,
        mode: ColorMode::Player,
        viewer: Some(viewer),
        fog: Some(&fog),
        bubbles: &snapshot.bubbles,
        catalog: Some(&world.catalog),
        palette: Some(&definition.palette),
        objects: &objects,
        nodes: world.map.resources(),
        selected: &[],
        snapshots: fog.attack_snapshots(),
        rallies: &[],
        order_paths: &[],
        alerts: None,
        tick: 0,
    };
    let (mut marks, mut subjects) = (Vec::new(), Vec::new());
    let (marks, subjects) = (black_box(&mut marks), black_box(&mut subjects));
    let mut bundles = OrderPathBundles::default();
    let rebuild = time(|| build_marks(black_box(&sources), &mut bundles, marks, subjects));
    let states = fog.cell_states();
    let darkening = style.fog_darkening;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "levels are validated to [0, 1]"
    )]
    let byte = |level: f32| (level * 255.0).round() as u8;
    let levels = [
        byte(darkening.visible),
        byte(darkening.fogged),
        byte(darkening.unexplored),
    ];
    let mut bytes = Vec::with_capacity(states.len());
    let fog_rebuild = time(|| {
        bytes.clear();
        bytes.extend(black_box(states).iter().map(|state| match state {
            VisibilityState::Visible => levels[0],
            VisibilityState::Fogged => levels[1],
            VisibilityState::Unexplored => levels[2],
        }));
        black_box(&bytes);
    });
    let per_frame = time_per_frame(world.map.width(), world.map.height(), &style);
    println!(
        "minimap_prepare: {} bubbles ({added} added), {} remembered structures, {} cells in fog \
         of player 0, {} marks",
        snapshot.bubbles.len(),
        fog.remembered_structures().len(),
        states
            .iter()
            .filter(|state| **state != VisibilityState::Visible)
            .count(),
        marks.len()
    );
    println!("| Part | Median (µs) | Bar (µs) |");
    println!("|---|---:|---:|");
    println!("| rebuild (marks, per tick) | {rebuild:.2} | 200 |");
    println!("| fog bytes (per refill) | {fog_rebuild:.2} | — |");
    println!("| per frame (layout and frustum) | {per_frame:.3} | 20 |");
    Ok(())
}
