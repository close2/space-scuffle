//! The renderer never leaves a slow GPU more than a few frames behind
//! (`client::render_compatibility::FRAMES_IN_FLIGHT`).
//!
//! What a frame binds lives until the GPU has drawn it. On Windows a renderer slower than the client
//! filled Direct3D 12's 2048 sampler places that way within minutes. The child draws the default
//! battle into an offscreen canvas, where no swapchain slows the client down, gives the GPU a slow
//! copy to do in every frame, and counts the frames it has not finished.
//!
//! It asks for the physical GPU: `lavapipe` draws a frame inside its submission, so it is never behind
//! and the test does nothing there (CI). On the RX 580 the count grew with every frame before the bound.

#![allow(clippy::expect_used, clippy::panic)]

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

use bevy::math::UVec2;
use bevy::render::render_resource::{BufferDescriptor, BufferUsages, CommandEncoderDescriptor};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use client::render_compatibility::FRAMES_IN_FLIGHT;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const CHILD: &str = "frames_in_flight_child";
/// Frames drawn after the battle is ready.
const FRAMES: usize = 20;
/// Bytes of one slow copy, and how often a frame repeats it.
const COPY: u64 = 128 << 20;
const COPIES: usize = 200;

#[test]
#[ignore = "runs only as a child of the_gpu_is_never_many_frames_behind"]
fn frames_in_flight_child() {
    let mut harness =
        gpu_battle::boot_on_gpu("scenarios/default_battle.ron", UVec2::new(1280, 720));
    gpu_battle::ready(&mut harness);
    let queue = harness.app.world().resource::<RenderQueue>().clone();
    let device = harness.app.world().resource::<RenderDevice>().clone();
    let buffer = |usage| {
        device.create_buffer(&BufferDescriptor {
            label: Some("slow copy"),
            size: COPY,
            usage,
            mapped_at_creation: false,
        })
    };
    let (from, to) = (
        buffer(BufferUsages::COPY_SRC),
        buffer(BufferUsages::COPY_DST),
    );
    let drawn = Arc::new(AtomicUsize::new(0));
    let mut most = 0;
    for frame in 1..=FRAMES {
        let mut slow = device.create_command_encoder(&CommandEncoderDescriptor::default());
        for _ in 0..COPIES {
            slow.copy_buffer_to_buffer(&from, 0, &to, 0, COPY);
        }
        queue.submit([slow.finish()]);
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
    let binary = std::env::current_exe().expect("this test binary's path");
    let mut command = gpu_run::physical_gpu_command(&binary);
    command.args(["--ignored", "--exact", "--nocapture", CHILD]);
    let driver = command.driver().expect("a rendering child has a driver");
    if gpu_run::measures_nothing(gpu_run::GpuUse::Physical, driver) {
        println!("not run: {} draws inside its submissions", driver.name());
        return;
    }
    // `boot_on_gpu` compares its driver with the one its own process would select.
    command.env(gpu_run::DRIVER_VAR, driver.name());
    command.run("frames in flight");
}
