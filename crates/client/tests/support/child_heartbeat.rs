//! A heartbeat for GPU test children that can fall silent for minutes (B-262, small fixes
//! Amendment 3).
//!
//! # Responsibility
//! A windowed child that stages a scene and waits for its screenshots logs nothing between the
//! pilot's last line and its exit. When such a child runs into the harness's deadline, its log
//! cannot tell a slow child from a stuck one. This module makes the child speak while it works:
//! a plain thread prints one line to stderr every [`INTERVAL`] of wall time with
//! - the main world's frame count, stored by a system in `First`;
//! - the render world's frame count, stored by a system in `RenderSet::Cleanup`;
//! - the child's own phase, which the child stores ([`Heartbeat::set_phase`]);
//! - the battle's last published tick and whether its clock is paused, which the child stores
//!   ([`Heartbeat::set_battle`]);
//! - the main-world frame on which a still pending screenshot was requested
//!   ([`Heartbeat::screenshot_requested`], [`Heartbeat::screenshot_received`]);
//! - the number of undelivered `Screenshot` entities Bevy has extracted (marked `Capturing`) and
//!   of those it has not, sampled by the `First` system; a delivered one (marked `Captured`)
//!   is not counted.
//!
//! The three explanations of a timed-out child then read off its last lines: frames advancing
//! slowly (a load-shaped slowdown), frames advancing while one screenshot stays pending since a
//! fixed frame with its entity marked `Capturing` (a lost screenshot request), or both frame
//! counts frozen while the wall clock runs (a stalled frame). The battle's tick and clock tell a
//! child waiting on its own staging apart: a paused clock that nothing resumes, or a running one
//! whose awaited event never comes.
//!
//! # How tests use it
//! Include it with `#[path = "support/child_heartbeat.rs"]`, call [`install`] on the child's app
//! before it runs with the names of the child's phases, and use the [`Heartbeat`] resource from
//! the child's systems to report its phase and its screenshot requests.
//!
//! # Invariants
//! - The printing thread reads atomics only, so it prints while either Bevy thread is blocked.
//! - The line is formatted by the pure [`heartbeat_line`], which the including target tests.
//! - Nothing here changes what the child renders or when it exits; the thread ends with the
//!   child's process.

#![allow(clippy::expect_used, clippy::needless_pass_by_value)]

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::core::FrameCount;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Captured, Capturing, Screenshot};
use bevy::render::{Render, RenderApp, RenderSet};

/// Wall time between two heartbeat lines.
pub const INTERVAL: Duration = Duration::from_secs(10);

/// Value of the pending-screenshot atomic while no screenshot is pending. Frame counts start at
/// 0 and a child stops long before `u64::MAX` frames.
const NONE_PENDING: u64 = u64::MAX;

/// The atomics the Bevy threads write and the heartbeat thread reads.
#[derive(Debug)]
struct Pulse {
    /// Main-world frames begun (`FrameCount` at the last `First`).
    main_frame: AtomicU64,
    /// Render-world frames that reached `RenderSet::Cleanup`.
    render_frame: AtomicU64,
    /// Index into the child's phase names.
    phase: AtomicUsize,
    /// The battle's last published tick, as the child stored it.
    battle_tick: AtomicU32,
    /// Whether the battle's clock is paused, as the child stored it.
    paused: AtomicBool,
    /// Main-world frame on which the pending screenshot was requested, or [`NONE_PENDING`].
    pending_since: AtomicU64,
    /// `Screenshot` entities marked `Capturing` at the last `First`.
    capturing: AtomicU32,
    /// `Screenshot` entities not yet marked `Capturing` at the last `First`.
    waiting: AtomicU32,
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            main_frame: AtomicU64::new(0),
            render_frame: AtomicU64::new(0),
            phase: AtomicUsize::new(0),
            battle_tick: AtomicU32::new(0),
            paused: AtomicBool::new(false),
            pending_since: AtomicU64::new(NONE_PENDING),
            capturing: AtomicU32::new(0),
            waiting: AtomicU32::new(0),
        }
    }
}

/// The child's handle on its heartbeat, a resource of both the main and the render world.
#[derive(Resource, Debug, Clone, Default)]
pub struct Heartbeat(Arc<Pulse>);

impl Heartbeat {
    /// Records the child's phase as `index` into the phase names given to [`install`].
    pub fn set_phase(&self, index: usize) {
        self.0.phase.store(index, Ordering::Relaxed);
    }

    /// Records the battle's last published `tick` (simulation ticks) and whether its clock is
    /// `paused`.
    pub fn set_battle(&self, tick: u32, paused: bool) {
        self.0.battle_tick.store(tick, Ordering::Relaxed);
        self.0.paused.store(paused, Ordering::Relaxed);
    }

    /// Records that a screenshot was requested on the current main-world frame.
    pub fn screenshot_requested(&self) {
        let frame = self.0.main_frame.load(Ordering::Relaxed);
        self.0.pending_since.store(frame, Ordering::Relaxed);
    }

