//! The flipbook clock: one presentation time shared by every flipbook, and the integer function
//! that turns it into an atlas layer on the GPU and on the CPU alike.
//!
//! # Responsibility
//! This module owns how a bubble's flipbook advances with time (plan
//! `docs/plans/2026-11-04-battle-flipbook-animation.md`, decisions D-1 to D-3 and D-6):
//! - [`FlipbookClock`] is the presented time in the main world, in [`CLOCK_UNITS_PER_TICK`] units
//!   per simulation tick.
//! - [`FLIPBOOK_CLOCK_BUFFER`] is one 16-byte storage buffer, bound at `@group(2) @binding(3)` of
//!   every [`BubbleDomeMaterial`](crate::bubble_shader::BubbleDomeMaterial). During extraction,
//!   [`upload_flipbook_clock_system`] writes the clock into it in place.
//! - [`FlipbookLanes`] are the per-bubble values packed into `BubbleUniformGpu`. They describe what
//!   the bubble is doing (which slice, how long one cycle lasts, where the cycle starts) and never
//!   the current time, so a material changes only when the action changes.
//! - [`flipbook_sample`] is the Rust mirror of `flipbook_select` in `assets/shaders/bubble_dome.wgsl`.
//! - The battle's side (WP5, D-5 and D-8): [`update_flipbook_clock_system`] is the only writer of
//!   the clock, [`displayed_action`] says what a bubble shows, [`FlipbookPhase`] remembers since
//!   when, and [`battle_uniform`] packs a live bubble's lanes from its presented record.
//! - Mode atlases (plan `docs/plans/2026-11-09-effect-visualization.md` WP13): [`shown_stance`]
//!   says whether a bubble shows its default atlas, the atlas of the mode it is in, or a morph of
//!   a mode atlas while the simulation channels a mode switch; a morph plays once over the
//!   channel's nominal ticks ([`ShownStance`]).
//! - Damaged clips (plan `docs/plans/2026-12-16-damaged-media-state.md`, D-3 and D-4):
//!   [`damaged_look`] latches a bubble on its life fraction with the hysteresis of
//!   [`DamagedLook`], [`FlipbookPhase`] keeps the latch and whether the shown slice is the
//!   damaged variant ([`shows_damaged`]), and [`battle_lanes`] and [`scene_lanes_shown`] play
//!   that variant ([`shown_slice`]) or, when the atlas lacks it, the undamaged slice.
//! - The scenes without a battle (WP6, D-9): [`scene_lanes`] packs the lanes of the Lab preview,
//!   the inspector portrait and the swarm, on the same clock, which those scenes read as
//!   [`elapsed_clock`] of Bevy's time.
//!
//! # How it fits
//! The main world sets the clock once per frame; the GPU computes each bubble's layer from the
//! clock and the bubble's lanes. Nothing per bubble is written while time passes, so the asset
//! pipeline prepares no material and no buffer for animation alone (plan section 2.4).
//!
//! # Invariants
//! - Frame selection is integer arithmetic on `u32` with wrapping addition, subtraction and
//!   multiplication, the semantics of WGSL's `u32`. The Rust mirror and every GPU driver therefore
//!   pick the same layer at every frame boundary.
//! - The clock wraps after 2³² units, 46.6 hours of game time at 25 ticks per second. A loop
//!   glitches once at that wrap; this is documented, not handled.
//! - The clock buffer asset is created once at plugin build and never modified, so no prepared
//!   material ever holds a stale buffer (a modified `ShaderStorageBuffer` gets a new GPU buffer).
//! - In the battle the clock is presented simulation time: a paused battle's frames leave it
//!   unchanged, and it advances by game time at every battle speed. It depends on ticks only, so
//!   a capture that steps one tick per frame is reproducible.
//! - A battle bubble's lanes depend on its presented record and its [`FlipbookPhase`] only, never
//!   on the clock: Attack (with or without a swing), Constructing and morph lanes come from the
//!   record alone, and a free loop's lanes are constant while its action lasts.
//! - The lanes constructors guarantee `count >= 1`, `period >= 1`, `offset < period` and
//!   `period · count < 2³²`, so the arithmetic of a constructed lane never wraps except in the clock.

use std::time::Duration;

use asset_baker::manifest::{ActionSlice, FlipbookAtlasMeta, Morph};
use bevy::prelude::*;
use bevy::render::render_asset::{RenderAssetUsages, RenderAssets};
use bevy::render::render_resource::BufferUsages;
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::{GpuShaderStorageBuffer, ShaderStorageBuffer};
use bevy::render::{Extract, ExtractSchedule, RenderApp};
use sim_types::{AnimState, AttackSwing, BubbleRenderInstance, ResourceKind, Tick};

use crate::battle_pipeline::session::BattleSession;
use crate::bubble_look::StillTrack;
use crate::bubble_shader::{AtlasStance, BubbleUniformGpu};
use crate::damaged_look::DamagedLook;
use crate::held_action::ActionHold;
use crate::lab_ui::{LabState, LabTab};
use crate::player_presentation::PlayerStyle;

/// Clock units in one simulation tick: the clock counts 1/1024 tick, 39.06 µs of game time at
/// 25 ticks per second.
pub const CLOCK_UNITS_PER_TICK: u32 = 1024;

/// Fixed id of the shared clock storage buffer that every bubble material binds.
///
/// The handle is weak: the asset is inserted under this id at plugin build and is never removed,
/// because no strong handle exists whose drop could remove it.
pub const FLIPBOOK_CLOCK_BUFFER: Handle<ShaderStorageBuffer> =
    Handle::weak_from_u128(0x0b5c_7a1e_f11b_0c10_c4b0_0f5e_ed10_2026);

/// Presented time of the flipbooks, in [`CLOCK_UNITS_PER_TICK`] units per simulation tick.
///
/// The battle writes the presented simulation instant here; scenes without a battle write their
/// own elapsed time in the same unit. The value wraps (see the module invariants).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlipbookClock {
    /// Presented time in clock units.
    pub now: u32,
}

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::render::render_resource::ShaderType;

    /// Contents of the clock storage buffer, matching `struct FlipbookClock` in `bubble_dome.wgsl`.
    // PERFORMANCE RATIONALE:
    // Why: The buffer is written with `Queue::write_buffer` from these exact bytes, bypassing
    // `encase`, so its layout must be fixed by the type itself.
    // What: Four `u32` lanes, 16 bytes, `repr(C)`: the clock and three explicit padding lanes
    // that round the buffer up to one 16-byte row.
    // Trade-off: Twelve unused bytes in exchange for a layout that `bytemuck` and `encase`
    // provably agree on (tested below).
    #[repr(C)]
    #[derive(
        Debug, Clone, Copy, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable, ShaderType,
    )]
    pub struct FlipbookClockGpu {
        /// Presented time in clock units.
        pub now: u32,
        /// Padding to 16 bytes; always zero.
        pub pad0: u32,
        /// Padding to 16 bytes; always zero.
        pub pad1: u32,
        /// Padding to 16 bytes; always zero.
        pub pad2: u32,
    }
}
pub use gpu_layout::FlipbookClockGpu;

impl FlipbookClockGpu {
    /// The buffer contents that present time `now`, in clock units.
    #[must_use]
    pub const fn new(now: u32) -> Self {
        Self {
            now,
            pad0: 0,
            pad1: 0,
            pad2: 0,
        }
    }
}

/// How a bubble's lanes turn the clock into a layer. Stored in bits 0 and 1 of `anim_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum FlipbookMode {
    /// Always the layer `base`.
    Fixed = 0,
    /// Cycles through `count` layers once per `period`.
    Loop = 1,
    /// Plays the `count` layers once over `period`, then holds the last.
    OnceHold = 2,
    /// Plays the `count` layers once over `period`, then shows `base` again.
    Once = 3,
}

impl FlipbookMode {
    /// Bits of `anim_mode` that hold the mode.
    pub const MASK: u32 = 0b11;

    /// The mode stored in the low bits of `anim_mode`. Every value maps to a mode.
    #[must_use]
    pub const fn from_bits(anim_mode: u32) -> Self {
        match anim_mode & Self::MASK {
            0 => Self::Fixed,
            1 => Self::Loop,
            2 => Self::OnceHold,
            _ => Self::Once,
        }
    }
}

/// Bit of `anim_mode` that asks for blending between consecutive layers of a slice, in every mode
/// but [`FlipbookMode::Fixed`] (plan `2026-12-16-flipbook-media-memory.md` D-8). The shader blends
/// only when the material's `FLAG_FRAME_BLEND` feature flag is also set.
pub const ANIM_BLEND_BIT: u32 = 1 << 2;

/// Bit of `anim_mode` that keeps a blending [`FlipbookMode::Loop`] from blending its last layer
/// into its first: the loop replays a one-shot clip (a sustained attack swing), whose last frame
/// does not lead into its first (D-8). Once and hold modes never blend past the last layer, with
/// or without it.
pub const ANIM_NO_WRAP_BIT: u32 = 1 << 3;

/// How a looping slice blends consecutive layers (D-6 of the battle-flipbook plan, D-8 of the
/// media-memory plan).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopBlend {
    /// No blending: each layer shows unmixed for its whole step.
    Off,
    /// Blend toward the next layer, and from the last layer into the first: a looping clip.
    Wrap,
    /// Blend toward the next layer, never past the last: a one-shot clip replayed as a loop.
    ToLast,
}

impl LoopBlend {
    /// The blend of a slice whose manifest says it loops (`looping`) or is a one-shot clip.
    #[must_use]
    pub const fn for_slice(looping: bool) -> Self {
        if looping {
            Self::Wrap
        } else {
            Self::ToLast
        }
    }

    /// The `anim_mode` bits of this blend ([`ANIM_BLEND_BIT`], [`ANIM_NO_WRAP_BIT`]).
    #[must_use]
    pub const fn mode_bits(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Wrap => ANIM_BLEND_BIT,
            Self::ToLast => ANIM_BLEND_BIT | ANIM_NO_WRAP_BIT,
        }
    }
}

/// Why a slice cannot be played by the flipbook clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FlipbookLanesError {
    /// The slice has no frames.
    #[error("a flipbook slice needs at least one frame")]
    NoFrames,
    /// The slice lasts no time.
    #[error("a flipbook slice needs a period of at least one clock unit")]
    ZeroPeriod,
    /// `period · count` does not fit in `u32`, so the integer frame function would wrap.
    #[error(
        "a period of {period} clock units over {count} frames exceeds the u32 frame arithmetic"
    )]
    TooLong {
        /// Period in clock units.
        period: u32,
        /// Frames in the slice.
        count: u32,
    },
    /// The slice's last layer is beyond `u32`.
    #[error("a slice of {count} frames starting at layer {base} ends beyond u32")]
    LayerOverflow {
        /// First layer of the slice.
        base: u32,
        /// Frames in the slice.
        count: u32,
    },
}

/// A validated run of atlas layers and the clock time one pass over them takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlipbookSpan {
    base: u32,
    count: u32,
    period: u32,
}

impl FlipbookSpan {
    /// The span of `count` layers from layer `base`, one pass lasting `period` clock units.
    ///
    /// # Errors
    /// [`FlipbookLanesError`] when `count` or `period` is zero, when `period · count` does not fit
    /// in `u32` (a slice of 128 frames may last up to 32 767 ticks), or when the last layer does
    /// not fit in `u32`.
    pub fn new(base: u32, count: u32, period: u32) -> Result<Self, FlipbookLanesError> {
        if count == 0 {
            return Err(FlipbookLanesError::NoFrames);
        }
        if period == 0 {
            return Err(FlipbookLanesError::ZeroPeriod);
        }
        if period.checked_mul(count).is_none() {
            return Err(FlipbookLanesError::TooLong { period, count });
        }
        if base.checked_add(count - 1).is_none() {
            return Err(FlipbookLanesError::LayerOverflow { base, count });
        }
        Ok(Self {
            base,
            count,
            period,
        })
    }

    /// First atlas layer of the span.
    #[must_use]
    pub const fn base(&self) -> u32 {
        self.base
    }

    /// Layers in the span (at least one).
    #[must_use]
    pub const fn count(&self) -> u32 {
        self.count
    }

    /// Clock units of one pass over the span (at least one).
    #[must_use]
    pub const fn period(&self) -> u32 {
        self.period
    }
}

/// The per-bubble flipbook lanes of `BubbleUniformGpu`, which change only with the action.
///
/// Every field is a raw uniform lane, so any value is a valid input to [`flipbook_sample`]; the
/// constructors guarantee the ranges stated in the module invariants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlipbookLanes {
    /// Clock time at which `elapsed = 0`, in clock units (`anim_origin`).
    pub origin: u32,
    /// First atlas layer of the slice (`frame_base`).
    pub base: u32,
    /// Clock units of one pass over the slice (`anim_period`).
    pub period: u32,
    /// Layers in the slice (`frame_count`).
    pub count: u32,
    /// [`FlipbookMode`] in bits 0 and 1, [`ANIM_BLEND_BIT`] in bit 2 and [`ANIM_NO_WRAP_BIT`] in
    /// bit 3 (`anim_mode`).
    pub mode: u32,
    /// Phase added to a loop's elapsed time, in clock units, below `period` (`anim_offset`).
    pub offset: u32,
}

