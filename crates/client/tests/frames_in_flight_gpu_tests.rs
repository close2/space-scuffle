//! The renderer never leaves a slow GPU more than a few frames behind
//! (`client::render_compatibility::FRAMES_IN_FLIGHT`).
//!
//! What a frame binds lives until the GPU has drawn it. On Windows a renderer slower than the client
//! filled Direct3D 12's 2048 sampler places that way within minutes. The child draws the default
//! battle into an offscreen canvas, where no swapchain slows the client down, and counts the frames
//! the GPU has not drawn yet.

#![allow(clippy::expect_used, clippy::panic)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;
#[allow(
    dead_code,
    clippy::cast_precision_loss,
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

use bevy::math::UVec2;
use bevy::render::renderer::RenderQueue;
use client::render_compatibility::FRAMES_IN_FLIGHT;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const CHILD: &str = "frames_in_flight_child";
/// Frames drawn after the battle is ready.
const FRAMES: usize = 40;

#[test]
#[ignore = "runs only as a child of the_gpu_is_never_many_frames_behind"]
fn frames_in_flight_child() {
    let mut harness =
        gpu_battle::boot_on_gpu("scenarios/default_battle.ron", UVec2::new(1280, 720));
    gpu_battle::ready(&mut harness);
    let queue = harness.app.world().resource::<RenderQueue>().clone();
    let drawn = Arc::new(AtomicUsize::new(0));
    let mut most = 0;
    for frame in 1..=FRAMES {
        harness.step(1);
        let counter = Arc::clone(&drawn);
        queue.on_submitted_work_done(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        most = most.max(frame - drawn.load(Ordering::Relaxed));
    }
    println!("at most {most} frames waited for the GPU");
    // The frame just submitted, and one the pipelined renderer may be submitting meanwhile.
    assert!(
        most <= FRAMES_IN_FLIGHT + 2,
        "{most} frames waited for the GPU"
    );
}

#[test]
fn the_gpu_is_never_many_frames_behind() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    gpu_run::run_offscreen_test_child(CHILD, "frames in flight");
}
