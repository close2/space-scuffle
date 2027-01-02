//! Native presentation invariants for the locked Bevy/wgpu renderer.
//!
//! Every acquired surface receives real attachment work before presentation,
//! including frames whose camera or screenshot-copy pipelines are still pending.
//! Initialization precedes camera rendering and never replaces the final scene.
//!
//! It bounds the frames that wait for the GPU ([`FRAMES_IN_FLIGHT`]). What a frame binds lives until
//! the GPU has drawn it, and Direct3D 12 has room for 2048 bound samplers in all, so a renderer that
//! falls behind without a bound ends the client.
//!
//! It also owns the one rule about old software Vulkan that more than one tool needs (Q0009):
//! [`mesa_release`] reads the Mesa release from `vulkaninfo --summary`, and
//! [`lavapipe_anisotropy_override`] says whether `lavapipe` of that release needs the terrain
//! anisotropy override. The GPU test harness and the showcase tool both call them.
//!
//! Under the GPU test harness (`SPACE_SCUFFLE_VIRTUAL_GPU` set), [`WindowSizeCheckPlugin`] fails
//! the app when a display gives a window another physical size than it asked for: a headless
//! `KWin` shrinks a window larger than its output, silently, and every picture of the run would
//! then be taken at the wrong size (readback plan, Amendment 3 review). The harness's own refusal
//! of a declared oversized window is the earlier, clearer message; this check covers every window,
//! declared or not.

use bevy::prelude::*;
use bevy::render::graph::CameraDriverLabel;
use bevy::render::render_graph::{
    Node, NodeRunError, RenderGraph, RenderGraphContext, RenderLabel,
};
use bevy::render::render_resource::{
    LoadOp, Maintain, Operations, RenderPassColorAttachment, RenderPassDescriptor, StoreOp,
    TextureViewDescriptor,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
use bevy::render::view::ExtractedWindows;
use bevy::render::RenderApp;
use bevy::render::{Render, RenderSet};
use bevy::window::RawHandleWrapper;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

/// Failure observed while joining the actual renderer and its native work.
#[derive(Debug, thiserror::Error)]
pub enum RendererShutdownError {
    /// No real renderer was available to join.
    #[error("renderer missing during orderly shutdown")]
    MissingRenderer,
    /// The renderer stopped before returning its owned world.
    #[error("render thread stopped before returning its world")]
    RenderThreadStopped,
    /// A worker exceeded the diagnostic deadline; resources stay alive until it finishes.
    #[error("GPU pipeline worker exceeded the 30-second shutdown deadline")]
    PipelineDeadlineExceeded,
}

#[derive(Resource, Clone, Default)]
struct ShutdownStatus(Arc<AtomicBool>);

#[derive(Resource, Default)]
struct FinalRenderFrame(bool);

/// Ensures acquired native window surfaces are initialized before camera output.
///
/// Install after Bevy's renderer; applications without a render sub-app need no
/// native surface work. No simulation state or camera settings are changed.
pub struct RenderCompatibilityPlugin;

impl Plugin for RenderCompatibilityPlugin {
    fn build(&self, app: &mut App) {
        let status = ShutdownStatus::default();
        app.insert_resource(status.clone())
            .add_plugins(WindowSizeCheckPlugin);
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render
            .insert_resource(status)
            .init_resource::<FinalRenderFrame>()
            .add_systems(
                Render,
                (
                    wait_for_an_earlier_frame.in_set(RenderSet::Cleanup),
                    finish_final_render.after(RenderSet::PostCleanup),
                ),
            );
        note_exit_after_extraction(render);
        let mut graph = render.world_mut().resource_mut::<RenderGraph>();
        graph.add_node(InitializeAcquiredSurfaces, SurfaceInitializationNode);
        graph.add_node_edge(InitializeAcquiredSurfaces, CameraDriverLabel);
    }
}

/// Frames the GPU may still have to draw when the next one is prepared.
///
/// One more than Bevy lets a window queue (`desired_maximum_frame_latency`, 2), so a GPU that keeps
/// up never waits here.
pub const FRAMES_IN_FLIGHT: usize = 3;

/// Waits, after a frame is submitted, until the GPU has drawn the frame [`FRAMES_IN_FLIGHT`] before it.
///
/// The swapchain alone is no bound: wgpu's Direct3D 12 backend waits one second for the GPU to take a
/// queued frame and then goes on without it, and an offscreen canvas has no swapchain. Polling also
/// frees what the drawn frames bound.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn wait_for_an_earlier_frame(
    device: Res<'_, RenderDevice>,
    queue: Res<'_, RenderQueue>,
    mut submitted: Local<'_, [Option<Maintain>; FRAMES_IN_FLIGHT]>,
    mut frame: Local<'_, usize>,
) {
    // Bevy keeps the index of its own submission to itself; an empty one after it marks the frame.
    let drawn = Maintain::WaitForSubmissionIndex(queue.submit([]));
    let earlier = submitted[*frame].replace(drawn);
    *frame = (*frame + 1) % FRAMES_IN_FLIGHT;
    if let Some(earlier) = earlier {
        device.poll(earlier);
    }
}