impl FlipbookLanes {
    /// Lanes that always show atlas layer `layer`.
    #[must_use]
    pub const fn fixed(layer: u32) -> Self {
        Self {
            origin: 0,
            base: layer,
            period: 0,
            count: 0,
            mode: FlipbookMode::Fixed as u32,
            offset: 0,
        }
    }

    /// Lanes that loop over `span` with its first layer starting at clock time `phase_zero_at`.
    ///
    /// The lanes are canonical: the origin is 0 and the start is folded into the offset
    /// `(−phase_zero_at) mod period`, so two calls for the same loop phase give equal lanes even
    /// when their starts differ by whole periods. `blend` says how consecutive layers blend.
    #[must_use]
    pub const fn looping(span: FlipbookSpan, phase_zero_at: u32, blend: LoopBlend) -> Self {
        let period = span.period;
        let offset = (period - phase_zero_at % period) % period;
        Self {
            origin: 0,
            base: span.base,
            period,
            count: span.count,
            mode: FlipbookMode::Loop as u32 | blend.mode_bits(),
            offset,
        }
    }

    /// Lanes that play `span` once from clock time `started_at`, then hold the last layer
    /// (`hold_last`) or return to the first. `blend` mixes each layer toward the next by the
    /// sub-frame time, never past the last layer (D-8).
    #[must_use]
    pub const fn once(span: FlipbookSpan, started_at: u32, hold_last: bool, blend: bool) -> Self {
        let mode = if hold_last {
            FlipbookMode::OnceHold
        } else {
            FlipbookMode::Once
        };
        Self {
            origin: started_at,
            base: span.base,
            period: span.period,
            count: span.count,
            mode: mode as u32 | if blend { ANIM_BLEND_BIT } else { 0 },
            offset: 0,
        }
    }
}

/// The layers and blend weight that a bubble shows at one clock time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlipbookSample {
    /// Atlas layer shown.
    pub layer: u32,
    /// Layer blended in: the next layer of blending lanes, else `layer`.
    pub next_layer: u32,
    /// Numerator of the weight of `next_layer`; zero when nothing is blended in.
    pub blend_numerator: u32,
    /// Denominator of the weight of `next_layer`: the lanes' period when they blend
    /// ([`ANIM_BLEND_BIT`]), zero otherwise.
    pub blend_denominator: u32,
}

impl FlipbookSample {
    /// Weight of `next_layer` in `[0, 1)`, converted to `f32` once, as the shader does.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "the shader performs the same u32 to f32 conversion; parity, not precision, matters"
    )]
    pub fn blend_weight(&self) -> f32 {
        if self.blend_denominator == 0 {
            0.0
        } else {
            self.blend_numerator as f32 / self.blend_denominator as f32
        }
    }
}

/// The layers a bubble with `lanes` shows at clock time `now`: the Rust mirror of
/// `flipbook_select` in `bubble_dome.wgsl`, operation for operation.
///
/// With `e = now −% origin` (wrapping):
///
/// | mode | layer |
/// |---|---|
/// | `Fixed` | `base` |
/// | `Loop` | `base + (((e % period) + offset) % period) · count / period` |
/// | `OnceHold` | `base + min(e, period − 1) · count / period` |
/// | `Once` | as `OnceHold` while `e < period`, then `base` |
///
/// Lanes with [`ANIM_BLEND_BIT`] in any mode but `Fixed` blend (D-8): the weight denominator is
/// the period, and with `scaled = phase · count` (a loop) or `e · count` (a pass under way),
/// the next layer is the one after `layer` with weight `(scaled % period) / period`.
///
/// | blending lanes | next layer and weight |
/// |---|---|
/// | `Loop`, not the last layer | the next layer, by the sub-frame time |
/// | `Loop`, last layer | the first layer by the sub-frame time; with [`ANIM_NO_WRAP_BIT`], none (weight 0) |
/// | `Once`/`OnceHold` while `e < period`, not the last layer | the next layer, by the sub-frame time |
/// | `Once`/`OnceHold` on the last layer, after the pass or holding | none (weight 0) |
///
/// "None" means `next_layer = layer` and a zero numerator over the period, so the shader's weight
/// is exactly 0 and never 0/0. Lanes with no period or no frames show `base`. Every operation is
/// the wrapping `u32` arithmetic of WGSL.
#[must_use]
pub const fn flipbook_sample(now: u32, lanes: &FlipbookLanes) -> FlipbookSample {
    let (period, count) = (lanes.period, lanes.count);
    let mode = FlipbookMode::from_bits(lanes.mode);
    let blend = lanes.mode & ANIM_BLEND_BIT != 0;
    let mut sample = FlipbookSample {
        layer: lanes.base,
        next_layer: lanes.base,
        blend_numerator: 0,
        blend_denominator: 0,
    };
    if matches!(mode, FlipbookMode::Fixed) || period == 0 || count == 0 {
        return sample;
    }
    if blend {
        sample.blend_denominator = period;
    }
    let elapsed = now.wrapping_sub(lanes.origin);
    let (scaled, may_blend) = match mode {
        FlipbookMode::Loop => (
            ((elapsed % period).wrapping_add(lanes.offset) % period).wrapping_mul(count),
            true,
        ),
        FlipbookMode::Once if elapsed >= period => return sample,
        FlipbookMode::Fixed | FlipbookMode::OnceHold | FlipbookMode::Once => {
            let clamped = if elapsed < period - 1 {
                elapsed
            } else {
                period - 1
            };
            (clamped.wrapping_mul(count), elapsed < period)
        }
    };
    let step = scaled / period;
    sample.layer = lanes.base.wrapping_add(step);
    sample.next_layer = sample.layer;
    if !blend || !may_blend {
        return sample;
    }
    let next = step.wrapping_add(1);
    if next < count {
        sample.next_layer = lanes.base.wrapping_add(next);
        sample.blend_numerator = scaled % period;
    } else if matches!(mode, FlipbookMode::Loop) && lanes.mode & ANIM_NO_WRAP_BIT == 0 {
        sample.next_layer = lanes.base;
        sample.blend_numerator = scaled % period;
    }
    sample
}

/// The atlas layer a bubble with `lanes` shows at clock time `now` (see [`flipbook_sample`]).
#[must_use]
pub const fn flipbook_layer(now: u32, lanes: &FlipbookLanes) -> u32 {
    flipbook_sample(now, lanes).layer
}

/// Registers the clock resource, the shared clock buffer and its upload during extraction.
///
/// Added by [`BubbleDomeMaterialPlugin`](crate::bubble_shader::BubbleDomeMaterialPlugin), so no
/// app can draw a bubble material without its clock binding.
pub struct FlipbookClockPlugin;

impl Plugin for FlipbookClockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlipbookClock>();
        // A headless app has no storage buffer assets and nothing to draw.
        if let Some(mut buffers) = app
            .world_mut()
            .get_resource_mut::<Assets<ShaderStorageBuffer>>()
        {
            buffers.insert(FLIPBOOK_CLOCK_BUFFER.id(), clock_buffer_asset());
        }
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(ExtractSchedule, upload_flipbook_clock_system);
        }
    }
}

/// The clock buffer asset: the default clock, writable in place by the render queue.
fn clock_buffer_asset() -> ShaderStorageBuffer {
    let initial = FlipbookClockGpu::new(FlipbookClock::default().now);
    let mut buffer =
        ShaderStorageBuffer::new(bytemuck::bytes_of(&initial), RenderAssetUsages::default());
    buffer.buffer_description.label = Some("flipbook_clock");
    buffer.buffer_description.usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    buffer
}

/// Writes the main world's [`FlipbookClock`] into the shared clock buffer when it changed.
///
/// Runs in the render app's `ExtractSchedule`. Until the buffer is prepared it retries every
/// frame; the buffer starts with the default clock, so nothing is lost meanwhile.
// PERFORMANCE RATIONALE:
// Why: Modifying the `ShaderStorageBuffer` asset would create a new GPU buffer, and every bubble
// material prepared earlier would keep binding the old one (plan section 2.4).
// What: Extraction writes the 16 bytes straight into the existing buffer with
// `Queue::write_buffer`, at most once per frame and only when the clock moved.
// Trade-off: The asset's CPU copy keeps the initial clock and no longer describes the GPU buffer.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(crate) fn upload_flipbook_clock_system(
    clock: Extract<'_, '_, Res<'_, FlipbookClock>>,
    buffers: Res<'_, RenderAssets<GpuShaderStorageBuffer>>,
    queue: Res<'_, RenderQueue>,
    mut uploaded: Local<'_, FlipbookClock>,
) {
    if **clock == *uploaded {
        return;
    }
    // The buffer is prepared after the first extraction, so absence here is a normal wait.
    let Some(gpu) = buffers.get(FLIPBOOK_CLOCK_BUFFER.id()) else {
        return;
    };
    queue.write_buffer(
        &gpu.buffer,
        0,
        bytemuck::bytes_of(&FlipbookClockGpu::new(clock.now)),
    );
    *uploaded = **clock;
}

// --- The battle's clock and display rules (WP5, D-1, D-5, D-8) -----------------------------------

/// Simulation ticks per second of game time (the 25 Hz contract of `battle_pipeline::clock`).
const TICKS_PER_SECOND: u64 = 25;

/// Milliseconds of game time in one simulation tick (1000 / 25).
const MILLISECONDS_PER_TICK: u64 = 1000 / TICKS_PER_SECOND;

/// Clock units in one second of game time: 25 ticks of [`CLOCK_UNITS_PER_TICK`].
const CLOCK_UNITS_PER_SECOND: u64 = TICKS_PER_SECOND * CLOCK_UNITS_PER_TICK as u64;

/// The clock time of a presented battle instant: `tick · 1024 + ⌊fraction · 1024⌋`, wrapping.
///
/// `tick` is the presented record's simulation tick and `fraction` the interpolation towards the
/// next one, in `[0, 1)` (anything else is clamped into it). The result wraps with the clock.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "1024 is exact in f32, and the sub-tick part is clamped to 0..=1023 before the \
              conversion"
)]
pub fn presented_clock(tick: Tick, fraction: f32) -> u32 {
    let units = CLOCK_UNITS_PER_TICK as f32;
    let sub_tick = (fraction * units).floor().clamp(0.0, units - 1.0) as u32;
    tick.0
        .wrapping_mul(CLOCK_UNITS_PER_TICK)
        .wrapping_add(sub_tick)
}

/// The clock time of a scene without a battle, from Bevy's elapsed time: 25 · 1024 units per
/// second, wrapping (D-1).
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the clock keeps the low 32 bits by design: it wraps after 46.6 hours"
)]
pub fn elapsed_clock(elapsed: Duration) -> u32 {
    let units = elapsed.as_nanos() * u128::from(CLOCK_UNITS_PER_SECOND) / 1_000_000_000;
    units as u32
}

/// The single writer of [`FlipbookClock`] (D-8).
///
/// On the Live Battle tab the clock is the presented simulation instant
/// ([`BattleFrameState::presented_instant`](crate::battle_pipeline::timeline::BattleFrameState::presented_instant)):
/// it stands still while the battle is paused and runs at the battle's speed. Until the
/// session is ready it keeps its value. On every other tab it is Bevy's elapsed time.
///
/// Runs in `BattleSet::PreparePresentation` after the tick driver and before
/// `sync_live_battle_system`, so a frame's lanes and its clock describe the same instant.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_flipbook_clock_system(
    lab: Res<'_, LabState>,
    session: Res<'_, BattleSession>,
    time: Res<'_, Time>,
    mut clock: ResMut<'_, FlipbookClock>,
) {
    let now = if lab.current_tab == LabTab::LiveBattle {
        if !session.is_ready() {
            return;
        }
        let (tick, fraction) = session.frames.presented_instant();
        presented_clock(tick, fraction)
    } else {
        elapsed_clock(time.elapsed())
    };
    clock.set_if_neq(FlipbookClock { now });
}

/// The displayed action of one live battle bubble, the presented tick at which it began, and
/// whether the bubble is in its damaged look.
///
/// Inserted with the bubble and mutated in place by `sync_live_battle_system` only (D-8). Free
/// loops (Idle, Walk, Cast) restart from their first layer at `since` (D-5); Attack and
/// Constructing take their timing from the record and ignore `since`.
///
/// `damaged` is the damaged-look latch ([`damaged_look`]; plan
/// `2026-12-16-damaged-media-state.md`, D-4), kept whether or not the shown state has a damaged
/// clip, so a damaged unit that stops walking shows its damaged Idle at once. `shows_damaged`
/// says whether the shown slice is the damaged variant ([`shows_damaged`]); `since` restarts when
/// it changes, as when the action does, and a latch change on a state without a damaged clip
/// restarts nothing.
// PERFORMANCE RATIONALE:
// Why: Recomputing a loop's start from the record each frame is impossible (the record carries
// no start), and inserting a component per change would queue a command and an archetype move.
// The damaged latch needs the previous frame's state for its hysteresis, which the record lacks
// too.
// What: The phase is spawned with the bubble and overwritten in place with `set_if_neq`, so a
// frame on which no action, stance or latch changes writes nothing and flags nothing as changed.
// Trade-off: One more component on every live bubble, about forty bytes of state the
// snapshot lacks.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlipbookPhase {
    /// What the bubble shows: [`displayed_action`], a moment longer where `hold` says so.
    pub action: AnimState,
    /// What holds the action.
    pub hold: ActionHold,
    /// Which atlas, or which morph of a mode atlas, the bubble shows ([`shown_stance`]).
    pub stance: ShownStance,
    /// Presented simulation tick at which `action` (in `stance`, damaged or not) began to show.
    pub since: Tick,
    /// The damaged-look latch of the bubble's life fraction ([`damaged_look`]).
    pub damaged: bool,
    /// Whether the shown slice is the damaged variant of `action` ([`shows_damaged`]).
    pub shows_damaged: bool,
    /// What the bubble has shown in a look with a still picture; kept in every look, so a switch
    /// repeats no blink.
    pub still: StillTrack,
}

