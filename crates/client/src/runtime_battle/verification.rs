//! Real runtime pipeline evidence shared across Bevy's main and render worlds.
//!
//! A failed GPU pipeline ends the client with an error, so a successful frame-limit exit cannot
//! conceal a missing shader effect. A pipeline that is still pending never does: it is warned
//! about once, and only a frame-limited run has a deadline for it
//! ([`crate::frame_limit_verdict`]).
//!
//! It also says when a terrain is on screen with all of its picture ([`BattleRenderStatus::shows`]),
//! which a match waits for before it is uncovered ([`super::loading`]).

use bevy::pbr::PreparedMaterial;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache, PipelineCacheError};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::layered_upload::LayeredUploadQueue;
use crate::terrain::{TerrainMaterial, TerrainMaterialHandle};

/// GPU pipeline readiness and failure evidence from the real render sub-application.
#[derive(Resource, Clone, Default)]
pub struct BattleRenderStatus {
    ready: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
    settled: Arc<AtomicBool>,
    /// Whether the last frame left no layered image waiting for its upload.
    uploaded: Arc<AtomicBool>,
    /// The terrain drawn last and for how many frames in a row all of its picture was there.
    terrain: Arc<Mutex<Option<ShownTerrain>>>,
    /// Whether the app has a renderer.
    renders: bool,
}

/// A terrain material and the number of consecutive frames on which it was drawn completely.
type ShownTerrain = (AssetId<TerrainMaterial>, u32);

/// Complete frames in a row after which a new match may be shown: a pipeline first asked for by one
/// frame is only counted as pending by that frame's own inspection.
const COMPLETE_FRAMES: u32 = 2;

impl BattleRenderStatus {
    /// Number of pipelines that the actual rendering device compiled successfully.
    #[must_use]
    pub fn ready_pipelines(&self) -> usize {
        self.ready.load(Ordering::Acquire)
    }

    /// Whether the last frame could draw everything it was given: at least one GPU pipeline
    /// compiled, none is pending, and no layered image waits for its upload. A bubble whose atlas
    /// waits is not drawn at all, so a picture taken before then lacks it.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.pipelines_settled() && self.uploaded.load(Ordering::Acquire)
    }

    /// True only once at least one GPU pipeline compiled and no pipeline is pending.
    fn pipelines_settled(&self) -> bool {
        self.settled.load(Ordering::Acquire) && self.ready_pipelines() > 0
    }

    /// Whether the app draws at all. Without a renderer nothing else here ever changes.
    #[must_use]
    pub const fn renders(&self) -> bool {
        self.renders
    }

    /// Whether the last frames drew the terrain `material` with every texture uploaded and every
    /// pipeline compiled.
    #[must_use]
    pub fn shows(&self, material: AssetId<TerrainMaterial>) -> bool {
        let shown = *self.terrain.lock().unwrap_or_else(PoisonError::into_inner);
        shown.is_some_and(|(drawn, frames)| drawn == material && frames >= COMPLETE_FRAMES)
    }

    /// Whether any actual GPU shader pipeline reported a compilation error.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

/// Registers real GPU pipeline inspection when the graphical renderer is available.
pub struct BattleRenderVerificationPlugin;

impl Plugin for BattleRenderVerificationPlugin {
    fn build(&self, app: &mut App) {
        let status = BattleRenderStatus {
            renders: app.get_sub_app(RenderApp).is_some(),
            ..BattleRenderStatus::default()
        };
        app.insert_resource(status.clone());
        app.add_systems(Update, watch_pipelines);
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(status)
                .init_resource::<TerrainOnScreen>()
                .add_systems(ExtractSchedule, extract_terrain)
                .add_systems(
                    Render,
                    (inspect_pipelines, count_complete_frames)
                        .chain()
                        .in_set(RenderSet::Cleanup),
                );
        }
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn inspect_pipelines(
    cache: Res<'_, PipelineCache>,
    uploads: Option<Res<'_, LayeredUploadQueue>>,
    status: Res<'_, BattleRenderStatus>,
) {
    let uploaded = uploads.is_none_or(|uploads| uploads.is_empty());
    status.uploaded.store(uploaded, Ordering::Release);
    let mut ready = 0;
    let mut pending = cache.waiting_pipelines().next().is_some();
    for pipeline in cache.pipelines() {
        match &pipeline.state {
            CachedPipelineState::Ok(_) => ready += 1,
            CachedPipelineState::Err(
                PipelineCacheError::ShaderNotLoaded(_)
                | PipelineCacheError::ShaderImportNotYetAvailable,
            )
            | CachedPipelineState::Queued
            | CachedPipelineState::Creating(_) => pending = true,
            CachedPipelineState::Err(error) if !status.failed.swap(true, Ordering::AcqRel) => {
                error!("Runtime GPU pipeline failed: {error:?}");
            }
            CachedPipelineState::Err(_) => {}
        }
    }
    status.ready.store(ready, Ordering::Release);
    status.settled.store(!pending, Ordering::Release);
}

/// The material of the main world's terrain.
#[derive(Resource, Default)]
struct TerrainOnScreen(Option<AssetId<TerrainMaterial>>);

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn extract_terrain(
    terrain: Extract<'_, '_, Option<Res<'_, TerrainMaterialHandle>>>,
    mut shown: ResMut<'_, TerrainOnScreen>,
) {
    shown.0 = terrain.as_ref().map(|terrain| terrain.id());
}

/// Counts the frames in a row on which the terrain was drawn with its material prepared, no layered
/// image waiting for its upload and no pipeline pending.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn count_complete_frames(
    terrain: Res<'_, TerrainOnScreen>,
    materials: Option<Res<'_, RenderAssets<PreparedMaterial<TerrainMaterial>>>>,
    status: Res<'_, BattleRenderStatus>,
) {
    let mut shown = status
        .terrain
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let complete = terrain.0.filter(|&id| {
        materials.is_some_and(|materials| materials.get(id).is_some()) && status.is_ready()
    });
    *shown = complete.map(|id| {
        let before = shown.filter(|(drawn, _)| *drawn == id);
        (id, before.map_or(1, |(_, frames)| frames.saturating_add(1)))
    });
}