/// Environment variable the GPU test harness sets for every child it runs.
const VIRTUAL_GPU_VAR: &str = "SPACE_SCUFFLE_VIRTUAL_GPU";

/// Fails the app, under the GPU test harness only, when a window's physical size differs from
/// the size it asked for, from the first frame on.
///
/// The requested size is the window's logical size when it was spawned, times its current scale
/// factor (1 on the harness's virtual displays). Only a window that the system shows can be changed by a
/// display; one without a native handle, as in the tests without `winit`, has the size its program gives
/// it and is not checked. Outside the harness, a person may resize a window
/// freely, so the plugin adds nothing. [`RenderCompatibilityPlugin`] installs it; apps without
/// that plugin, such as the map editor, add it themselves.
pub struct WindowSizeCheckPlugin;

impl Plugin for WindowSizeCheckPlugin {
    fn build(&self, app: &mut App) {
        if std::env::var_os(VIRTUAL_GPU_VAR).is_none() {
            return;
        }
        app.add_systems(First, record_requested_window_sizes)
            .add_systems(Last, check_window_sizes);
    }
}

/// The logical size, in logical pixels, a window had when it was spawned.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct RequestedWindowSize(Vec2);

/// Records each new window's requested size.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn record_requested_window_sizes(
    mut commands: Commands<'_, '_>,
    added: Query<'_, '_, (Entity, &Window), Added<Window>>,
) {
    for (entity, window) in &added {
        commands
            .entity(entity)
            .insert(RequestedWindowSize(Vec2::new(
                window.resolution.width(),
                window.resolution.height(),
            )));
    }
}

/// Sends an error exit, once, when a window's physical size is not the one it asked for.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn check_window_sizes(
    windows: Query<'_, '_, (&Window, &RequestedWindowSize), With<RawHandleWrapper>>,
    frames: Res<'_, bevy::core::FrameCount>,
    mut exit: EventWriter<'_, AppExit>,
    mut reported: Local<'_, bool>,
) {
    if *reported || frames.0 == 0 {
        return;
    }
    for (window, requested) in &windows {
        let actual = UVec2::new(window.physical_width(), window.physical_height());
        if let Some(expected) = window_size_mismatch(requested.0, window.scale_factor(), actual) {
            error!(
                "the window {:?} is {}x{} physical pixels, but it asked for {}x{} ({}x{} logical \
                 at scale factor {}): the display changed its size. Under the GPU test harness, \
                 state a screen at least as large as the window.",
                window.title,
                actual.x,
                actual.y,
                expected.x,
                expected.y,
                requested.0.x,
                requested.0.y,
                window.scale_factor()
            );
            exit.send(AppExit::error());
            *reported = true;
            return;
        }
    }
}