impl FlipbookPhase {
    /// An undamaged phase that begins `action` of the default atlas at the presented tick `tick`.
    #[must_use]
    pub const fn new(action: AnimState, tick: Tick) -> Self {
        Self::in_stance(action, ShownStance::Default, tick)
    }

    /// An undamaged phase that begins `action` in `stance` at the presented tick `tick`.
    #[must_use]
    pub const fn in_stance(action: AnimState, stance: ShownStance, tick: Tick) -> Self {
        Self::shown(action, stance, ShownDamage::UNDAMAGED, tick)
    }

    /// A phase that begins `action` in `stance` with the damaged look `damage` at the presented
    /// tick `tick`.
    #[must_use]
    pub const fn shown(
        action: AnimState,
        stance: ShownStance,
        damage: ShownDamage,
        tick: Tick,
    ) -> Self {
        Self {
            action,
            stance,
            since: tick,
            damaged: damage.latched,
            shows_damaged: damage.shown,
            hold: ActionHold::NEW,
            still: StillTrack::NEW,
        }
    }

    /// The undamaged phase after the bubble shows `action` of the default atlas at the
    /// presented tick `tick`: unchanged while the action lasts, restarted at `tick` when it
    /// changes.
    #[must_use]
    pub fn observed(self, action: AnimState, tick: Tick) -> Self {
        self.observed_in(action, ShownStance::Default, tick)
    }

    /// The undamaged phase after the bubble shows `action` in `stance` at the presented tick
    /// `tick`: unchanged while both last, restarted at `tick` when either changes.
    #[must_use]
    pub fn observed_in(self, action: AnimState, stance: ShownStance, tick: Tick) -> Self {
        self.observed_shown(action, stance, ShownDamage::UNDAMAGED, tick)
    }

    /// The phase after the bubble shows `action` in `stance` with the damaged look `damage` at
    /// the presented tick `tick`: `since` is kept while the action, the stance and the shown
    /// slice (`damage.shown`) last, and restarts at `tick` when any of them changes; the latch
    /// is always `damage.latched`. A change of the load alone
    /// ([`ShownStance::changes_only_load`]) keeps `since` too: the clip of the same action goes
    /// on at the same time in the other atlas, so a worker's stride does not jump when it takes
    /// or delivers its load.
    #[must_use]
    pub fn observed_shown(
        self,
        action: AnimState,
        stance: ShownStance,
        damage: ShownDamage,
        tick: Tick,
    ) -> Self {
        if self.action == action && self.stance == stance && self.shows_damaged == damage.shown {
            Self {
                damaged: damage.latched,
                ..self
            }
        } else if self.action == action && self.stance.changes_only_load(stance) {
            Self {
                hold: self.hold,
                still: self.still,
                ..Self::shown(action, stance, damage, self.since)
            }
        } else {
            Self {
                hold: self.hold,
                still: self.still,
                ..Self::shown(action, stance, damage, tick)
            }
        }
    }
}

/// A bubble's damaged look on one frame: its latch and whether its shown slice is the damaged
/// variant (plan `2026-12-16-damaged-media-state.md`, D-3 and D-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShownDamage {
    /// The latch ([`damaged_look`]).
    pub latched: bool,
    /// Whether the shown slice is the damaged variant ([`shows_damaged`]).
    pub shown: bool,
}

impl ShownDamage {
    /// No damaged look: unlatched, the undamaged slice.
    pub const UNDAMAGED: Self = Self {
        latched: false,
        shown: false,
    };

    /// The damaged look of a bubble showing `action` of `meta` with the latch `latched`.
    #[must_use]
    pub fn of(meta: Option<&FlipbookAtlasMeta>, action: AnimState, latched: bool) -> Self {
        Self {
            latched,
            shown: shows_damaged(meta, action, latched),
        }
    }
}

/// The damaged-look latch of a bubble whose life fraction is `ratio` (plan
/// `2026-12-16-damaged-media-state.md`, D-4), with `rule`'s hysteresis band:
///
/// | `previous` | result |
/// |---|---|
/// | `None` (a new bubble) | `ratio < enter_below` |
/// | `Some(false)` | `ratio < enter_below` |
/// | `Some(true)` | `ratio < leave_at` (it unlatches at `leave_at` or above) |
///
/// `ratio` is `BubbleRenderInstance::damage_look_ratio` (life over maximum life; on a
/// foundation its damage only), the value the dome's crack look reads. A NaN ratio compares
/// false: it never latches a bubble and never unlatches one.
#[must_use]
pub fn damaged_look(previous: Option<bool>, ratio: f32, rule: &DamagedLook) -> bool {
    if previous == Some(true) {
        ratio < rule.leave_at || ratio.is_nan()
    } else {
        ratio < rule.enter_below
    }
}

/// Whether a bubble showing `action` of `meta` with the damaged-look latch `latched` shows the
/// damaged variant of its slice: only when it is latched and the atlas has a damaged slice of
/// `action` (D-3). Otherwise it shows the undamaged slice, as when no damaged clip exists.
#[must_use]
pub fn shows_damaged(meta: Option<&FlipbookAtlasMeta>, action: AnimState, latched: bool) -> bool {
    latched && meta.is_some_and(|meta| meta.damaged.contains_key(&action))
}

/// The slice of `meta` a bubble showing `action` plays: its damaged variant when
/// `shows_damaged`, else its undamaged slice; `None` when the atlas lacks it.
#[must_use]
pub fn shown_slice(
    meta: &FlipbookAtlasMeta,
    action: AnimState,
    shows_damaged: bool,
) -> Option<&ActionSlice> {
    if shows_damaged {
        meta.damaged.get(&action)
    } else {
        meta.actions.get(&action)
    }
}

/// Which atlas a battle bubble shows, and whether it plays a morph of it (plan
/// `2026-11-09-effect-visualization.md` WP13). Each mode is named by its index in the
/// archetype's `modes`, as [`sim_types::StanceView`] publishes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShownStance {
    /// The default atlas: the default stance, or a mode without a mode atlas.
    #[default]
    Default,
    /// The atlas of the mode the unit is in.
    Mode(u8),
    /// The enter morph of a mode's atlas, while the unit channels into the mode.
    Enter(u8),
    /// The leave morph of a mode's atlas, while the unit channels out of the mode.
    Leave(u8),
    /// The loaded atlas of the kind of resource the unit carries, in its default stance.
    Loaded(ResourceKind),
}

impl ShownStance {
    /// The mode or load whose atlas is shown, or `None` for the default atlas.
    #[must_use]
    pub const fn atlas(self) -> Option<AtlasStance> {
        match self {
            Self::Default => None,
            Self::Mode(mode) | Self::Enter(mode) | Self::Leave(mode) => {
                Some(AtlasStance::Mode(mode))
            }
            Self::Loaded(kind) => Some(AtlasStance::Load(kind)),
        }
    }

    /// Whether going from this stance to `next` changes only what the unit carries: both are the
    /// default stance, with different loads or one of them with none.
    #[must_use]
    pub fn changes_only_load(self, next: Self) -> bool {
        let unmoded = |stance| matches!(stance, Self::Default | Self::Loaded(_));
        self != next && unmoded(self) && unmoded(next)
    }

    /// The morph played, if any.
    #[must_use]
    pub const fn morph(self) -> Option<Morph> {
        match self {
            Self::Enter(_) => Some(Morph::Enter),
            Self::Leave(_) => Some(Morph::Leave),
            Self::Default | Self::Mode(_) | Self::Loaded(_) => None,
        }
    }
}

/// What a battle bubble showing `record` shows, given which of its modes have an atlas
/// (`has_atlas`, by mode index) and for which kinds of resource it has a loaded atlas with the
/// state it displays (`shows_load`):
///
/// | Published stance | Shown |
/// |---|---|
/// | a switch into mode `m` is channelled, and `m` has an atlas | `Enter(m)` |
/// | a switch out of mode `m` is channelled, and `m` has an atlas | `Leave(m)` |
/// | in mode `m`, no switch, and `m` has an atlas | `Mode(m)` |
/// | in no mode, no switch, carrying `k`, and `shows_load(k)` | `Loaded(k)` |
/// | anything else | `Default` |
///
/// A mode without an atlas keeps the default atlas in every phase, as before mode media
/// existed, so a channel out of such a mode shows the default atlas too.
///
/// A state the loaded atlas lacks (only Walk is required of one) shows the default atlas, so the
/// load is not seen in that state: a running or frozen Walk clip would pass for a pose nobody
/// made (charter §1.2). It appears when the worker sets off from its node.
#[must_use]
pub fn shown_stance(
    record: &BubbleRenderInstance,
    has_atlas: impl Fn(u8) -> bool,
    shows_load: impl Fn(ResourceKind) -> bool,
) -> ShownStance {
    let stance = record.stance;
    match (stance.transition, stance.mode) {
        (Some(transition), _) if transition.entering.is_some_and(&has_atlas) => transition
            .entering
            .map_or(ShownStance::Default, ShownStance::Enter),
        (Some(transition), Some(mode)) if transition.entering.is_none() && has_atlas(mode) => {
            ShownStance::Leave(mode)
        }
        (None, Some(mode)) if has_atlas(mode) => ShownStance::Mode(mode),
        (None, None) => record
            .carried
            .filter(|&kind| shows_load(kind))
            .map_or(ShownStance::Default, ShownStance::Loaded),
        _ => ShownStance::Default,
    }
}

/// What a battle bubble shows for its presented `record` (D-5).
///
/// `Attack` while the record publishes `Attack`, and also while it publishes `Idle` inside an
/// attack cycle (the cooldown, and the first tick of a swing), provided the atlas has an
/// `Attack` slice. Otherwise the published action.
#[must_use]
pub fn displayed_action(
    meta: Option<&FlipbookAtlasMeta>,
    record: &BubbleRenderInstance,
) -> AnimState {
    let has_attack = meta.is_some_and(|meta| meta.actions.contains_key(&AnimState::Attack));
    match record.anim_state {
        AnimState::Idle if has_attack && record.attack_swing.is_some() => AnimState::Attack,
        published => published,
    }
}

/// Clock units of one pass over `slice` of `meta` (D-6).
///
/// The slice's own play time `duration_ms` when the manifest states it (plan WP3: the source
/// clip's length), converted as `duration_ms · 1024 / 40`, one tick being 40 ms of game time;
/// else `frame_count / fps` seconds at the atlas rate, as for legacy atlases. A validated manifest
/// has `fps >= 1` and a positive `duration_ms`; an `fps` of zero without a duration yields period
/// 0, which [`FlipbookSpan::new`] refuses. A period beyond `u32` saturates and is then refused by
/// the span for any slice of more than one frame.
#[must_use]
pub fn slice_period(meta: &FlipbookAtlasMeta, slice: &ActionSlice) -> u32 {
    let units = if let Some(duration_ms) = slice.duration_ms {
        u64::from(duration_ms) * u64::from(CLOCK_UNITS_PER_TICK) / MILLISECONDS_PER_TICK
    } else if meta.fps == 0 {
        return 0;
    } else {
        u64::from(slice.frame_count) * CLOCK_UNITS_PER_SECOND / u64::from(meta.fps)
    };
    u32::try_from(units).unwrap_or(u32::MAX)
}