/// Real time pipelines may stay pending before the log says so.
const PIPELINE_PATIENCE: Duration = Duration::from_secs(30);

/// What a frame does about the state of the GPU pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipelineVerdict {
    /// Nothing to do.
    GoOn,
    /// Say that the pipelines take long, and go on.
    Warn,
    /// A pipeline failed to compile: exit with an error.
    Fail,
}

/// The verdict for pipelines that `failed` or not, have been pending for `pending` of real time
/// and were `warned` about before.
///
/// Pending pipelines never end the client: how long they take to compile depends on the computer,
/// and a player's match must survive a slow one. A run with a frame limit has its deadline from
/// [`crate::frame_limit_verdict`], which fails it when they are still pending then.
fn pipeline_verdict(failed: bool, pending: Duration, warned: bool) -> PipelineVerdict {
    if failed {
        PipelineVerdict::Fail
    } else if pending >= PIPELINE_PATIENCE && !warned {
        PipelineVerdict::Warn
    } else {
        PipelineVerdict::GoOn
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn watch_pipelines(
    status: Res<'_, BattleRenderStatus>,
    time: Res<'_, Time<Real>>,
    mut pending: Local<'_, Duration>,
    mut warned: Local<'_, bool>,
    mut exit: EventWriter<'_, AppExit>,
) {
    // Uploads are left out: during play they are paced, and on a slow machine take longer.
    *pending = if status.pipelines_settled() {
        Duration::ZERO
    } else {
        pending.saturating_add(time.delta())
    };
    match pipeline_verdict(status.failed(), *pending, *warned) {
        PipelineVerdict::GoOn => {}
        PipelineVerdict::Warn => {
            *warned = true;
            warn!(
                "GPU pipelines are still compiling after {} s; going on",
                PIPELINE_PATIENCE.as_secs()
            );
        }
        PipelineVerdict::Fail => {
            exit.send(AppExit::error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;

    #[test]
    fn only_a_failed_pipeline_ends_the_client() {
        let long = PIPELINE_PATIENCE * 100;
        for pending in [Duration::ZERO, PIPELINE_PATIENCE, long] {
            for warned in [false, true] {
                assert_eq!(
                    pipeline_verdict(true, pending, warned),
                    PipelineVerdict::Fail
                );
                assert_ne!(
                    pipeline_verdict(false, pending, warned),
                    PipelineVerdict::Fail
                );
            }
        }
    }

    #[test]
    fn long_pending_pipelines_are_reported_once() {
        let short = PIPELINE_PATIENCE.saturating_sub(Duration::from_millis(1));
        assert_eq!(pipeline_verdict(false, short, false), PipelineVerdict::GoOn);
        assert_eq!(
            pipeline_verdict(false, PIPELINE_PATIENCE, false),
            PipelineVerdict::Warn
        );
        assert_eq!(
            pipeline_verdict(false, PIPELINE_PATIENCE * 2, true),
            PipelineVerdict::GoOn
        );
    }

    #[test]
    fn a_client_whose_pipelines_never_settle_goes_on() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, BattleRenderVerificationPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(PIPELINE_PATIENCE));
        for _ in 0..200 {
            app.update();
        }
        assert!(app.world().resource::<Events<AppExit>>().is_empty());

        let status = app.world().resource::<BattleRenderStatus>();
        status.failed.store(true, Ordering::Release);
        app.update();
        assert!(!app.world().resource::<Events<AppExit>>().is_empty());
    }
}