/// The physical size a window of logical size `requested` should have at `scale_factor`, when
/// `actual` differs from it; `None` when they match.
#[must_use]
pub fn window_size_mismatch(requested: Vec2, scale_factor: f32, actual: UVec2) -> Option<UVec2> {
    let expected = (requested * scale_factor).round().as_uvec2();
    (expected != actual).then_some(expected)
}

/// Runs a graphical app and retains its original error exit reason.
///
/// A shutdown deadline diagnostic turns an otherwise successful exit into an
/// error. The plugin must be installed before this call. No exit event is consumed.
pub fn run_render_app(app: &mut App) -> AppExit {
    let Some(status) = app.world().get_resource::<ShutdownStatus>().cloned() else {
        error!("{}", RendererShutdownError::MissingRenderer);
        return AppExit::error();
    };
    let exit = app.run();
    if exit.is_success() && status.0.load(Ordering::Acquire) {
        AppExit::error()
    } else {
        exit
    }
}

/// Has every extraction end with whether the main world asks for the exit, so that the frame drawn
/// from it is known to be the last.
///
/// No system of `ExtractSchedule` can say it: Bevy hands over what was read back from the GPU there,
/// in no fixed order, and what observes that may ask for the exit.
fn note_exit_after_extraction(render: &mut SubApp) {
    let extract = render.take_extract();
    render.set_extract(move |main, render| {
        if let Some(extract) = &extract {
            extract(main, render);
        }
        // Observe all exit reasons without taking ownership from Bevy's runner.
        let is_last = !main.resource::<Events<AppExit>>().is_empty();
        render.resource_mut::<FinalRenderFrame>().0 = is_last;
    });
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn finish_final_render(
    final_frame: Res<'_, FinalRenderFrame>,
    status: Res<'_, ShutdownStatus>,
    mut cache: ResMut<'_, bevy::render::render_resource::PipelineCache>,
    device: Res<'_, RenderDevice>,
) {
    if final_frame.0 && drain_pipeline_workers(&mut cache, &device).is_err() {
        status.0.store(true, Ordering::Release);
    }
}

fn drain_pipeline_workers(
    cache: &mut bevy::render::render_resource::PipelineCache,
    device: &RenderDevice,
) -> Result<(), RendererShutdownError> {
    use bevy::render::render_resource::CachedPipelineState;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut expired = false;
    cache.process_queue();
    let workers = cache
        .pipelines()
        .filter(|pipeline| matches!(pipeline.state, CachedPipelineState::Creating(_)))
        .count();
    info!(
        workers,
        "Joining native renderer pipeline workers before shutdown"
    );
    while cache
        .pipelines()
        .any(|pipeline| matches!(pipeline.state, CachedPipelineState::Creating(_)))
    {
        if !expired && Instant::now() >= deadline {
            expired = true;
            error!(
                "{}; retaining renderer resources until native work joins",
                RendererShutdownError::PipelineDeadlineExceeded
            );
        }
        // A native compiler call cannot be force-cancelled safely. The deadline
        // diagnoses failure; it never authorizes destruction underneath a worker.
        // An external process watchdog handles a driver that never returns.
        std::thread::yield_now();
        cache.process_queue();
    }
    device.poll(Maintain::Wait);
    if expired {
        Err(RendererShutdownError::PipelineDeadlineExceeded)
    } else {
        Ok(())
    }
}

/// Joins a manually driven graphical app before normal destruction.
///
/// This consumes its render sub-app; callers must not update the app afterward.
/// Actual pipeline workers and submitted GPU work finish before resources drop.
///
/// # Errors
/// Reports missing/stopped renderer or a diagnosed worker deadline. Even after a
/// deadline, native work is joined safely before this function returns its error.
pub fn finish_rendering(app: &mut App) -> Result<(), RendererShutdownError> {
    use bevy::render::pipelined_rendering::RenderAppChannels;
    use bevy::render::render_resource::PipelineCache;
    use bevy::render::renderer::RenderDevice;
    let mut render = if let Some(mut channels) =
        app.world_mut().remove_resource::<RenderAppChannels>()
    {
        bevy::tasks::block_on(channels.recv()).ok_or(RendererShutdownError::RenderThreadStopped)?
    } else {
        app.remove_sub_app(RenderApp)
            .ok_or(RendererShutdownError::MissingRenderer)?
    };
    let device = render.world().resource::<RenderDevice>().clone();
    let result = drain_pipeline_workers(
        &mut render.world_mut().resource_mut::<PipelineCache>(),
        &device,
    );
    drop(render);
    result
}

/// The first Mesa release whose `lavapipe` finishes hex-tiled terrain with anisotropic filtering.
///
/// Before it, llvmpipe's anisotropic sampler ignores explicit gradients and `maxAnisotropy`; any
/// clamp above 1 selects that path, so a smaller window or a longer deadline does not help
/// (measurements in `docs/plans/2026-11-02-server-gate.md`).
pub const FIRST_BOUNDED_ANISOTROPY_MESA: (u32, u32) = (25, 1);

/// Extracts `(major, minor)` from `vulkaninfo --summary` text with a line such as
/// `driverInfo = Mesa 22.3.6 (LLVM 15.0.6)`, or returns `None` for any other driver.
#[must_use]
pub fn mesa_release(summary: &str) -> Option<(u32, u32)> {
    let line = summary.lines().find(|line| line.contains("driverInfo"))?;
    let (_, version) = line.split_once("Mesa ")?;
    let mut parts = version.split(['.', ' ', '-']);
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// The value of the terrain anisotropy override (`SPACE_SCUFFLE_TERRAIN_MAX_ANISOTROPY`) a
/// `lavapipe` of Mesa `release` needs: `"1"` before [`FIRST_BOUNDED_ANISOTROPY_MESA`], otherwise
/// none. An unknown release keeps the production sampler, so an affected driver fails by timeout
/// rather than quietly losing coverage. Physical GPUs never need it.
#[must_use]
pub fn lavapipe_anisotropy_override(release: Option<(u32, u32)>) -> Option<&'static str> {
    release
        .filter(|release| *release < FIRST_BOUNDED_ANISOTROPY_MESA)
        .map(|_| "1")
}

/// Returns `true` when this `vulkaninfo --summary` names a Mesa release that cannot finish a
/// frame of hex-tiled terrain with anisotropic filtering.
#[must_use]
pub fn driver_stalls_on_anisotropic_hex_tiling(summary: &str) -> bool {
    mesa_release(summary).is_some_and(|release| release < FIRST_BOUNDED_ANISOTROPY_MESA)
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct InitializeAcquiredSurfaces;

struct SurfaceInitializationNode;

impl Node for SurfaceInitializationNode {
    fn run(
        &self,
        _graph: &mut RenderGraphContext<'_>,
        context: &mut RenderContext<'_>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let windows = world.resource::<ExtractedWindows>();
        let clear = world.resource::<ClearColor>().to_linear();
        for window in windows.windows.values() {
            let Some(surface) = &window.swap_chain_texture else {
                continue;
            };
            // PERFORMANCE RATIONALE:
            // Why: Screenshot extraction replaces swap_chain_texture_view with
            // an offscreen target, which cannot consume the surface acquisition.
            // What: Create a view of this acquisition's actual native texture.
            // Trade-off: One GPU view per acquired frame; no substitute texture,
            // scratch collection, retained stale view, or device-wide idle wait.
            let view = surface.texture.create_view(&TextureViewDescriptor {
                format: Some(surface.texture.format().add_srgb_suffix()),
                ..default()
            });
            let attachments = [Some(RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(clear.into()),
                    store: StoreOp::Store,
                },
            })];
            context
                .command_encoder()
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("initialize_actual_acquired_surface"),
                    color_attachments: &attachments,
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_of_another_size_than_requested_is_a_mismatch() {
        let requested = Vec2::new(1600.0, 900.0);
        assert_eq!(
            window_size_mismatch(requested, 1.0, UVec2::new(1600, 900)),
            None
        );
        assert_eq!(
            window_size_mismatch(requested, 1.0, UVec2::new(1280, 720)),
            Some(UVec2::new(1600, 900))
        );
        assert_eq!(
            window_size_mismatch(requested, 1.0, UVec2::new(1600, 899)),
            Some(UVec2::new(1600, 900))
        );
        // A display with scale factor 2 doubles the physical size and is no mismatch.
        assert_eq!(
            window_size_mismatch(requested, 2.0, UVec2::new(3200, 1800)),
            None
        );
    }

    #[test]
    fn mesa_release_is_read_from_the_vulkaninfo_summary() {
        let summary = "\tdeviceName         = llvmpipe (LLVM 15.0.6, 256 bits)\n\
                       \tdriverInfo         = Mesa 22.3.6 (LLVM 15.0.6)\n";
        assert_eq!(mesa_release(summary), Some((22, 3)));
        assert_eq!(
            mesa_release("driverInfo = Mesa 25.2.8-0ubuntu0.24.04.4 (LLVM 20.1.2)"),
            Some((25, 2))
        );
        assert_eq!(mesa_release("driverInfo = 535.183.01"), None);
        assert_eq!(mesa_release("no driver line"), None);
    }

    #[test]
    fn only_lavapipe_before_the_sampler_rewrite_lowers_anisotropy() {
        assert_eq!(lavapipe_anisotropy_override(Some((22, 3))), Some("1"));
        assert_eq!(lavapipe_anisotropy_override(Some((25, 0))), Some("1"));
        assert_eq!(lavapipe_anisotropy_override(Some((25, 1))), None);
        assert_eq!(lavapipe_anisotropy_override(Some((26, 0))), None);
        assert_eq!(lavapipe_anisotropy_override(None), None);
        assert!(driver_stalls_on_anisotropic_hex_tiling(
            "driverInfo = Mesa 25.0.7 (LLVM 19)"
        ));
        assert!(!driver_stalls_on_anisotropic_hex_tiling(
            "driverInfo = Mesa 25.1.0 (LLVM 19)"
        ));
        assert!(!driver_stalls_on_anisotropic_hex_tiling(
            "driverInfo = 535.183.01"
        ));
    }

    /// What observes a copy from the GPU runs within the extraction, and may end the game. The frame
    /// after it must still wait for the pipeline workers: one that compiles while the process ends
    /// crashes it.
    #[test]
    fn an_exit_asked_for_during_the_extraction_makes_the_frame_the_last() -> Result<(), &'static str>
    {
        let mut app = App::new();
        let mut render = SubApp::new();
        let mut graph = RenderGraph::default();
        graph.add_node(CameraDriverLabel, bevy::render::render_graph::EmptyNode);
        render.insert_resource(graph);
        render.set_extract(|main, _| {
            if main.contains_resource::<ReadBack>() {
                main.send_event(AppExit::Success);
            }
        });
        app.insert_sub_app(RenderApp, render);
        app.add_plugins(RenderCompatibilityPlugin);
        let mut render = app.remove_sub_app(RenderApp).ok_or("no render sub-app")?;

        render.extract(app.world_mut());
        assert!(!render.world().resource::<FinalRenderFrame>().0);

        app.insert_resource(ReadBack);
        render.extract(app.world_mut());
        assert!(render.world().resource::<FinalRenderFrame>().0);
        Ok(())
    }

    #[derive(Resource)]
    struct ReadBack;

    /// Its program alone gives such a window its size, and an exit would end a network match in it.
    #[test]
    fn a_window_without_a_native_one_may_change_its_size() {
        let mut app = App::new();
        app.init_resource::<bevy::core::FrameCount>()
            .add_systems(First, record_requested_window_sizes)
            .add_systems(Last, check_window_sizes);
        app.world_mut().spawn(Window::default());
        app.update();
        app.world_mut().resource_mut::<bevy::core::FrameCount>().0 = 1;
        let mut windows = app.world_mut().query::<&mut Window>();
        let mut shown = windows.single_mut(app.world_mut());
        shown.resolution.set(640.0, 480.0);
        app.update();
        assert_eq!(app.should_exit(), None);
    }
}