/// The flipbook lanes of a battle bubble showing `record` at the presented tick `presented`,
/// with its displayed action and start in `phase` (D-5).
///
/// | `phase.action` | lanes |
/// |---|---|
/// | `Attack` with a swing | a loop over the swing's period, aligned so the slice's first layer shows at the release tick |
/// | `Attack` held after its swing | the layer the swing ended on ([`ActionHold::stopped_swing`]) |
/// | `Attack` without a swing | a loop over the slice at its clip speed from clock time 0, as [`scene_lanes`] plays `Attack` (B-156) |
/// | `Constructing` | the layer `start + min(⌊progress · count⌋, count − 1)` of the build progress |
/// | any other | the slice at its clip speed from `phase.since`: a loop, or once as the manifest says |
/// | no atlas or no slice | layer 0 |
///
/// The slice is the damaged variant of the action when `phase.shows_damaged`, else the
/// undamaged one ([`shown_slice`]; plan `2026-12-16-damaged-media-state.md`, D-4); its timing
/// (loop, once, hold) is its own.
///
/// # Errors
/// [`FlipbookLanesError`] when the slice cannot be played by the integer clock (no frames, no
/// period, or a period too long for its frame count).
pub fn battle_lanes(
    meta: Option<&FlipbookAtlasMeta>,
    record: &BubbleRenderInstance,
    presented: Tick,
    phase: FlipbookPhase,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    if let Some(morph) = phase.stance.morph() {
        return morph_lanes(meta, record, presented, morph);
    }
    let Some((meta, slice)) = meta.and_then(|meta| {
        shown_slice(meta, phase.action, phase.shows_damaged).map(|slice| (meta, slice))
    }) else {
        return Ok(FlipbookLanes::fixed(0));
    };
    let stopped = phase.hold.stopped_swing();
    match (phase.action, record.attack_swing) {
        (AnimState::Attack, Some(swing)) => swing_lanes(slice, swing, presented),
        (AnimState::Attack, None) if stopped.is_some() => {
            stopped.map_or(Ok(FlipbookLanes::fixed(0)), |(swing, at)| {
                let lanes = swing_lanes(slice, swing, at)?;
                let layer = flipbook_layer(clock_at_tick(i64::from(at.0)), &lanes);
                Ok(FlipbookLanes::fixed(layer))
            })
        }
        // B-156: no swing publishes no release tick, and the tick the client saw the action
        // begin depends on which ticks it presented. The record alone gives the scene's
        // sustained swing on the shared clock: the slice at its clip speed, looped from clock 0.
        (AnimState::Attack, None) => attack_loop_lanes(meta, slice, 0),
        (AnimState::Constructing, _) => construction_lanes(slice, record.build_or_queue_progress),
        _ => clip_lanes(meta, slice, clock_at_tick(i64::from(phase.since.0))),
    }
}

/// Lanes that loop `slice` over the period of `swing`, in which the unit stands at the tick `at`, its
/// first layer at the release tick.
///
/// # Errors
/// As [`FlipbookSpan::new`].
fn swing_lanes(
    slice: &ActionSlice,
    swing: AttackSwing,
    at: Tick,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    let period = u32::from(swing.period_ticks).wrapping_mul(CLOCK_UNITS_PER_TICK);
    let span = FlipbookSpan::new(slice.start_frame, slice.frame_count, period)?;
    // The release tick R = at − elapsed + damage point. Sustained fire at one period moves R by
    // whole periods, so the canonical lanes stay equal from swing to swing.
    let release =
        i64::from(at.0) - i64::from(swing.elapsed_ticks) + i64::from(swing.damage_point_ticks);
    Ok(FlipbookLanes::looping(
        span,
        clock_at_tick(release),
        LoopBlend::for_slice(slice.looping),
    ))
}

/// The lanes of a battle bubble that plays `morph` of its mode atlas `meta` while the simulation
/// channels the mode switch that `record` publishes (plan
/// `2026-11-09-effect-visualization.md` WP13).
///
/// The morph is stretched over the channel's nominal ticks and plays once, holding its last
/// frame. A random extra drawn for the channel is a hold on the first frame before the morph
/// begins (`ModeTransitionView`). The start is `presented - (nominal - remaining)`, which stays
/// the same from tick to tick of one channel, so the lanes are constant while it runs.
///
/// | Record | lanes |
/// |---|---|
/// | no morph slice, or no switch under way | the slice's last layer (layer 0 without a slice) |
/// | a nominal length of 0 | the last layer |
/// | more ticks left than the nominal length (the random hold) | the first layer |
/// | otherwise | once over the slice, from the start, holding the last layer |
///
/// # Errors
/// As [`FlipbookSpan::new`].
fn morph_lanes(
    meta: Option<&FlipbookAtlasMeta>,
    record: &BubbleRenderInstance,
    presented: Tick,
    morph: Morph,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    let Some(slice) = meta.and_then(|meta| meta.morphs.get(&morph)) else {
        return Ok(FlipbookLanes::fixed(0));
    };
    let span = FlipbookSpan::new(slice.start_frame, slice.frame_count, 1)?;
    let last = FlipbookLanes::fixed(span.base() + span.count() - 1);
    let Some(transition) = record.stance.transition else {
        return Ok(last);
    };
    let (nominal, remaining) = (transition.nominal_ticks, transition.remaining_ticks);
    if nominal == 0 {
        return Ok(last);
    }
    if remaining > nominal {
        return Ok(FlipbookLanes::fixed(span.base()));
    }
    let period = u32::from(nominal).wrapping_mul(CLOCK_UNITS_PER_TICK);
    let span = FlipbookSpan::new(slice.start_frame, slice.frame_count, period)?;
    let start = i64::from(presented.0) - i64::from(nominal - remaining);
    Ok(FlipbookLanes::once(span, clock_at_tick(start), true, true))
}

/// The flipbook lanes of a bubble in a scene without a battle: the Lab preview, the inspector
/// portrait and the swarm (D-9).
///
/// `action` is the state the bubble shows, `build_progress` the Lab's construction progress in
/// `[0, 1]` (`None` counts as finished), and `since` the clock time at which `action` began to show,
/// in clock units ([`elapsed_clock`] of Bevy's time in these scenes).
///
/// | `action` | lanes |
/// |---|---|
/// | `Attack` | a loop over the slice at its clip speed from `since`: a sustained swing, as the battle's Attack is a loop |
/// | `Constructing` | the layer of `build_progress`, as in the battle |
/// | any other | the slice at its clip speed from `since`: a loop, or once as the manifest says |
/// | no atlas or no slice | layer 0 |
///
/// # Errors
/// [`FlipbookLanesError`] when the slice cannot be played by the integer clock.
pub fn scene_lanes(
    meta: Option<&FlipbookAtlasMeta>,
    action: AnimState,
    build_progress: Option<f32>,
    since: u32,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    scene_lanes_shown(meta, action, false, build_progress, since)
}

/// [`scene_lanes`] of the slice a scene bubble shows: the damaged variant of `action` when
/// `shows_damaged`, else the undamaged slice ([`shown_slice`]). The Lab preview passes its
/// actor's damaged look (plan `2026-12-16-damaged-media-state.md`, D-4); the inspector portrait
/// and the swarm show the undamaged clip (O-3) through [`scene_lanes`].
///
/// # Errors
/// [`FlipbookLanesError`] when the slice cannot be played by the integer clock.
pub fn scene_lanes_shown(
    meta: Option<&FlipbookAtlasMeta>,
    action: AnimState,
    shows_damaged: bool,
    build_progress: Option<f32>,
    since: u32,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    let Some((meta, slice)) =
        meta.and_then(|meta| shown_slice(meta, action, shows_damaged).map(|slice| (meta, slice)))
    else {
        return Ok(FlipbookLanes::fixed(0));
    };
    match action {
        AnimState::Attack => attack_loop_lanes(meta, slice, since),
        AnimState::Constructing => construction_lanes(slice, build_progress),
        _ => clip_lanes(meta, slice, since),
    }
}

/// Lanes that loop the Attack `slice` of `meta` at its clip speed from clock time `since`: a
/// sustained swing (D-9, B-156).
///
/// # Errors
/// As [`FlipbookSpan::new`].
fn attack_loop_lanes(
    meta: &FlipbookAtlasMeta,
    slice: &ActionSlice,
    since: u32,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    let span = FlipbookSpan::new(
        slice.start_frame,
        slice.frame_count,
        slice_period(meta, slice),
    )?;
    Ok(FlipbookLanes::looping(
        span,
        since,
        LoopBlend::for_slice(slice.looping),
    ))
}

/// Lanes that hold the layer of `progress` in a Constructing `slice` (D-5).
///
/// # Errors
/// [`FlipbookLanesError::NoFrames`] for a slice without frames.
fn construction_lanes(
    slice: &ActionSlice,
    progress: Option<f32>,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    let span = FlipbookSpan::new(slice.start_frame, slice.frame_count, 1)?;
    Ok(FlipbookLanes::fixed(
        span.base() + progress_step(progress, span.count()),
    ))
}

/// Lanes that play `slice` of `meta` at its clip speed from clock time `since`: a loop with frame
/// blending, or once as the manifest says (D-5, D-6).
///
/// # Errors
/// As [`FlipbookSpan::new`].
fn clip_lanes(
    meta: &FlipbookAtlasMeta,
    slice: &ActionSlice,
    since: u32,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    let span = FlipbookSpan::new(
        slice.start_frame,
        slice.frame_count,
        slice_period(meta, slice),
    )?;
    Ok(if slice.looping {
        FlipbookLanes::looping(span, since, LoopBlend::Wrap)
    } else {
        FlipbookLanes::once(span, since, slice.hold_last_frame, true)
    })
}

/// The clock time at the start of tick `tick`, wrapping like the clock (negative ticks wrap
/// backwards).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the clock keeps the low 32 bits of the tick time by design"
)]
const fn clock_at_tick(tick: i64) -> u32 {
    tick.wrapping_mul(CLOCK_UNITS_PER_TICK as i64) as u32
}

/// `min(⌊progress · count⌋, count − 1)` for a published build progress, exact for the
/// published steps of 1/65536. No progress counts as finished, as the shell's `build_progress`
/// lane does.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "65536 is exact in f32; the progress is clamped to [0, 1] and scaled to at most 65536"
)]
fn progress_step(progress: Option<f32>, count: u32) -> u32 {
    let steps = (progress.unwrap_or(1.0).clamp(0.0, 1.0) * PROGRESS_STEPS as f32).round() as u64;
    let step = steps * u64::from(count) / u64::from(PROGRESS_STEPS);
    u32::try_from(step).map_or(count - 1, |step| step.min(count - 1))
}

/// Steps of the published build progress: the snapshot publishes multiples of 1/65536.
const PROGRESS_STEPS: u32 = 65_536;

/// The material uniform of a live battle bubble: the record packed with its battle lanes, the
/// displayed action in `anim_state`, and `is_attacking` held through the whole attack cycle.
///
/// The shader reads `anim_state` only to tell a foundation, which the displayed action keeps, and
/// `is_attacking` for the target-lock ring. Both follow the displayed action rather than the
/// weapon's sub-phases, so steady fire modifies no material (D-5). Selection is applied by the
/// caller.
///
/// # Errors
/// As [`battle_lanes`].
// PERFORMANCE RATIONALE:
// Why: A material whose uniform changes is prepared again by Bevy (a new uniform buffer and bind
// group). The published `anim_state` and `is_attacking` flip between a swing's windup or
// backswing and its cooldown, twice per swing for every unit in a fight.
// What: The uniform carries the displayed action and "in an attack cycle" instead of the weapon's
// sub-phase, and the Attack lanes are canonical (origin 0, offset of the release mod period).
// Trade-off: The target-lock ring stays on through the cooldown (a visual choice under Q0020),
// in exchange for no material preparation at all during sustained fire at one period.
pub fn battle_uniform(
    meta: Option<&FlipbookAtlasMeta>,
    record: &BubbleRenderInstance,
    style: PlayerStyle,
    presented: Tick,
    phase: FlipbookPhase,
) -> Result<BubbleUniformGpu, FlipbookLanesError> {
    let lanes = battle_lanes(meta, record, presented, phase)?;
    let mut uniform = BubbleUniformGpu::from_instance(record, style, lanes).with_media_alpha(meta);
    uniform.anim_state = phase.action as u32;
    uniform.is_attacking = u32::from(record.is_attacking || record.attack_swing.is_some());
    Ok(uniform)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a failed test is a panic; each message states the invariant it relies on"
)]
mod tests {
    use super::*;
    use crate::bubble_shader::{FlipbookRegistry, ModeAtlas};
    use bevy::render::render_resource::encase::StorageBuffer;

    /// Ten layers from layer 30, one pass over 4 ticks (a 10-frame slice of 160 ms).
    fn span() -> FlipbookSpan {
        FlipbookSpan::new(30, 10, 4 * CLOCK_UNITS_PER_TICK)
            .expect("invariant: a 10-frame, 4-tick span is valid")
    }

    /// The first clock time that shows step `k` of `count` over `period`: `⌈k · period / count⌉`.
    fn boundary(k: u32, count: u32, period: u32) -> u32 {
        (k * period).div_ceil(count)
    }

    #[test]
    fn fixed_lanes_show_their_layer_at_every_time() {
        let lanes = FlipbookLanes::fixed(17);
        for now in [0, 1, 1023, 1024, u32::MAX / 2, u32::MAX] {
            assert_eq!(flipbook_layer(now, &lanes), 17);
        }
    }

    #[test]
    fn a_loop_steps_exactly_at_every_frame_boundary_and_wraps() {
        let span = span();
        let lanes = FlipbookLanes::looping(span, 0, LoopBlend::Off);
        assert_eq!(flipbook_layer(0, &lanes), 30, "e = 0 shows the first layer");
        for k in 1..span.count() {
            let at = boundary(k, span.count(), span.period());
            assert_eq!(flipbook_layer(at, &lanes), 30 + k, "boundary {k}");
            assert_eq!(
                flipbook_layer(at - 1, &lanes),
                30 + k - 1,
                "before boundary {k}"
            );
        }
        assert_eq!(flipbook_layer(span.period() - 1, &lanes), 39, "period − 1");
        assert_eq!(flipbook_layer(span.period(), &lanes), 30, "the loop wraps");
        assert_eq!(flipbook_layer(3 * span.period() + 1, &lanes), 30);
    }