    /// Records that the pending screenshot was received.
    pub fn screenshot_received(&self) {
        self.0.pending_since.store(NONE_PENDING, Ordering::Relaxed);
    }

    /// Reads the atomics into a [`Sample`] taken `seconds` after [`install`], naming the phase
    /// from `phases` (`?` for an index outside it).
    fn sample(&self, seconds: u64, phases: &'static [&'static str]) -> Sample {
        let pulse = &self.0;
        let pending = pulse.pending_since.load(Ordering::Relaxed);
        Sample {
            seconds,
            main_frame: pulse.main_frame.load(Ordering::Relaxed),
            render_frame: pulse.render_frame.load(Ordering::Relaxed),
            phase: phases
                .get(pulse.phase.load(Ordering::Relaxed))
                .copied()
                .unwrap_or("?"),
            battle_tick: pulse.battle_tick.load(Ordering::Relaxed),
            paused: pulse.paused.load(Ordering::Relaxed),
            pending_since: (pending != NONE_PENDING).then_some(pending),
            capturing: pulse.capturing.load(Ordering::Relaxed),
            waiting: pulse.waiting.load(Ordering::Relaxed),
        }
    }
}

/// What one heartbeat line reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    /// Whole seconds of wall time since [`install`].
    pub seconds: u64,
    /// Main-world frames begun.
    pub main_frame: u64,
    /// Render-world frames finished.
    pub render_frame: u64,
    /// The child's phase name.
    pub phase: &'static str,
    /// The battle's last published tick, in simulation ticks.
    pub battle_tick: u32,
    /// Whether the battle's clock is paused.
    pub paused: bool,
    /// Main-world frame on which the pending screenshot was requested, if one is pending.
    pub pending_since: Option<u64>,
    /// `Screenshot` entities marked `Capturing` (extracted by the render world).
    pub capturing: u32,
    /// `Screenshot` entities not yet extracted.
    pub waiting: u32,
}

/// Formats one heartbeat line:
/// `heartbeat: <s> s, main frame <n>, render frame <m>, phase <name>, battle tick <t> paused`
/// (or `running`), `screenshot pending since frame <k>` (or `screenshot pending none`), followed
/// by the `Screenshot` entity counts.
pub fn heartbeat_line(sample: &Sample) -> String {
    let pending = sample
        .pending_since
        .map_or_else(|| "none".to_owned(), |frame| format!("since frame {frame}"));
    format!(
        "heartbeat: {} s, main frame {}, render frame {}, phase {}, battle tick {} {}, \
         screenshot pending {}, screenshot entities {} capturing / {} not extracted",
        sample.seconds,
        sample.main_frame,
        sample.render_frame,
        sample.phase,
        sample.battle_tick,
        if sample.paused { "paused" } else { "running" },
        pending,
        sample.capturing,
        sample.waiting,
    )
}

/// Installs the heartbeat's systems in `app` and its render sub-app, inserts [`Heartbeat`] in
/// both, and starts the thread that prints a line every [`INTERVAL`], naming the phase stored
/// with [`Heartbeat::set_phase`] from `phases`.
///
/// # Panics
/// When `app` has no render sub-app (a child that takes shots always renders), or when the
/// thread cannot be started.
pub fn install(app: &mut App, phases: &'static [&'static str]) {
    let heartbeat = Heartbeat::default();
    app.get_sub_app_mut(RenderApp)
        .expect("invariant: a child that takes shots has a render sub-app")
        .insert_resource(heartbeat.clone())
        .add_systems(Render, count_render_frame.in_set(RenderSet::Cleanup));
    app.insert_resource(heartbeat.clone())
        .add_systems(First, sample_main_world);
    let started = Instant::now();
    std::thread::Builder::new()
        .name("child heartbeat".to_owned())
        .spawn(move || loop {
            std::thread::sleep(INTERVAL);
            let sample = heartbeat.sample(started.elapsed().as_secs(), phases);
            eprintln!("{}", heartbeat_line(&sample));
        })
        .expect("the heartbeat thread starts");
}

/// Stores the main world's frame count and its undelivered `Screenshot` entities, extracted or
/// not. An entity Bevy has delivered (marked `Captured`, despawned in a later `First`) is not
/// counted.
fn sample_main_world(
    heartbeat: Res<'_, Heartbeat>,
    frames: Res<'_, FrameCount>,
    screenshots: Query<'_, '_, Has<Capturing>, (With<Screenshot>, Without<Captured>)>,
) {
    let pulse = &heartbeat.0;
    pulse
        .main_frame
        .store(u64::from(frames.0), Ordering::Relaxed);
    let (mut capturing, mut waiting) = (0, 0);
    for extracted in &screenshots {
        if extracted {
            capturing += 1;
        } else {
            waiting += 1;
        }
    }
    pulse.capturing.store(capturing, Ordering::Relaxed);
    pulse.waiting.store(waiting, Ordering::Relaxed);
}

/// Counts a render-world frame that reached its cleanup.
fn count_render_frame(heartbeat: Res<'_, Heartbeat>) {
    heartbeat.0.render_frame.fetch_add(1, Ordering::Relaxed);
}
