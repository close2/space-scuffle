//! Whether the production client's frame draws its whole scene, for GPU test children that take
//! shots of it (B-262).
//!
//! # Responsibility
//! Bevy compiles render pipelines on worker threads and draws a frame without every draw whose
//! pipeline is still compiling, and it asks for a material's pipeline only once the material's
//! textures are loaded and prepared. A shot taken before then shows the scene without that draw:
//! without the ground, the resource nodes or a unit, depending on which pipeline is late. On a
//! loaded `lavapipe` runner the skirmish's pipelines can still be compiling when a child takes its
//! first shot, a few frames after boot, so that shot captured a scene with whole layers missing
//! and the later shots the full scene (B-262). This module counts the frames in a row in which
//! the scene can be drawn whole ([`ShotReadiness`]):
//! - the render world had no pipeline waiting for [`IDLE_FRAMES`] frames in a row, as the
//!   client's own idle counter ([`track_render_idle`], the one the effect lab's warm-up waits
//!   on, B-287) reports it from the render world's cleanup, after the frame's pipelines were
//!   queued;
//! - every authored map sprite the battle loads from disk is loaded
//!   ([`MapPresentation::sprite_images`], the images the client's own frame-limit capture waits
//!   for); the terrain's and the units' images are made in memory or validated before the
//!   session is ready.
//!
//! # How tests use it
//! Include it with `#[path = "support/shot_ready.rs"]`, call [`install`] on the child's app
//! before it runs, and let the staging take a shot only while [`ready`] holds, besides its own
//! settling frames. A sprite that finishes loading starts the count again, and its material's
//! pipeline is asked for within the next render frames, so a run of [`IDLE_FRAMES`] frames
//! covers the pipelines that loading asks for. While the clock is stopped for a shot no new
//! pipeline is asked for, so the frame captured after such a run draws everything the scene
//! needs.
//!
//! # Invariants
//! - The render-world counter is advanced in `RenderSet::Cleanup`, as the effect lab registers
//!   it (`effects::lab`); these children have no lab ground, so only the pipelines count there.
//! - The main-world count is updated in `PreUpdate`, before the staging systems of `Update` read
//!   it.

#![allow(clippy::expect_used, clippy::needless_pass_by_value)]

use std::sync::atomic::Ordering;

use bevy::prelude::*;
use bevy::render::{Render, RenderApp, RenderSet};
use client::effects::lab::driver::{track_render_idle, LabRenderIdle};
use client::runtime_battle::MapPresentation;

/// Frames in a row the scene must have been drawable whole before a shot, and render frames in
/// a row with no pipeline waiting that count as drawable. The main world reads the count the
/// last finished render frame left, which may be a frame old; eight frames are the run the
/// effect lab and the other battle children (`stance_gpu_tests.rs`, `status_gpu_tests.rs`) wait
/// for.
pub const IDLE_FRAMES: u32 = 8;

/// Main-world frames in a row in which the render world was idle for [`IDLE_FRAMES`] frames and
/// every authored map sprite was loaded.
#[derive(Resource, Debug, Default)]
pub struct ShotReadiness {
    frames: u32,
}

/// Installs the render world's idle counter and the main world's [`ShotReadiness`] count in
/// `app`.
///
/// # Panics
/// When `app` has no render sub-app: a child that takes shots always renders.
pub fn install(app: &mut App) {
    let idle = LabRenderIdle::default();
    app.get_sub_app_mut(RenderApp)
        .expect("invariant: a child that takes shots has a render sub-app")
        .insert_resource(idle.clone())
        .add_systems(Render, track_render_idle.in_set(RenderSet::Cleanup));
    app.insert_resource(idle)
        .init_resource::<ShotReadiness>()
        .add_systems(PreUpdate, count_ready_frames);
}

/// Advances [`ShotReadiness`] on a frame whose scene can be drawn whole, and restarts it on any
/// other.
fn count_ready_frames(
    idle: Res<'_, LabRenderIdle>,
    presentation: Option<Res<'_, MapPresentation>>,
    images: Res<'_, Assets<Image>>,
    mut readiness: ResMut<'_, ShotReadiness>,
) {
    let sprites = presentation.is_some_and(|presentation| {
        presentation
            .sprite_images
            .iter()
            .all(|handle| images.contains(handle))
    });
    if sprites && idle.0.load(Ordering::Acquire) >= IDLE_FRAMES {
        readiness.frames = readiness.frames.saturating_add(1);
    } else {
        readiness.frames = 0;
    }
}

/// Whether the scene has been drawable whole for [`IDLE_FRAMES`] frames in a row, so a shot of
/// an unchanging scene draws all of it.
pub fn ready(readiness: &ShotReadiness) -> bool {
    readiness.frames >= IDLE_FRAMES
}