    #[test]
    fn a_loop_survives_the_wrap_of_elapsed_time() {
        let span = span();
        // An origin after `now` makes `e = now −% origin` wrap; the arithmetic must not panic
        // and must match the shader's modular result.
        let lanes = FlipbookLanes {
            origin: 100,
            ..FlipbookLanes::looping(span, 0, LoopBlend::Off)
        };
        let e = 50u32.wrapping_sub(100);
        let expected = 30 + (e % span.period()) * span.count() / span.period();
        assert_eq!(flipbook_layer(50, &lanes), expected);
        // The clock itself wrapping: u32::MAX then 0 are consecutive units.
        let lanes = FlipbookLanes::looping(span, 0, LoopBlend::Off);
        let before = flipbook_layer(u32::MAX, &lanes);
        let after = flipbook_layer(0, &lanes);
        assert!((30..40).contains(&before) && after == 30);
    }

    #[test]
    fn the_canonical_loop_offset_matches_an_origin_at_the_start() {
        let span = span();
        for since in [0, 1, 1023, 4095, 4096, 77_777, u32::MAX - 5000] {
            let canonical = FlipbookLanes::looping(span, since, LoopBlend::Off);
            assert_eq!(canonical.origin, 0);
            assert!(canonical.offset < span.period());
            let from_origin = FlipbookLanes {
                origin: since,
                offset: 0,
                ..canonical
            };
            for step in 0..3 * span.period() {
                let now = since.wrapping_add(step);
                assert_eq!(
                    flipbook_layer(now, &canonical),
                    flipbook_layer(now, &from_origin),
                    "since {since}, step {step}"
                );
            }
        }
        // The same phase a whole number of periods later gives equal lanes, so a steady
        // repetition changes no material.
        assert_eq!(
            FlipbookLanes::looping(span, 9000, LoopBlend::Wrap),
            FlipbookLanes::looping(span, 9000 + 7 * span.period(), LoopBlend::Wrap)
        );
    }

    #[test]
    fn a_held_one_shot_stops_on_its_last_layer() {
        let span = span();
        let lanes = FlipbookLanes::once(span, 5000, true, false);
        assert_eq!(flipbook_layer(5000, &lanes), 30, "e = 0");
        for k in 1..span.count() {
            let at = 5000 + boundary(k, span.count(), span.period());
            assert_eq!(flipbook_layer(at, &lanes), 30 + k);
            assert_eq!(flipbook_layer(at - 1, &lanes), 30 + k - 1);
        }
        assert_eq!(flipbook_layer(5000 + span.period() - 1, &lanes), 39);
        assert_eq!(flipbook_layer(5000 + span.period(), &lanes), 39);
        assert_eq!(flipbook_layer(5000 + 1_000_000, &lanes), 39);
    }

    #[test]
    fn an_unheld_one_shot_returns_to_its_first_layer() {
        let span = span();
        let lanes = FlipbookLanes::once(span, 5000, false, false);
        assert_eq!(flipbook_layer(5000, &lanes), 30);
        assert_eq!(flipbook_layer(5000 + span.period() - 1, &lanes), 39);
        assert_eq!(flipbook_layer(5000 + span.period(), &lanes), 30);
        assert_eq!(flipbook_layer(5000 + 1_000_000, &lanes), 30);
    }

    #[test]
    fn the_longest_slice_at_the_limit_steps_exactly() {
        // 128 frames over 60 s of game time, the limit the plan states, is well inside u32.
        let sixty_seconds = 60 * 25 * CLOCK_UNITS_PER_TICK;
        let span = FlipbookSpan::new(0, 128, sixty_seconds).expect("invariant: within the limit");
        let lanes = FlipbookLanes::looping(span, 0, LoopBlend::Wrap);
        for k in 1..128 {
            let at = boundary(k, 128, sixty_seconds);
            assert_eq!(flipbook_layer(at, &lanes), k);
            assert_eq!(flipbook_layer(at - 1, &lanes), k - 1);
        }
        // The largest period for 128 frames is still accepted; one more unit is refused.
        let largest = u32::MAX / 128;
        let span = FlipbookSpan::new(0, 128, largest).expect("invariant: period · 128 fits u32");
        let lanes = FlipbookLanes::looping(span, 0, LoopBlend::Off);
        assert_eq!(flipbook_layer(largest - 1, &lanes), 127);
        assert_eq!(
            FlipbookSpan::new(0, 128, largest + 1),
            Err(FlipbookLanesError::TooLong {
                period: largest + 1,
                count: 128
            })
        );
    }

    #[test]
    fn invalid_spans_are_refused() {
        assert_eq!(
            FlipbookSpan::new(0, 0, 10),
            Err(FlipbookLanesError::NoFrames)
        );
        assert_eq!(
            FlipbookSpan::new(0, 4, 0),
            Err(FlipbookLanesError::ZeroPeriod)
        );
        assert_eq!(
            FlipbookSpan::new(u32::MAX, 2, 10),
            Err(FlipbookLanesError::LayerOverflow {
                base: u32::MAX,
                count: 2
            })
        );
    }

    #[test]
    fn degenerate_raw_lanes_show_the_base_layer() {
        // Raw lanes read back from a uniform need not come from a constructor.
        for mode in [
            FlipbookMode::Loop,
            FlipbookMode::OnceHold,
            FlipbookMode::Once,
        ] {
            let no_period = FlipbookLanes {
                origin: 0,
                base: 3,
                period: 0,
                count: 4,
                mode: mode as u32,
                offset: 0,
            };
            assert_eq!(flipbook_layer(99, &no_period), 3);
            let no_frames = FlipbookLanes {
                period: 10,
                count: 0,
                ..no_period
            };
            assert_eq!(flipbook_layer(99, &no_frames), 3);
        }
    }

    #[test]
    fn blending_mixes_toward_the_next_layer_and_wraps_to_the_first() {
        let span = span();
        let lanes = FlipbookLanes::looping(span, 0, LoopBlend::Wrap);
        let sample = flipbook_sample(0, &lanes);
        assert_eq!((sample.layer, sample.next_layer), (30, 31));
        assert_eq!(sample.blend_weight(), 0.0);
        // Halfway through step 0: (e · count) % period over period.
        let half = span.period() / span.count() / 2;
        let sample = flipbook_sample(half, &lanes);
        assert_eq!(sample.blend_numerator, half * span.count() % span.period());
        assert_eq!(sample.blend_denominator, span.period());
        // The last layer blends into the first.
        let sample = flipbook_sample(span.period() - 1, &lanes);
        assert_eq!((sample.layer, sample.next_layer), (39, 30));
        assert!(sample.blend_weight() > 0.9 && sample.blend_weight() < 1.0);
        // Without the blend bit, in any mode, and in fixed lanes even with it, nothing is blended.
        let fixed_with_bit = FlipbookLanes {
            mode: FlipbookMode::Fixed as u32 | ANIM_BLEND_BIT,
            ..FlipbookLanes::fixed(4)
        };
        for lanes in [
            FlipbookLanes::looping(span, 0, LoopBlend::Off),
            FlipbookLanes::once(span, 0, true, false),
            FlipbookLanes::once(span, 0, false, false),
            FlipbookLanes::fixed(4),
            fixed_with_bit,
        ] {
            let sample = flipbook_sample(half, &lanes);
            assert_eq!(sample.next_layer, sample.layer);
            assert_eq!(sample.blend_numerator, 0);
            assert_eq!(sample.blend_denominator, 0);
            assert_eq!(sample.blend_weight(), 0.0);
        }
    }

    /// The reference of D-8 in exact rational arithmetic: a pass `e` clock units in shows layer
    /// `⌊e · count / period⌋` mixed toward the next one by the fractional part, never past the
    /// last layer. Returns `(layer offset, next offset, weight numerator)` over `period`.
    fn once_reference(e: u64, count: u64, period: u64) -> (u64, u64, u64) {
        let step = e * count / period;
        if step + 1 < count {
            (step, step + 1, e * count % period)
        } else {
            (step, step, 0)
        }
    }

    #[test]
    fn once_and_hold_slices_blend_toward_the_next_layer_and_never_past_the_last() {
        let span = span();
        let (period, count) = (span.period(), span.count());
        for hold in [true, false] {
            let lanes = FlipbookLanes::once(span, 5000, hold, true);
            // Every clock value of the pass equals the rational reference.
            for e in 0..period {
                let sample = flipbook_sample(5000 + e, &lanes);
                let (step, next, numerator) =
                    once_reference(u64::from(e), u64::from(count), u64::from(period));
                assert_eq!(u64::from(sample.layer - 30), step, "layer at {e}");
                assert_eq!(u64::from(sample.next_layer - 30), next, "next at {e}");
                assert_eq!(
                    u64::from(sample.blend_numerator),
                    numerator,
                    "weight at {e}"
                );
                assert_eq!(sample.blend_denominator, period);
                assert!(sample.next_layer < 30 + count, "never past the last layer");
            }
            // Halfway through the first frame the next layer weighs about one half.
            let half = flipbook_sample(5000 + period / count / 2, &lanes);
            assert_eq!((half.layer, half.next_layer), (30, 31));
            assert!((half.blend_weight() - 0.5).abs() < 0.01);
            // The last frame of the pass shows unblended.
            let last = flipbook_sample(5000 + period - 1, &lanes);
            assert_eq!(
                (last.layer, last.next_layer, last.blend_numerator),
                (39, 39, 0)
            );
            // After the pass: a hold shows its last layer unblended, a once its first.
            for after in [period, period + 1, 7 * period + 3, u32::MAX - 5000] {
                let sample = flipbook_sample(5000u32.wrapping_add(after), &lanes);
                let shown = if hold { 39 } else { 30 };
                assert_eq!(
                    (sample.layer, sample.next_layer, sample.blend_numerator),
                    (shown, shown, 0),
                    "after the pass by {after}, hold {hold}"
                );
                assert_eq!(sample.blend_weight(), 0.0);
            }
        }
    }

    #[test]
    fn a_one_shot_clip_replayed_as_a_loop_blends_to_its_last_layer_but_not_into_its_first() {
        let span = span();
        let (period, count) = (span.period(), span.count());
        let to_last = FlipbookLanes::looping(span, 0, LoopBlend::ToLast);
        let wrap = FlipbookLanes::looping(span, 0, LoopBlend::Wrap);
        assert_eq!(to_last.mode & ANIM_NO_WRAP_BIT, ANIM_NO_WRAP_BIT);
        for e in 0..2 * period {
            let (clamped, wrapped) = (flipbook_sample(e, &to_last), flipbook_sample(e, &wrap));
            assert_eq!(clamped.layer, wrapped.layer, "the same layer at {e}");
            assert_eq!(clamped.blend_denominator, period);
            if clamped.layer == 30 + count - 1 {
                assert_eq!((clamped.next_layer, clamped.blend_numerator), (39, 0));
                assert_eq!(wrapped.next_layer, 30, "a looping clip wraps");
            } else {
                assert_eq!(clamped, wrapped, "identical before the last layer, at {e}");
            }
        }
        assert_eq!(LoopBlend::for_slice(true), LoopBlend::Wrap);
        assert_eq!(LoopBlend::for_slice(false), LoopBlend::ToLast);
        assert_eq!(LoopBlend::Off.mode_bits(), 0);
    }

    #[test]
    fn clips_and_morphs_play_once_with_blending() {
        // A one-shot clip slice blends (D-8): the lanes of a non-looping slice carry the bit.
        let mut once = atlas();
        if let Some(walk) = once.actions.get_mut(&AnimState::Walk) {
            walk.looping = false;
            walk.hold_last_frame = false;
        }
        let lanes = scene_lanes(Some(&once), AnimState::Walk, None, 0)
            .expect("invariant: the fixture's Walk slice is playable");
        assert_eq!(lanes.mode, FlipbookMode::Once as u32 | ANIM_BLEND_BIT);
    }

    #[test]
    fn every_mode_bit_pattern_decodes() {
        assert_eq!(FlipbookMode::from_bits(0), FlipbookMode::Fixed);
        assert_eq!(
            FlipbookMode::from_bits(1 | ANIM_BLEND_BIT),
            FlipbookMode::Loop
        );
        assert_eq!(FlipbookMode::from_bits(2), FlipbookMode::OnceHold);
        assert_eq!(FlipbookMode::from_bits(u32::MAX), FlipbookMode::Once);
    }

    /// The upload writes `bytemuck` bytes into a buffer the shader reads with `encase`'s storage
    /// layout, so the two encodings must agree byte for byte.
    #[test]
    fn the_clock_bytes_match_the_storage_layout() {
        let clock = FlipbookClockGpu::new(0x0102_0304);
        assert_eq!(size_of::<FlipbookClockGpu>(), 16);
        let mut encoded = StorageBuffer::new(Vec::<u8>::new());
        encoded
            .write(&clock)
            .expect("invariant: a 16-byte struct encodes into a growable vector");
        assert_eq!(encoded.into_inner(), bytemuck::bytes_of(&clock));
    }

    /// D-3 verify step: the buffer asset inserted under the weak handle has no strong handle,
    /// and must survive the asset system's handle tracking for the life of the app.
    #[test]
    fn the_clock_buffer_survives_without_a_strong_handle() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<ShaderStorageBuffer>()
            .add_plugins(FlipbookClockPlugin);
        for _ in 0..5 {
            app.update();
        }
        let buffers = app.world().resource::<Assets<ShaderStorageBuffer>>();
        let buffer = buffers
            .get(FLIPBOOK_CLOCK_BUFFER.id())
            .expect("the clock buffer outlives its weak handle");
        assert_eq!(
            buffer.data.as_deref(),
            Some(bytemuck::bytes_of(&FlipbookClockGpu::new(0)))
        );
        assert!(buffer
            .buffer_description
            .usage
            .contains(BufferUsages::STORAGE | BufferUsages::COPY_DST));
        assert_eq!(app.world().resource::<FlipbookClock>().now, 0);
    }

    // --- The battle's display rules (WP5) --------------------------------------------------------

    use asset_baker::manifest::FlipbookLayout;
    use sim_types::{AttackSwing, EntityId, PlayerId, ShapeKind, UnitTypeId};
    use std::collections::BTreeMap;

    /// An atlas at 15 frames per second: Idle 0..10 looping, Walk 10..20 looping, Attack 20..30
    /// played once, Constructing 30..40 held, as the shipped unit manifests are laid out.
    fn atlas() -> FlipbookAtlasMeta {
        let slice = |start_frame, looping, hold_last_frame| ActionSlice {
            start_frame,
            frame_count: 10,
            looping,
            hold_last_frame,
            duration_ms: None,
        };
        FlipbookAtlasMeta {
            name: "fixture".to_owned(),
            frame_width: 8,
            frame_height: 8,
            fps: 15,
            total_frames: 40,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::from([
                (AnimState::Idle, slice(0, true, false)),
                (AnimState::Walk, slice(10, true, false)),
                (AnimState::Attack, slice(20, false, false)),
                (AnimState::Constructing, slice(30, false, true)),
            ]),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            alpha: asset_baker::manifest::AtlasAlpha::Opaque,
        }
    }

    /// A mode atlas: Idle and Attack in the mode, and both morphs of ten frames each.
    fn mode_atlas() -> FlipbookAtlasMeta {
        let slice = |start_frame, looping, hold_last_frame| ActionSlice {
            start_frame,
            frame_count: 10,
            looping,
            hold_last_frame,
            duration_ms: Some(4000),
        };
        FlipbookAtlasMeta {
            name: "fixture-mode".to_owned(),
            frame_width: 8,
            frame_height: 8,
            fps: 15,
            total_frames: 40,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::from([
                (AnimState::Idle, slice(0, true, false)),
                (AnimState::Attack, slice(10, false, false)),
            ]),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::from([
                (Morph::Enter, slice(20, false, true)),
                (Morph::Leave, slice(30, false, true)),
            ]),
            alpha: asset_baker::manifest::AtlasAlpha::Opaque,
        }
    }

    /// `record` in `mode` (an index of the archetype's modes), channelling `transition`.
    fn in_stance(
        mut record: BubbleRenderInstance,
        mode: Option<u8>,
        transition: Option<(Option<u8>, u16, u16)>,
    ) -> BubbleRenderInstance {
        record.stance = sim_types::StanceView {
            mode,
            transition: transition.map(|(entering, remaining_ticks, nominal_ticks)| {
                sim_types::ModeTransitionView {
                    entering,
                    remaining_ticks,
                    nominal_ticks,
                }
            }),
        };
        record
    }

    #[test]
    fn the_shown_stance_follows_the_published_stance_where_a_mode_has_an_atlas() {
        let idle = record(AnimState::Idle, None);
        let only_mode_0 = |mode: u8| mode == 0;
        let cases = [
            (None, None, ShownStance::Default),
            (Some(0), None, ShownStance::Mode(0)),
            (None, Some((Some(0), 40, 72)), ShownStance::Enter(0)),
            (Some(0), Some((None, 40, 63)), ShownStance::Leave(0)),
            // A mode without an atlas keeps the default atlas in every phase.
            (Some(1), None, ShownStance::Default),
            (None, Some((Some(1), 40, 72)), ShownStance::Default),
            (Some(1), Some((None, 40, 63)), ShownStance::Default),
        ];
        for (mode, transition, shown) in cases {
            assert_eq!(
                shown_stance(
                    &in_stance(idle.clone(), mode, transition),
                    only_mode_0,
                    |_| false
                ),
                shown,
                "{mode:?} {transition:?}"
            );
        }
        assert_eq!(ShownStance::Enter(3).atlas(), Some(AtlasStance::Mode(3)));
        assert_eq!(ShownStance::Leave(3).morph(), Some(Morph::Leave));
        assert_eq!(ShownStance::Mode(3).morph(), None);
        assert_eq!(ShownStance::Default.atlas(), None);
    }

    #[test]
    fn a_morph_holds_its_first_frame_through_the_random_delay_then_spans_the_nominal_channel() {
        let meta = mode_atlas();
        let lanes_at = |tick: u32, remaining: u16| {
            let record = in_stance(
                record(AnimState::Idle, None),
                None,
                Some((Some(0), remaining, 72)),
            );
            let phase = FlipbookPhase::in_stance(AnimState::Idle, ShownStance::Enter(0), Tick(100));
            battle_lanes(Some(&meta), &record, Tick(tick), phase)
                .expect("invariant: the fixture's morphs are playable")
        };
        // The random extra: 80 ticks left of a 72-tick channel shows the first frame.
        assert_eq!(lanes_at(100, 80), FlipbookLanes::fixed(20));
        // The morph proper starts when the nominal channel remains, and its lanes stay the same
        // from tick to tick.
        let started = lanes_at(108, 72);
        for elapsed in 1_u16..72 {
            assert_eq!(
                lanes_at(108 + u32::from(elapsed), 72 - elapsed),
                started,
                "{elapsed}"
            );
        }
        let at = |tick: u32| flipbook_sample(clock_at_tick(i64::from(tick)), &started).layer;
        assert_eq!(at(108), 20, "the first frame at the morph's start");
        assert_eq!(at(108 + 36), 25, "half way through the channel");
        assert_eq!(at(108 + 71), 29, "the last frame at the channel's end");
        assert_eq!(at(108 + 500), 29, "held afterwards");
    }

    /// P-5 of plan `2026-12-13-sc2-ability-mode-and-slop-gaps` (D-3, B-320): a channel a
    /// research re-timed (Smart Servos' 42 → 18 ticks, Adaptive Talons' 33 → 21) publishes its
    /// re-timed nominal length, so the stance clip spans it: half way through, the clip shows its
    /// middle frame within one frame, and its last frame at the end.
    #[test]
    fn a_re_timed_channel_plays_its_clip_over_the_re_timed_length() {
        let meta = mode_atlas();
        for nominal in [18_u16, 21] {
            let lanes = |tick: u32, remaining: u16| {
                let record = in_stance(
                    record(AnimState::Idle, None),
                    None,
                    Some((Some(0), remaining, nominal)),
                );
                let phase =
                    FlipbookPhase::in_stance(AnimState::Idle, ShownStance::Enter(0), Tick(200));
                battle_lanes(Some(&meta), &record, Tick(tick), phase)
                    .expect("invariant: the fixture's morphs are playable")
            };
            let started = lanes(200, nominal);
            let at = |tick: u32| flipbook_sample(clock_at_tick(i64::from(tick)), &started).layer;
            let half = 200 + u32::from(nominal / 2);
            assert!(
                (24..=26).contains(&at(half)),
                "{nominal}: half way shows the middle frame, not {}",
                at(half)
            );
            assert_eq!(
                at(200 + u32::from(nominal) - 1),
                29,
                "{nominal}: the last frame"
            );
        }
    }

    #[test]
    fn a_leave_morph_plays_its_own_slice_and_degenerate_channels_show_an_end_frame() {
        let meta = mode_atlas();
        let lanes = |stance: ShownStance, transition| {
            let record = in_stance(record(AnimState::Idle, None), Some(0), transition);
            battle_lanes(
                Some(&meta),
                &record,
                Tick(500),
                FlipbookPhase::in_stance(AnimState::Idle, stance, Tick(500)),
            )
            .expect("invariant: the fixture's morphs are playable")
        };
        let leaving = lanes(ShownStance::Leave(0), Some((None, 63, 63)));
        assert_eq!(
            flipbook_sample(clock_at_tick(500), &leaving).layer,
            30,
            "the leave slice starts at its first frame"
        );
        assert_eq!(
            lanes(ShownStance::Leave(0), Some((None, 0, 0))),
            FlipbookLanes::fixed(39),
            "a zero-length channel shows the last frame"
        );
        assert_eq!(
            lanes(ShownStance::Leave(0), None),
            FlipbookLanes::fixed(39),
            "no channel: the morph has finished"
        );
        assert_eq!(
            battle_lanes(
                Some(&atlas()),
                &record(AnimState::Idle, None),
                Tick(500),
                FlipbookPhase::in_stance(AnimState::Idle, ShownStance::Enter(0), Tick(500)),
            )
            .expect("invariant: no slice is playable"),
            FlipbookLanes::fixed(0),
            "an atlas without the morph shows layer 0"
        );
    }

    #[test]
    fn a_phase_restarts_when_its_stance_changes() {
        let phase = FlipbookPhase::new(AnimState::Idle, Tick(10));
        assert_eq!(phase.stance, ShownStance::Default);
        assert_eq!(phase.observed(AnimState::Idle, Tick(20)), phase);
        let entering = phase.observed_in(AnimState::Idle, ShownStance::Enter(0), Tick(20));
        assert_eq!(entering.since, Tick(20));
        assert_eq!(
            entering.observed_in(AnimState::Idle, ShownStance::Enter(0), Tick(30)),
            entering
        );
        assert_eq!(
            entering
                .observed_in(AnimState::Idle, ShownStance::Mode(0), Tick(40))
                .since,
            Tick(40)
        );
    }

    /// A registry with the default [`atlas`] of unit type 0 and, for `loaded`, that kind's
    /// loaded atlas. Synthetic metadata without pixels: no loaded media ship yet.
    fn load_registry(loaded: Option<(ResourceKind, FlipbookAtlasMeta)>) -> FlipbookRegistry {
        let mut registry = FlipbookRegistry::default();
        registry.manifests_by_id.insert(UnitTypeId(0), atlas());
        if let Some((kind, meta)) = loaded {
            registry.bind_stance(
                UnitTypeId(0),
                AtlasStance::Load(kind),
                ModeAtlas {
                    meta,
                    texture: Handle::default(),
                },
            );
        }
        registry
    }

    /// The fixture's loaded atlas: a Walk and nothing else, as the media request asks for.
    fn walk_only() -> FlipbookAtlasMeta {
        let mut meta = atlas();
        meta.name = "fixture-load".to_owned();
        meta.actions.retain(|state, _| *state == AnimState::Walk);
        meta
    }

    /// `record` of unit type 0 carrying `carried`.
    fn carrying(anim_state: AnimState, carried: Option<ResourceKind>) -> BubbleRenderInstance {
        BubbleRenderInstance {
            unit_type: UnitTypeId(0),
            carried,
            ..record(anim_state, None)
        }
    }

    /// The stance and the name of the atlas `registry` shows for `record`.
    fn shown(
        registry: &FlipbookRegistry,
        record: &BubbleRenderInstance,
    ) -> (ShownStance, Option<String>) {
        let action = displayed_action(registry.get_meta(record.unit_type), record);
        let stance = registry.shown_stance(record, action);
        let (meta, _) = registry.shown_atlas(record.unit_type, stance);
        (stance, meta.map(|meta| meta.name.clone()))
    }

    #[test]
    fn a_load_shows_its_atlas_only_where_it_is_bound_and_has_the_state() {
        let default = (ShownStance::Default, Some(atlas().name));
        let gas = Some(ResourceKind::Gas);
        // Nothing shipped: a load changes nothing.
        let none = load_registry(None);
        assert_eq!(shown(&none, &carrying(AnimState::Walk, gas)), default);

        let registry = load_registry(Some((ResourceKind::Gas, walk_only())));
        assert_eq!(
            shown(&registry, &carrying(AnimState::Walk, gas)),
            (
                ShownStance::Loaded(ResourceKind::Gas),
                Some("fixture-load".to_owned())
            )
        );
        // No load, the other kind, and the states without a loaded clip keep the default atlas.
        for record in [
            carrying(AnimState::Walk, None),
            carrying(AnimState::Walk, Some(ResourceKind::Mineral)),
            carrying(AnimState::Idle, gas),
            carrying(AnimState::Attack, gas),
        ] {
            assert_eq!(shown(&registry, &record), default, "{record:?}");
        }
        // A mode or a switch keeps what it showed before loads existed.
        for (mode, transition) in [(Some(0), None), (None, Some((Some(0), 40, 72)))] {
            let record = in_stance(carrying(AnimState::Walk, gas), mode, transition);
            assert_eq!(shown(&registry, &record), default);
        }
    }

    /// The stride goes on through a delivery: same start, so the same layer of the same clip.
    #[test]
    fn a_change_of_load_alone_does_not_restart_the_clip() {
        let minerals = ShownStance::Loaded(ResourceKind::Mineral);
        let laden = FlipbookPhase::in_stance(AnimState::Walk, minerals, Tick(10));
        let delivered = laden.observed(AnimState::Walk, Tick(50));
        assert_eq!(delivered, FlipbookPhase::new(AnimState::Walk, Tick(10)));
        assert_eq!(
            delivered.observed_in(AnimState::Walk, minerals, Tick(60)),
            laden
        );
        // A damaged worker's walk goes on too when the loaded atlas has no damaged variant.
        let damage = ShownDamage {
            latched: true,
            shown: true,
        };
        let hurt = FlipbookPhase::shown(AnimState::Walk, ShownStance::Default, damage, Tick(10));
        let hidden = ShownDamage {
            shown: false,
            ..damage
        };
        let picked = hurt.observed_shown(AnimState::Walk, minerals, hidden, Tick(50));
        assert_eq!((picked.since, picked.damaged), (Tick(10), true));
        // Another action, or a mode, starts its clip anew.
        assert_eq!(
            laden.observed(AnimState::Idle, Tick(50)).since,
            Tick(50),
            "the worker stopped"
        );
        assert_eq!(
            laden
                .observed_in(AnimState::Walk, ShownStance::Mode(0), Tick(50))
                .since,
            Tick(50)
        );
    }

    /// The shipped rule's shape: damaged below 0.333, back at 0.40.
    fn rule() -> DamagedLook {
        DamagedLook {
            format_version: 1,
            enter_below: 0.333,
            leave_at: 0.40,
        }
    }

    /// [`atlas`] with a damaged Idle of six looping frames at layers 40..46 (a companion's
    /// slice, composed after the identity's frames) and a damaged Attack at 46..52.
    fn damaged_atlas() -> FlipbookAtlasMeta {
        let mut meta = atlas();
        let slice = |start_frame, looping| ActionSlice {
            start_frame,
            frame_count: 6,
            looping,
            hold_last_frame: false,
            duration_ms: Some(1200),
        };
        meta.total_frames = 52;
        meta.damaged = BTreeMap::from([
            (AnimState::Idle, slice(40, true)),
            (AnimState::Attack, slice(46, false)),
        ]);
        meta
    }

    #[test]
    fn the_damaged_latch_enters_below_and_leaves_at_its_edges() {
        let rule = rule();
        for previous in [None, Some(false)] {
            assert!(damaged_look(previous, 0.0, &rule), "{previous:?}");
            assert!(damaged_look(previous, 0.332, &rule), "{previous:?}");
            assert!(
                !damaged_look(previous, 0.333, &rule),
                "{previous:?}: at the edge"
            );
            assert!(
                !damaged_look(previous, 0.36, &rule),
                "{previous:?}: in the band"
            );
            assert!(!damaged_look(previous, 0.40, &rule), "{previous:?}");
            assert!(!damaged_look(previous, 1.0, &rule), "{previous:?}");
        }
        let latched = Some(true);
        assert!(damaged_look(latched, 0.0, &rule));
        assert!(damaged_look(latched, 0.333, &rule), "in the band it stays");
        assert!(damaged_look(latched, 0.399, &rule), "just below leave_at");
        assert!(
            !damaged_look(latched, 0.40, &rule),
            "at leave_at it unlatches"
        );
        assert!(!damaged_look(latched, 1.0, &rule));
        // NaN never changes the latch.
        assert!(!damaged_look(None, f32::NAN, &rule));
        assert!(!damaged_look(Some(false), f32::NAN, &rule));
        assert!(damaged_look(Some(true), f32::NAN, &rule));
    }

    #[test]
    fn the_damaged_slice_shows_only_when_latched_and_authored() {
        let damaged = damaged_atlas();
        let plain = atlas();
        assert!(shows_damaged(Some(&damaged), AnimState::Idle, true));
        assert!(!shows_damaged(Some(&damaged), AnimState::Idle, false));
        assert!(
            !shows_damaged(Some(&damaged), AnimState::Walk, true),
            "no damaged Walk: the undamaged Walk shows"
        );
        assert!(!shows_damaged(Some(&plain), AnimState::Idle, true));
        assert!(!shows_damaged(None, AnimState::Idle, true));
        assert_eq!(
            ShownDamage::of(Some(&damaged), AnimState::Walk, true),
            ShownDamage {
                latched: true,
                shown: false
            }
        );
        assert_eq!(
            shown_slice(&damaged, AnimState::Idle, true).map(|slice| slice.start_frame),
            Some(40)
        );
        assert_eq!(
            shown_slice(&damaged, AnimState::Idle, false).map(|slice| slice.start_frame),
            Some(0)
        );
    }

    #[test]
    fn since_restarts_on_a_shown_slice_change_only() {
        let meta = damaged_atlas();
        let walking = FlipbookPhase::new(AnimState::Walk, Tick(10));
        // Latching while walking (no damaged Walk) restarts nothing.
        let hurt_walk = walking.observed_shown(
            AnimState::Walk,
            ShownStance::Default,
            ShownDamage::of(Some(&meta), AnimState::Walk, true),
            Tick(20),
        );
        assert_eq!(hurt_walk.since, Tick(10));
        assert!(hurt_walk.damaged && !hurt_walk.shows_damaged);
        // Stopping while latched shows the damaged Idle at once, from that tick.
        let hurt_idle = hurt_walk.observed_shown(
            AnimState::Idle,
            ShownStance::Default,
            ShownDamage::of(Some(&meta), AnimState::Idle, true),
            Tick(30),
        );
        assert_eq!(hurt_idle.since, Tick(30));
        assert!(hurt_idle.shows_damaged);
        // The same shown slice keeps its start.
        let later = hurt_idle.observed_shown(
            AnimState::Idle,
            ShownStance::Default,
            ShownDamage::of(Some(&meta), AnimState::Idle, true),
            Tick(40),
        );
        assert_eq!(later, hurt_idle);
        // Healing unlatches: the undamaged Idle restarts.
        let healed = later.observed_shown(
            AnimState::Idle,
            ShownStance::Default,
            ShownDamage::of(Some(&meta), AnimState::Idle, false),
            Tick(50),
        );
        assert_eq!(healed, FlipbookPhase::new(AnimState::Idle, Tick(50)));
    }

    #[test]
    fn battle_lanes_play_the_damaged_slice_when_it_shows() {
        let meta = damaged_atlas();
        let idle = record(AnimState::Idle, None);
        let damage = ShownDamage::of(Some(&meta), AnimState::Idle, true);
        let phase = FlipbookPhase::shown(AnimState::Idle, ShownStance::Default, damage, Tick(8));
        let lanes = battle_lanes(Some(&meta), &idle, Tick(9), phase)
            .expect("invariant: the fixture's damaged slice is playable");
        let damaged_slice = &meta.damaged[&AnimState::Idle];
        let expected = clip_lanes(&meta, damaged_slice, clock_at_tick(8))
            .expect("invariant: the fixture's damaged slice is playable");
        assert_eq!(lanes, expected);
        assert_eq!(flipbook_layer(clock_at_tick(8), &lanes), 40);
        // The undamaged phase plays the Idle slice.
        let plain = battle_lanes(
            Some(&meta),
            &idle,
            Tick(9),
            FlipbookPhase::new(AnimState::Idle, Tick(8)),
        )
        .expect("invariant: the fixture's Idle slice is playable");
        assert_eq!(flipbook_layer(clock_at_tick(8), &plain), 0);
        // A damaged Attack without a swing loops its own slice from clock 0 (B-156).
        let attack = record(AnimState::Attack, None);
        let phase = FlipbookPhase::shown(
            AnimState::Attack,
            ShownStance::Default,
            ShownDamage::of(Some(&meta), AnimState::Attack, true),
            Tick(3),
        );
        let lanes = battle_lanes(Some(&meta), &attack, Tick(5), phase)
            .expect("invariant: the fixture's damaged Attack is playable");
        assert_eq!(flipbook_layer(0, &lanes), 46);
        // The scene form plays the same slice.
        let scene = scene_lanes_shown(Some(&meta), AnimState::Idle, true, None, 77)
            .expect("invariant: the fixture's damaged slice is playable");
        assert_eq!(flipbook_layer(77, &scene), 40);
        assert_eq!(
            scene_lanes(Some(&meta), AnimState::Idle, None, 77),
            scene_lanes_shown(Some(&meta), AnimState::Idle, false, None, 77)
        );
    }

    #[test]
    fn a_mode_atlas_shows_its_own_attack_during_an_immobile_attack_cycle() {
        let meta = mode_atlas();
        let sieged = in_stance(record(AnimState::Idle, Some(swing(4))), Some(0), None);
        assert_eq!(displayed_action(Some(&meta), &sieged), AnimState::Attack);
    }

    fn record(anim_state: AnimState, attack_swing: Option<AttackSwing>) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(7),
            shape: ShapeKind::UnitSphere,
            silhouette: sim_types::SilhouetteClass::LightProngs,
            unit_type: UnitTypeId(1),
            owner: PlayerId(0),
            world_pos: [0.0; 3],
            ground_z: 0.0,
            radius: 0.5,
            velocity: [0.0; 2],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: sim_types::WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state,
            attack_swing,
            hp_ratio: 1.0,
            shield_ratio: 1.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: sim_types::Concealment::None,
            speed_boosted: false,
            stance: sim_types::StanceView::default(),
            status: sim_types::StatusFlags::default(),
            construction_hp_ratio: None,
            raises_itself: false,
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    fn swing(elapsed_ticks: u16) -> AttackSwing {
        AttackSwing {
            elapsed_ticks,
            damage_point_ticks: 2,
            period_ticks: 15,
        }
    }

    /// Lanes of `record` presented at `tick`, displaying what the rules say since `since`.
    fn lanes_at(record: &BubbleRenderInstance, tick: u32, since: u32) -> FlipbookLanes {
        let meta = atlas();
        let phase = FlipbookPhase::new(displayed_action(Some(&meta), record), Tick(since));
        battle_lanes(Some(&meta), record, Tick(tick), phase)
            .expect("invariant: the fixture's slices are playable")
    }

    #[test]
    fn the_presented_clock_is_ticks_and_the_floored_fraction() {
        assert_eq!(presented_clock(Tick(0), 0.0), 0);
        assert_eq!(presented_clock(Tick(3), 0.0), 3 * 1024);
        assert_eq!(presented_clock(Tick(3), 0.5), 3 * 1024 + 512);
        assert_eq!(presented_clock(Tick(3), 0.999_999_9), 3 * 1024 + 1023);
        assert_eq!(presented_clock(Tick(3), 1.0), 3 * 1024 + 1023, "clamped");
        assert_eq!(presented_clock(Tick(3), -1.0), 3 * 1024, "clamped");
        // The clock wraps with the tick count, as the shader's u32 does.
        assert_eq!(presented_clock(Tick(u32::MAX), 0.0), u32::MAX - 1023);
        assert_eq!(presented_clock(Tick(1 << 22), 0.0), 0);
    }

    #[test]
    fn the_elapsed_clock_counts_25_ticks_a_second() {
        assert_eq!(elapsed_clock(Duration::ZERO), 0);
        assert_eq!(elapsed_clock(Duration::from_millis(40)), 1024);
        assert_eq!(elapsed_clock(Duration::from_secs(1)), 25 * 1024);
        // 2^32 units are 167 772.16 s: the clock wraps there.
        assert_eq!(elapsed_clock(Duration::from_secs(167_773)), 21_504);
    }

    #[test]
    fn the_cooldown_and_the_first_tick_of_a_swing_display_attack() {
        let meta = atlas();
        let shown = |anim, swing| displayed_action(Some(&meta), &record(anim, swing));
        assert_eq!(shown(AnimState::Attack, Some(swing(1))), AnimState::Attack);
        assert_eq!(shown(AnimState::Idle, Some(swing(0))), AnimState::Attack);
        assert_eq!(shown(AnimState::Idle, Some(swing(9))), AnimState::Attack);
        assert_eq!(shown(AnimState::Idle, None), AnimState::Idle);
        // A stutter step walks, even in cooldown.
        assert_eq!(shown(AnimState::Walk, Some(swing(9))), AnimState::Walk);
        assert_eq!(
            shown(AnimState::Constructing, None),
            AnimState::Constructing
        );
        // Without an Attack slice the cooldown stays Idle.
        let mut no_attack = atlas();
        no_attack.actions.remove(&AnimState::Attack);
        assert_eq!(
            displayed_action(Some(&no_attack), &record(AnimState::Idle, Some(swing(9)))),
            AnimState::Idle
        );
        assert_eq!(
            displayed_action(None, &record(AnimState::Idle, Some(swing(9)))),
            AnimState::Idle
        );
    }

    #[test]
    fn the_release_tick_shows_the_attack_slice_first_layer() {
        // A swing that began at tick 100 releases at 102 and lasts 15 ticks.
        let mut lanes = None;
        for elapsed in 0..15u16 {
            let tick = 100 + u32::from(elapsed);
            let anim = if elapsed <= 6 {
                AnimState::Attack
            } else {
                AnimState::Idle
            };
            let at = lanes_at(&record(anim, Some(swing(elapsed))), tick, 0);
            assert_eq!(*lanes.get_or_insert(at), at, "constant through the cycle");
            let layer = flipbook_layer(tick * 1024, &at);
            match elapsed {
                2 => assert_eq!(layer, 20, "release"),
                1 => assert_eq!(layer, 29, "the tick before shows the last layer"),
                _ => assert!((20..30).contains(&layer)),
            }
        }
        let lanes = lanes.expect("invariant: the loop above ran");
        assert_eq!(lanes.period, 15 * 1024);
        assert_eq!(
            lanes.mode,
            FlipbookMode::Loop as u32 | ANIM_BLEND_BIT | ANIM_NO_WRAP_BIT,
            "the slice is not a loop: it blends, but never from its last layer into its first"
        );
        // The next swing at the same period gives the same lanes: no material changes.
        let next = lanes_at(&record(AnimState::Idle, Some(swing(0))), 115, 0);
        assert_eq!(next, lanes);
        // A swing at another phase moves the offset so its own release shows layer 20.
        let late = lanes_at(&record(AnimState::Attack, Some(swing(2))), 119, 0);
        assert_eq!(flipbook_layer(119 * 1024, &late), 20);
        assert_ne!(late, lanes);
    }

    #[test]
    fn an_attack_without_a_swing_takes_its_lanes_from_the_record_alone() {
        // B-156: a published Attack with no swing (a unit that walked through its swing and
        // stopped) must not take its origin from the tick the client saw it start, or one-tick
        // and five-tick frame grouping draw different lanes from identical records.
        let attack = record(AnimState::Attack, None);
        let lanes = lanes_at(&attack, 689, 674);
        for (tick, since) in [(689, 679), (689, 689), (700, 674), (12_345, 12_000)] {
            assert_eq!(
                lanes_at(&attack, tick, since),
                lanes,
                "at {tick} since {since}"
            );
        }
        // It is the scene's sustained swing on the shared clock: the slice at its clip speed,
        // looped from clock time 0, blending but never past the fixture's one-shot slice's end.
        assert_eq!(
            lanes,
            scene_lanes(Some(&atlas()), AnimState::Attack, None, 0)
                .expect("invariant: the fixture's Attack slice is playable")
        );
        assert_eq!(
            lanes.mode,
            FlipbookMode::Loop as u32 | ANIM_BLEND_BIT | ANIM_NO_WRAP_BIT
        );
        assert_eq!(flipbook_layer(0, &lanes), 20);
    }

    #[test]
    fn free_loops_start_at_their_first_layer_and_play_at_the_atlas_rate() {
        let walk = record(AnimState::Walk, None);
        let lanes = lanes_at(&walk, 500, 480);
        // 10 frames at 15 frames per second: 2/3 s, 50/3 ticks.
        assert_eq!(lanes.period, 10 * 25 * 1024 / 15);
        assert_eq!(lanes.mode, FlipbookMode::Loop as u32 | ANIM_BLEND_BIT);
        assert_eq!(
            flipbook_layer(480 * 1024, &lanes),
            10,
            "first layer at since"
        );
        assert_eq!(flipbook_layer(481 * 1024, &lanes), 10);
        assert_eq!(flipbook_layer(482 * 1024, &lanes), 11);
        // The lanes do not depend on the presented tick, only on since.
        assert_eq!(lanes_at(&walk, 900, 480), lanes);
        // A one-shot slice plays once from since.
        let mut once = atlas();
        if let Some(walk) = once.actions.get_mut(&AnimState::Walk) {
            walk.looping = false;
            walk.hold_last_frame = true;
        }
        let phase = FlipbookPhase::new(AnimState::Walk, Tick(480));
        let lanes =
            battle_lanes(Some(&once), &walk, Tick(500), phase).expect("invariant: playable");
        assert_eq!(
            lanes,
            FlipbookLanes::once(
                FlipbookSpan::new(10, 10, 10 * 25 * 1024 / 15).expect("invariant: valid"),
                480 * 1024,
                true,
                true,
            )
        );
    }

    #[test]
    fn a_foundation_shows_the_layer_of_its_build_progress() {
        let mut foundation = record(AnimState::Constructing, None);
        for (progress, layer) in [
            (0.0, 30),
            (0.099_99, 30),
            (0.1, 31),
            (0.5, 35),
            (0.999_984_74, 39),
            (1.0, 39),
        ] {
            foundation.build_or_queue_progress = Some(progress);
            assert_eq!(
                lanes_at(&foundation, 10, 0),
                FlipbookLanes::fixed(layer),
                "progress {progress}"
            );
        }
        // Every published step k/65536 lands on ⌊k · 10 / 65536⌋ exactly.
        for k in [6553_u16, 6554, 13_107, 65_535] {
            foundation.build_or_queue_progress = Some(f32::from(k) / 65_536.0);
            assert_eq!(
                lanes_at(&foundation, 10, 0).base,
                30 + u32::from(k) * 10 / 65_536,
                "step {k}"
            );
        }
    }

    #[test]
    fn an_action_without_a_slice_shows_layer_zero() {
        let cast = record(AnimState::Cast, None);
        assert_eq!(lanes_at(&cast, 10, 0), FlipbookLanes::fixed(0));
        let phase = FlipbookPhase::new(AnimState::Idle, Tick(0));
        assert_eq!(
            battle_lanes(None, &record(AnimState::Idle, None), Tick(5), phase),
            Ok(FlipbookLanes::fixed(0))
        );
    }

    /// D-6: a slice whose manifest states its play time lasts that long, whatever the atlas rate.
    #[test]
    fn a_slice_with_a_duration_lasts_its_duration_of_presented_time() {
        let mut meta = atlas();
        let walk = meta
            .actions
            .get_mut(&AnimState::Walk)
            .expect("invariant: the fixture has a Walk slice");
        walk.duration_ms = Some(4_000);
        let slice = *walk;
        // 4000 ms is 100 ticks of 40 ms: 102 400 clock units.
        assert_eq!(slice_period(&meta, &slice), 4_000 * 1024 / 40);
        let since = 480;
        let lanes = lanes_at_with(&meta, &record(AnimState::Walk, None), 500, since);
        let start = since * 1024;
        assert_eq!(flipbook_layer(start, &lanes), 10, "first layer at since");
        // Ten frames over 4000 ms: frame k shows from k · 400 ms, 10 ticks per frame.
        assert_eq!(flipbook_layer(start + 10 * 1024 - 1, &lanes), 10);
        assert_eq!(flipbook_layer(start + 10 * 1024, &lanes), 11);
        assert_eq!(
            flipbook_layer(start + 100 * 1024 - 1, &lanes),
            19,
            "last frame at 3999 ms"
        );
        assert_eq!(
            flipbook_layer(start + 100 * 1024, &lanes),
            10,
            "loops after 4000 ms"
        );
        // Without a duration the atlas rate is used: 10 frames at 15 fps.
        meta.actions
            .get_mut(&AnimState::Walk)
            .expect("invariant: the fixture has a Walk slice")
            .duration_ms = None;
        assert_eq!(
            slice_period(&meta, &meta.actions[&AnimState::Walk]),
            10 * 25 * 1024 / 15
        );
    }

    /// Lanes of `record` in atlas `meta` presented at `tick`, displaying what the rules say since
    /// `since`.
    fn lanes_at_with(
        meta: &FlipbookAtlasMeta,
        record: &BubbleRenderInstance,
        tick: u32,
        since: u32,
    ) -> FlipbookLanes {
        let phase = FlipbookPhase::new(displayed_action(Some(meta), record), Tick(since));
        battle_lanes(Some(meta), record, Tick(tick), phase)
            .expect("invariant: the fixture's slices are playable")
    }

    /// Lanes of the fixture atlas in a scene without a battle.
    fn scene_at(action: AnimState, progress: Option<f32>, since: u32) -> FlipbookLanes {
        scene_lanes(Some(&atlas()), action, progress, since)
            .expect("invariant: the fixture's slices are playable")
    }

    #[test]
    fn scene_loops_start_at_their_first_layer_and_match_the_battle() {
        let since = 480 * 1024 + 37;
        let walk = scene_at(AnimState::Walk, None, since);
        assert_eq!(walk.period, 10 * 25 * 1024 / 15, "the clip's own speed");
        assert_eq!(flipbook_layer(since, &walk), 10, "first layer at since");
        assert_eq!(flipbook_layer(since + walk.period - 1, &walk), 19);
        assert_eq!(flipbook_layer(since + walk.period, &walk), 10, "loops");
        // The battle's free loop with the same start gives the same lanes.
        assert_eq!(
            scene_at(AnimState::Walk, None, 480 * 1024),
            lanes_at(&record(AnimState::Walk, None), 500, 480)
        );
    }

    #[test]
    fn a_scene_attack_is_a_sustained_loop_blending_to_the_last_frame_of_a_one_shot_clip() {
        // The fixture's Attack slice plays once in the manifest; with no swing to time it, the
        // scene loops it at the clip's speed, as the battle loops its Attack.
        let since = 1_000;
        let attack = scene_at(AnimState::Attack, None, since);
        assert_eq!(
            attack.mode,
            FlipbookMode::Loop as u32 | ANIM_BLEND_BIT | ANIM_NO_WRAP_BIT,
            "blends, never from the last layer into the first"
        );
        assert_eq!(flipbook_layer(since, &attack), 20);
        assert_eq!(flipbook_layer(since + attack.period, &attack), 20);
        assert_eq!(flipbook_layer(since + attack.period - 1, &attack), 29);
    }

    #[test]
    fn a_scene_foundation_and_a_missing_slice_match_the_battle() {
        assert_eq!(
            scene_at(AnimState::Constructing, Some(0.5), 77),
            FlipbookLanes::fixed(35)
        );
        assert_eq!(
            scene_at(AnimState::Constructing, None, 77),
            FlipbookLanes::fixed(39),
            "no progress counts as finished"
        );
        assert_eq!(scene_at(AnimState::Cast, None, 77), FlipbookLanes::fixed(0));
        assert_eq!(
            scene_lanes(None, AnimState::Idle, None, 77),
            Ok(FlipbookLanes::fixed(0))
        );
        let mut meta = atlas();
        meta.fps = 0;
        assert!(scene_lanes(Some(&meta), AnimState::Idle, None, 0).is_err());
    }

    #[test]
    fn an_unplayable_slice_is_a_typed_error() {
        let mut meta = atlas();
        meta.fps = 0;
        let idle = record(AnimState::Idle, None);
        let phase = FlipbookPhase::new(AnimState::Idle, Tick(0));
        assert_eq!(
            battle_lanes(Some(&meta), &idle, Tick(0), phase),
            Err(FlipbookLanesError::ZeroPeriod)
        );
        let mut meta = atlas();
        meta.fps = 1;
        if let Some(idle) = meta.actions.get_mut(&AnimState::Idle) {
            idle.frame_count = 2000;
        }
        assert!(matches!(
            battle_lanes(Some(&meta), &idle, Tick(0), phase),
            Err(FlipbookLanesError::TooLong { count: 2000, .. })
        ));
        let attack = record(
            AnimState::Attack,
            Some(AttackSwing {
                elapsed_ticks: 0,
                damage_point_ticks: 0,
                period_ticks: 0,
            }),
        );
        let phase = FlipbookPhase::new(AnimState::Attack, Tick(0));
        assert_eq!(
            battle_lanes(Some(&atlas()), &attack, Tick(0), phase),
            Err(FlipbookLanesError::ZeroPeriod)
        );
    }

    #[test]
    fn a_phase_restarts_only_when_the_action_changes() {
        let phase = FlipbookPhase::new(AnimState::Idle, Tick(4));
        assert_eq!(phase.observed(AnimState::Idle, Tick(90)), phase);
        assert_eq!(
            phase.observed(AnimState::Walk, Tick(90)),
            FlipbookPhase::new(AnimState::Walk, Tick(90))
        );
    }

    #[test]
    fn the_battle_uniform_holds_the_attack_through_the_cycle() {
        let meta = atlas();
        let style = PlayerStyle {
            srgb: [1.0; 3],
            linear: Vec4::ONE,
            ui: bevy_egui::egui::Color32::WHITE,
        };
        let pack = |anim, elapsed: u16, is_attacking, tick: u32| {
            let mut bubble = record(anim, Some(swing(elapsed)));
            bubble.is_attacking = is_attacking;
            let phase = FlipbookPhase::new(displayed_action(Some(&meta), &bubble), Tick(0));
            battle_uniform(Some(&meta), &bubble, style, Tick(tick), phase)
                .expect("invariant: playable")
        };
        // Windup, then cooldown: the weapon's sub-phases change no lane the shader reads.
        let windup = pack(AnimState::Attack, 1, true, 101);
        let cooldown = pack(AnimState::Idle, 9, false, 109);
        assert!(windup.renders_same_as(&cooldown));
        assert_eq!(windup.anim_state, AnimState::Attack as u32);
        assert_eq!(windup.is_attacking, 1);
    }
}
