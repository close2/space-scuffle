//! Mist pillar material, GPU uniform, critically damped lean filter, terrain height grid, and
//! per-frame synchronization for raised archetypes (plan
//! `2026-11-28-raised-bubble-mist-pillar` D-6, D-8, D-9, D-10, D-12, D-14).
//!
//! # Responsibility
//! - Owns [`MistPillarUniformGpu`] and [`MistPillarMaterial`], bound alongside the shared
//!   [`FLIPBOOK_CLOCK_BUFFER`] so time-driven downward and radial mist scroll never writes a
//!   material asset.
//! - Owns [`RaisedPillarState`] (critically damped foot-lean filter and cached `9 × 9` terrain
//!   height grid) and [`RaisedPillarChildren`] (handles to the column and ground-sheet proxy child
//!   entities spawned on every bubble render entity for render-pool uniformity).
//! - Owns [`PillarPose`] (used by [`IndicatorPose`](crate::indicators::IndicatorPose) at spawn
//!   and reuse) and [`update_pillars_system`], which updates transforms, visibility from
//!   [`presence_of`], pillar uniforms and `ShellUniformGpu::body.x` compare-first so steady frames
//!   modify nothing.
//!
//! # How it fits
//! Every bubble render entity receives the two hidden cylinder proxies at spawn; non-raised
//! archetypes keep them hidden (`Visibility::Hidden`). Raised archetypes show them according to
//! [`Presence`], sharing the parent bubble's [`FootRippleState`] and feeding live `foot_lean` into
//! [`effects::systems`](crate::effects::systems) for foot-plane strike placement.
//!
//! # Invariants
//! - `MistPillarUniformGpu` layout is 448 bytes and 16-byte aligned, matching `mist_pillar.wgsl`.
//! - No heap allocations occur in steady state (`RaisedPillarState` is fixed-size `Copy`).
//! - Height grids are rewritten only when the foot moves more than `0.25` grid cell, and uniforms
//!   are written compare-first, so standing raised units emit zero `AssetEvent::Modified` events.

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendState, CompareFunction, Face, ShaderRef,
};
use bevy::render::storage::ShaderStorageBuffer;
use sim_map::SimMap;
use sim_types::enums::ShapeKind;
use sim_types::{Concealment, TICKS_PER_SECOND};

use crate::battle_pipeline::fog::{presence_of, BattleFog};
use crate::battle_pipeline::session::BattleSession;
use crate::bubble_shader::{sync_bubble_body_glow, BubbleDomeMaterial, BubbleInstance};
use crate::flipbook_clock::{FlipbookClockPlugin, FLIPBOOK_CLOCK_BUFFER};
use crate::player_presentation::PlayerStyle;
use crate::render_pool::ParkedBattleBubble;

use super::ground::clamped_sim_pos;
use super::looks::{PillarLookF32, RaisedLook, RaisedLooks};
use super::ripple::{FootRippleState, NO_RIPPLE_AGE};

/// Critically damped lean filter half-life in seconds (plan D-6).
pub const LEAN_SETTLE_HALF_LIFE: f32 = 0.12;

/// Solution to `(1 + u) * exp(-u) = 0.5`, relating half-life `T` to angular frequency `u / T`.
const CRITICALLY_DAMPED_HALF_LIFE_FACTOR: f32 = 1.678_347;

/// Extinction density multiplier when a cloaked raised unit is visible to its owner or a detector
/// (plan D-14).
pub const CLOAK_PILLAR_SHARE: f32 = 0.35;

/// Side length of the per-pillar terrain height grid (plan D-9: `9 × 9 = 81` samples).
pub const HEIGHT_GRID_SIDE: usize = 9;

/// Number of `Vec4` slots holding the `9 × 9` height grid (`ceil(81 / 4) = 21`).
pub const HEIGHT_GRID_PACKED: usize = 21;

/// World-unit margin added outside `sheet_radius + lean_limit` for the height grid half-width
/// (plan D-9).
pub const GRID_MARGIN: f32 = 0.35;

/// Fraction of one height-grid cell the foot must move before rewriting the height grid (plan D-9).
pub const GRID_REWRITE_CELL_THRESHOLD: f32 = 0.25;

/// Padding below the lowest height-grid sample for proxy Y bounds (plan D-10).
pub const PILLAR_BOTTOM_PAD: f32 = 0.05;

/// Height above the highest height-grid sample covered by the ground-sheet proxy (plan D-10).
pub const SHEET_DEPTH: f32 = 0.7;

/// View-depth bias applied to the column proxy so it sorts behind its own bubble even at grazing
/// camera angles (plan D-10).
pub const COLUMN_DEPTH_BIAS: f32 = -1.5;

const COLUMN_MOUTH_TOP_DROP: f32 = 0.10;
const COLUMN_MIN_HEIGHT: f32 = 0.2;

/// Marker component on the column proxy child entity of a bubble render entity.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct MistPillarColumnMarker;

/// Marker component on the ground-sheet proxy child entity of a bubble render entity.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct MistPillarSheetMarker;

/// Child entities of a bubble render entity holding the mist pillar column and ground-sheet
/// proxies (spawned on every bubble for render-pool uniformity; hidden unless raised).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RaisedPillarChildren {
    /// Column proxy entity (`part = 0`).
    pub column: Entity,
    /// Ground-sheet proxy entity (`part = 1`).
    pub sheet: Entity,
}

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use super::HEIGHT_GRID_PACKED;
    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// GPU uniform buffer struct matching `struct MistPillarUniform` in `mist_pillar.wgsl`.
    // PERFORMANCE RATIONALE:
    // Why: WebGPU uniform buffers require 16-byte alignment and std140 array strides; packing 81
    //      terrain heights into 21 `vec4`s avoids a separate terrain height texture binding and
    //      upload path for one effect (plan D-9).
    // What: Seven header `Vec4` lanes (112 B) + 21 packed `Vec4` height lanes (336 B) = 448 B.
    // Trade-off: 336 bytes of uniform per raised pillar material, updated only when the foot moves
    //      more than a quarter grid cell.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct MistPillarUniformGpu {
        /// World-space bubble centre (XYZ) and drawn sphere radius (W).
        pub bubble_centre_radius: Vec4,
        /// Linear team colour (RGB) and effective extinction density scale (W).
        pub team_tint_density: Vec4,
        /// `top_radius` (X), `foot_radius` (Y), `spread` (Z), `flow_speed` (W).
        pub radii: Vec4,
        /// `noise_scale` (X), `ripple_speed` (Y), `ripple_age` (Z), `foot_ground_y` (W).
        pub noise_ripple: Vec4,
        /// Leaned foot offset `(dx, dz)` in world units (XY), `part` (`0.0` column, `1.0` sheet)
        /// (Z), and height-grid half-width (W).
        pub lean_part: Vec4,
        /// Height-grid centre `(x, z)` in world units (XY), `grid_min_y` (Z), `grid_max_y` (W).
        pub grid_origin: Vec4,
        /// Column `y_min` (X), `y_max` (Y), `column_proxy_radius` (Z), `sheet_proxy_radius` (W).
        pub proxy_bounds: Vec4,
        /// Row-major `9 × 9` terrain height grid (`81` floats packed 4 per `Vec4`).
        pub heights: [Vec4; HEIGHT_GRID_PACKED],
    }
}
pub use gpu_layout::MistPillarUniformGpu;

impl Default for MistPillarUniformGpu {
    fn default() -> Self {
        Self {
            bubble_centre_radius: Vec4::new(0.0, 3.0, 0.0, 1.0),
            team_tint_density: Vec4::ZERO,
            radii: Vec4::new(1.0, 0.85, 1.45, 1.8),
            noise_ripple: Vec4::new(3.7, 7.5, NO_RIPPLE_AGE, 0.0),
            lean_part: Vec4::new(0.0, 0.0, 0.0, 2.0),
            grid_origin: Vec4::ZERO,
            proxy_bounds: Vec4::new(-0.05, 2.9, 2.1, 2.35),
            heights: [Vec4::ZERO; HEIGHT_GRID_PACKED],
        }
    }
}

impl MistPillarUniformGpu {
    /// Returns `true` when this material renders the ground-sheet proxy (`part == 1`).
    #[must_use]
    pub fn is_sheet(&self) -> bool {
        self.lean_part.z > 0.5
    }

    /// Returns a copy with `part` set (`false` = column, `true` = sheet).
    #[must_use]
    pub fn with_part(mut self, is_sheet: bool) -> Self {
        self.lean_part.z = if is_sheet { 1.0 } else { 0.0 };
        self
    }
}

/// Custom Bevy 3D material rendering one part (column or ground sheet) of a raised unit's mist
/// pillar (`assets/shaders/mist_pillar.wgsl`, plan D-8, D-10).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct MistPillarMaterial {
    /// Raymarch geometry, lean, ripple and 9×9 terrain height grid uniform.
    #[uniform(0)]
    pub uniform: MistPillarUniformGpu,
    /// Shared presented battle clock buffer, never modifying the material asset when time passes.
    #[storage(1, read_only, visibility(fragment))]
    pub flipbook_clock: Handle<ShaderStorageBuffer>,
}

impl MistPillarMaterial {
    /// Creates a new pillar material bound to the shared [`FLIPBOOK_CLOCK_BUFFER`].
    #[must_use]
    pub fn new(uniform: MistPillarUniformGpu) -> Self {
        Self {
            uniform,
            flipbook_clock: FLIPBOOK_CLOCK_BUFFER,
        }
    }
}

impl Material for MistPillarMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/mist_pillar.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/mist_pillar.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn depth_bias(&self) -> f32 {
        if self.uniform.is_sheet() {
            0.0
        } else {
            COLUMN_DEPTH_BIAS
        }
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline<Self>,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &bevy::render::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
            depth_stencil.depth_write_enabled = false;
            depth_stencil.depth_compare = CompareFunction::Always;
        }
        if let Some(fragment) = descriptor.fragment.as_mut() {
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
            }
        }
        Ok(())
    }
}

/// Registers [`MistPillarMaterial`], the shared clock plugin (if absent), and [`update_pillars_system`].
pub struct MistPillarPlugin;

impl Plugin for MistPillarPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FlipbookClockPlugin>() {
            app.add_plugins(FlipbookClockPlugin);
        }
        app.add_plugins(MaterialPlugin::<MistPillarMaterial>::default())
            .add_systems(
                Update,
                update_pillars_system
                    .after(crate::effects::stance::present_stances)
                    .in_set(crate::battle_pipeline::BattleSet::Present),
            );
    }
}

/// Computes the target foot lean offset `[dx, dy]` in world `(x, z)` from snapshot velocity
/// (world units per tick), capped to `look.lean_limit` (plan D-6).
#[must_use]
pub fn target_foot_lean(velocity_per_tick: [f32; 2], look: &PillarLookF32) -> Vec2 {
    let vel_u_per_s =
        Vec2::new(velocity_per_tick[0], velocity_per_tick[1]) * f32::from(TICKS_PER_SECOND);
    let raw = -vel_u_per_s * look.lean_seconds;
    if !raw.is_finite() {
        return Vec2::ZERO;
    }
    raw.clamp_length_max(look.lean_limit.max(0.0))
}

/// Computes the parabolic column axis offset at normalised height `h` in `[0, 1]` (`0` at the
/// foot, `1` at the mouth) from snapshot velocity (plan D-6).
#[must_use]
pub fn column_axis_offset(velocity_per_tick: [f32; 2], look: &PillarLookF32, h: f32) -> Vec2 {
    let s = 1.0 - h.clamp(0.0, 1.0);
    target_foot_lean(velocity_per_tick, look) * (s * s)
}

/// Advances a critically damped 2D filter from `(pos, vel)` toward `target` over `dt` seconds
/// with half-life `LEAN_SETTLE_HALF_LIFE` (plan D-6).
pub fn step_critically_damped_lean(
    pos: &mut Vec2,
    vel: &mut Vec2,
    target: Vec2,
    dt: f32,
) {
    if !dt.is_finite() || dt <= 0.0 {
        return;
    }
    let omega = CRITICALLY_DAMPED_HALF_LIFE_FACTOR / LEAN_SETTLE_HALF_LIFE;
    let delta = *pos - target;
    let exp_term = (-omega * dt).exp();
    let coeff = *vel + delta * omega;
    let next_delta = (delta + coeff * dt) * exp_term;
    let next_vel = (*vel - coeff * (omega * dt)) * exp_term;
    if next_delta.length_squared() < 1.0e-10 && next_vel.length_squared() < 1.0e-10 {
        *pos = target;
        *vel = Vec2::ZERO;
    } else {
        *pos = target + next_delta;
        *vel = next_vel;
    }
}

/// Per-bubble pillar state: critically damped lean filter and cached `9 × 9` terrain height grid
/// (plan D-6, D-9).
// PERFORMANCE RATIONALE:
// Why: Re-sampling 81 `SimMap` altitudes every frame for standing units would repeat identical
//      fixed-point lookups and dirty material uniforms every frame.
// What: Retains the last sampled grid centre and packed `[Vec4; 21]` heights in fixed-size Copy
//      storage, rewriting only when the foot moves past `0.25` grid cell.
// Trade-off: 384 bytes per bubble entity (including parked entities) for zero steady-state
//      allocations and zero uniform writes while stationary.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct RaisedPillarState {
    /// Current smoothed foot lean offset `(dx, dz)` in world units.
    pub lean_pos: Vec2,
    /// Current lean filter velocity `(vx, vz)` in world units per second.
    pub lean_vel: Vec2,
    /// Last presented battle time (seconds) seen by the lean filter.
    pub last_battle_time: Option<f32>,
    /// World `(x, z)` at which `heights` was last sampled, or `None` before the first sample.
    pub grid_center: Option<Vec2>,
    /// Half-width in world units of the sampled `9 × 9` grid.
    pub grid_half_width: f32,
    /// Minimum height in `heights`.
    pub grid_min_y: f32,
    /// Maximum height in `heights`.
    pub grid_max_y: f32,
    /// Packed `9 × 9` terrain height grid (`81` floats across `21` `Vec4`s).
    pub heights: [Vec4; HEIGHT_GRID_PACKED],
}

impl Default for RaisedPillarState {
    fn default() -> Self {
        Self {
            lean_pos: Vec2::ZERO,
            lean_vel: Vec2::ZERO,
            last_battle_time: None,
            grid_center: None,
            grid_half_width: 0.0,
            grid_min_y: 0.0,
            grid_max_y: 0.0,
            heights: [Vec4::ZERO; HEIGHT_GRID_PACKED],
        }
    }
}

impl RaisedPillarState {
    /// Resets lean filter, clock memory and cached height grid (used when reusing a parked entity).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Returns the live foot lean `[dx, dy]` in map `(x, y)` coordinates.
    #[must_use]
    pub const fn foot_lean(&self) -> [f32; 2] {
        [self.lean_pos.x, self.lean_pos.y]
    }

    /// Advances the lean filter on the presented battle clock (frozen when `battle_time` stands
    /// still, i.e. while paused).
    pub fn advance_lean(
        &mut self,
        battle_time: f32,
        velocity_per_tick: [f32; 2],
        look: &PillarLookF32,
    ) {
        let target = target_foot_lean(velocity_per_tick, look);
        let dt = match self.last_battle_time {
            Some(prev) if battle_time.is_finite() => (battle_time - prev).max(0.0),
            Some(_) | None => 0.0,
        };
        if battle_time.is_finite() {
            self.last_battle_time = Some(battle_time);
        }
        step_critically_damped_lean(&mut self.lean_pos, &mut self.lean_vel, target, dt);
    }

    /// Updates the cached `9 × 9` terrain height grid around `foot_xz` if uninitialized or if
    /// `foot_xz` moved more than `0.25` cell from `self.grid_center` (plan D-9).
    ///
    /// Returns `true` if the grid was rewritten.
    pub fn refresh_height_grid(
        &mut self,
        foot_xz: Vec2,
        half_width: f32,
        map: Option<&SimMap>,
        fallback_ground: f32,
    ) -> bool {
        let hw = half_width.max(1.0e-3);
        let spans = f32::from(u8::try_from(HEIGHT_GRID_SIDE - 1).unwrap_or(8));
        let cell_size = (2.0 * hw) / spans;
        let needs_rewrite = match self.grid_center {
            None => true,
            Some(prev) => {
                (self.grid_half_width - hw).abs() > 1.0e-4
                    || prev.distance(foot_xz) > GRID_REWRITE_CELL_THRESHOLD * cell_size
            }
        };
        if !needs_rewrite {
            return false;
        }
        let mut flat_heights = [0.0_f32; HEIGHT_GRID_SIDE * HEIGHT_GRID_SIDE];
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (row, row_u8) in (0_u8..9).enumerate() {
            let wz = foot_xz.y - hw + f32::from(row_u8) * cell_size;
            for (col, col_u8) in (0_u8..9).enumerate() {
                let wx = foot_xz.x - hw + f32::from(col_u8) * cell_size;
                let h = map.map_or(fallback_ground, |m| {
                    m.terrain_altitude_at(clamped_sim_pos(m, wx, wz))
                });
                flat_heights[row * HEIGHT_GRID_SIDE + col] = h;
                min_y = min_y.min(h);
                max_y = max_y.max(h);
            }
        }
        self.heights = pack_heights(&flat_heights);
        self.grid_center = Some(foot_xz);
        self.grid_half_width = hw;
        self.grid_min_y = min_y;
        self.grid_max_y = max_y;
        true
    }
}

/// Packs 81 grid heights into 21 `Vec4` slots (trailing 3 floats zeroed).
#[must_use]
pub fn pack_heights(flat: &[f32; HEIGHT_GRID_SIDE * HEIGHT_GRID_SIDE]) -> [Vec4; HEIGHT_GRID_PACKED] {
    let mut out = [Vec4::ZERO; HEIGHT_GRID_PACKED];
    for (slot_idx, slot) in out.iter_mut().enumerate() {
        let base = slot_idx * 4;
        let get = |offset: usize| flat.get(base + offset).copied().unwrap_or(0.0);
        *slot = Vec4::new(get(0), get(1), get(2), get(3));
    }
    out
}

/// Samples a packed `9 × 9` height grid bilinearly at `xz` (Rust mirror of `sample_ground_height`).
#[must_use]
pub fn sample_height_grid(
    heights: &[Vec4; HEIGHT_GRID_PACKED],
    grid_center: Vec2,
    half_width: f32,
    xz: Vec2,
) -> f32 {
    let hw = half_width.max(1.0e-3);
    let spans = f32::from(u8::try_from(HEIGHT_GRID_SIDE - 1).unwrap_or(8));
    let max_idx = u32::try_from(HEIGHT_GRID_SIDE - 2).unwrap_or(7);
    let uv = ((xz - (grid_center - Vec2::splat(hw))) / (2.0 * hw))
        .clamp(Vec2::ZERO, Vec2::ONE)
        * spans;
    let i0 = uv.floor().as_uvec2().min(UVec2::splat(max_idx));
    let f = uv - i0.as_vec2();
    let at = |c: u32, r: u32| -> f32 {
        let idx = (r as usize) * HEIGHT_GRID_SIDE + (c as usize);
        heights[idx >> 2][idx & 3]
    };
    let h00 = at(i0.x, i0.y);
    let h10 = at(i0.x + 1, i0.y);
    let h01 = at(i0.x, i0.y + 1);
    let h11 = at(i0.x + 1, i0.y + 1);
    let a = h00 + (h10 - h00) * f.x;
    let b = h01 + (h11 - h01) * f.x;
    a + (b - a) * f.y
}

/// Initial pose and uniforms of both mist pillar child proxies, held inside
/// [`IndicatorPose`](crate::indicators::IndicatorPose) so spawn and reuse agree (plan D-10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillarPose {
    /// Local transform of the column proxy child relative to the bubble.
    pub column: Transform,
    /// Local transform of the ground-sheet proxy child relative to the bubble.
    pub sheet: Transform,
    /// Visibility of both pillar children.
    pub visibility: Visibility,
    /// Column proxy material uniform (`part = 0`).
    pub column_uniform: MistPillarUniformGpu,
    /// Sheet proxy material uniform (`part = 1`).
    pub sheet_uniform: MistPillarUniformGpu,
}

impl PillarPose {
    /// Computes the initial pillar pose for `instance` and optional `look`.
    #[must_use]
    pub fn of(
        instance: &sim_types::BubbleRenderInstance,
        style: PlayerStyle,
        look: Option<RaisedLook>,
    ) -> Self {
        let Some(look) = look.filter(|_| !matches!(instance.shape, ShapeKind::BuildingDome { .. }))
        else {
            return Self::hidden();
        };
        let half_width = look.sheet_radius + look.pillar.lean_limit + GRID_MARGIN;
        let flat = [instance.ground_z; HEIGHT_GRID_SIDE * HEIGHT_GRID_SIDE];
        let heights = pack_heights(&flat);
        let grid_center = Vec2::new(instance.world_pos[0], instance.world_pos[1]);
        let (column, sheet, base) = build_pillar_transforms_and_uniform(
            instance,
            style,
            look,
            Vec2::ZERO,
            instance.ground_z,
            grid_center,
            half_width,
            instance.ground_z,
            instance.ground_z,
            &heights,
            NO_RIPPLE_AGE,
            1.0,
        );
        Self {
            column,
            sheet,
            visibility: Visibility::Inherited,
            column_uniform: base.with_part(false),
            sheet_uniform: base.with_part(true),
        }
    }

    /// Hidden pillar pose for non-raised archetypes and domes.
    #[must_use]
    pub fn hidden() -> Self {
        let base = MistPillarUniformGpu::default();
        Self {
            column: Transform::IDENTITY,
            sheet: Transform::IDENTITY,
            visibility: Visibility::Hidden,
            column_uniform: base.with_part(false),
            sheet_uniform: base.with_part(true),
        }
    }
}

/// Computes local child `(column_transform, sheet_transform, base_uniform)` relative to the
/// parent bubble transform.
#[expect(
    clippy::too_many_arguments,
    reason = "pure projection from snapshot, look, lean, grid and ripple inputs"
)]
fn build_pillar_transforms_and_uniform(
    instance: &sim_types::BubbleRenderInstance,
    style: PlayerStyle,
    look: RaisedLook,
    lean_pos: Vec2,
    foot_ground_y: f32,
    grid_center: Vec2,
    grid_half_width: f32,
    grid_min_y: f32,
    grid_max_y: f32,
    heights: &[Vec4; HEIGHT_GRID_PACKED],
    ripple_age: f32,
    density_scale: f32,
) -> (Transform, Transform, MistPillarUniformGpu) {
    let r = instance.radius.max(f32::MIN_POSITIVE);
    let bc_y = instance.world_pos[2] + r;
    let col_y_min = grid_min_y - PILLAR_BOTTOM_PAD;
    let col_y_max = (bc_y - r * COLUMN_MOUTH_TOP_DROP).max(col_y_min + COLUMN_MIN_HEIGHT);
    let col_mid_y = f32::midpoint(col_y_min, col_y_max);
    let col_h = (col_y_max - col_y_min).max(COLUMN_MIN_HEIGHT);

    let column_tf = Transform::from_xyz(0.0, (col_mid_y - bc_y) / r, 0.0).with_scale(Vec3::new(
        look.column_proxy_radius / r,
        col_h / r,
        look.column_proxy_radius / r,
    ));

    let sheet_y_min = grid_min_y - PILLAR_BOTTOM_PAD;
    let sheet_y_max = grid_max_y + SHEET_DEPTH;
    let sheet_half_h = (foot_ground_y - sheet_y_min)
        .max(sheet_y_max - foot_ground_y)
        .max(0.5 * SHEET_DEPTH);
    let sheet_tf = Transform::from_xyz(
        lean_pos.x / r,
        (foot_ground_y - bc_y) / r,
        lean_pos.y / r,
    )
    .with_scale(Vec3::new(
        look.sheet_proxy_radius / r,
        (2.0 * sheet_half_h) / r,
        look.sheet_proxy_radius / r,
    ));

    let uniform = MistPillarUniformGpu {
        bubble_centre_radius: Vec4::new(instance.world_pos[0], bc_y, instance.world_pos[1], r),
        team_tint_density: style
            .linear
            .truncate()
            .extend(look.pillar.density * density_scale),
        radii: Vec4::new(
            look.pillar.top_radius,
            look.pillar.foot_radius,
            look.pillar.spread,
            look.pillar.flow_speed,
        ),
        noise_ripple: Vec4::new(
            look.pillar.noise_scale,
            look.pillar.ripple_speed,
            ripple_age,
            foot_ground_y,
        ),
        lean_part: Vec4::new(lean_pos.x, lean_pos.y, 0.0, grid_half_width),
        grid_origin: Vec4::new(grid_center.x, grid_center.y, grid_min_y, grid_max_y),
        proxy_bounds: Vec4::new(
            col_y_min,
            col_y_max,
            look.column_proxy_radius,
            look.sheet_proxy_radius,
        ),
        heights: *heights,
    };
    (column_tf, sheet_tf, uniform)
}

/// Spawns the column and ground-sheet proxy children on `parent` and attaches [`RaisedPillarChildren`].
pub fn attach_pillar_children(
    commands: &mut Commands<'_, '_>,
    parent: Entity,
    cylinder_mesh: &Handle<Mesh>,
    pillar_materials: &mut Assets<MistPillarMaterial>,
    pose: &PillarPose,
) {
    let col_mat = pillar_materials.add(MistPillarMaterial::new(pose.column_uniform));
    let sheet_mat = pillar_materials.add(MistPillarMaterial::new(pose.sheet_uniform));
    let mut column = Entity::PLACEHOLDER;
    let mut sheet = Entity::PLACEHOLDER;
    commands.entity(parent).with_children(|builder| {
        column = builder
            .spawn((
                Mesh3d(cylinder_mesh.clone()),
                MeshMaterial3d(col_mat),
                pose.column,
                pose.visibility,
                MistPillarColumnMarker,
                NotShadowCaster,
            ))
            .id();
        sheet = builder
            .spawn((
                Mesh3d(cylinder_mesh.clone()),
                MeshMaterial3d(sheet_mat),
                pose.sheet,
                pose.visibility,
                MistPillarSheetMarker,
                NotShadowCaster,
            ))
            .id();
    });
    commands
        .entity(parent)
        .insert(RaisedPillarChildren { column, sheet });
}

/// Compare-first update of one pillar proxy child's `Transform`, `Visibility`, and material uniform.
pub fn sync_pillar_child<F: bevy::ecs::query::QueryFilter>(
    parts: &mut Query<
        '_,
        '_,
        (
            &mut Transform,
            &mut Visibility,
            &MeshMaterial3d<MistPillarMaterial>,
        ),
        F,
    >,
    materials: &mut Assets<MistPillarMaterial>,
    child: Entity,
    target_tf: Transform,
    target_vis: Visibility,
    target_uniform: Option<MistPillarUniformGpu>,
) {
    let Ok((mut tf, mut vis, mat_handle)) = parts.get_mut(child) else {
        return;
    };
    if *tf != target_tf {
        *tf = target_tf;
    }
    if *vis != target_vis {
        *vis = target_vis;
    }
    if let Some(uniform) = target_uniform {
        let unchanged = materials
            .get(&mat_handle.0)
            .is_none_or(|mat| mat.uniform == uniform);
        if !unchanged {
            if let Some(mat) = materials.get_mut(&mat_handle.0) {
                mat.uniform = uniform;
            }
        }
    }
}

/// Query data tuple for active pillar proxy child entities.
type PillarPartItem = (
    &'static mut Transform,
    &'static mut Visibility,
    &'static MeshMaterial3d<MistPillarMaterial>,
);

/// Query filter matching active (non-parked) pillar column and ground-sheet proxy children.
type PillarPartFilter = (
    Or<(With<MistPillarColumnMarker>, With<MistPillarSheetMarker>)>,
    Without<ParkedBattleBubble>,
);

/// Hides a pillar proxy child compare-first without touching its material.
fn hide_pillar_child(parts: &mut Query<'_, '_, PillarPartItem, PillarPartFilter>, child: Entity) {
    let Ok((_, mut vis, _)) = parts.get_mut(child) else {
        return;
    };
    if *vis != Visibility::Hidden {
        *vis = Visibility::Hidden;
    }
}

/// Presented battle clock time in seconds, or `0.0` before a session is active.
#[expect(
    clippy::cast_precision_loss,
    reason = "presented battle tick counts stay far below 2^24 during matches"
)]
fn battle_seconds(session: Option<&BattleSession>) -> f32 {
    let Some(session) = session else {
        return 0.0;
    };
    let (tick, fraction) = session.frames.presented_instant();
    (tick.0 as f32 + fraction) / f32::from(TICKS_PER_SECOND)
}

/// Updates every live bubble's mist pillar state, proxy transforms/materials, presence visibility,
/// and lower-glass ripple glow (`ShellUniformGpu::body.x`) compare-first.
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "Bevy passes system parameters by value, one per declared dependency"
)]
pub fn update_pillars_system(
    owners: crate::player_presentation::PresentationContext<'_>,
    session: Option<Res<'_, BattleSession>>,
    fog: Option<Res<'_, BattleFog>>,
    raised_looks: Option<Res<'_, RaisedLooks>>,
    mut bubble_materials: Option<ResMut<'_, Assets<BubbleDomeMaterial>>>,
    mut pillar_materials: Option<ResMut<'_, Assets<MistPillarMaterial>>>,
    mut bubbles: Query<
        '_,
        '_,
        (
            &BubbleInstance,
            &FootRippleState,
            &mut RaisedPillarState,
            &RaisedPillarChildren,
            &MeshMaterial3d<BubbleDomeMaterial>,
        ),
        Without<ParkedBattleBubble>,
    >,
    mut parts: Query<'_, '_, PillarPartItem, PillarPartFilter>,
) {
    let (Some(bubble_materials), Some(pillar_materials)) =
        (bubble_materials.as_deref_mut(), pillar_materials.as_deref_mut())
    else {
        return;
    };
    let looks = session
        .as_deref()
        .map(BattleSession::raised_looks)
        .filter(|l| !l.is_empty())
        .or(raised_looks.as_deref());
    let map = session.as_deref().and_then(|s| s.world().map(|w| &w.map));
    let battle_time = battle_seconds(session.as_deref());
    let fog = fog.as_deref();

    for (bubble, ripple, mut state, children, bubble_mat) in &mut bubbles {
        let instance = &bubble.0;
        let look = looks.and_then(|l| {
            (!matches!(instance.shape, ShapeKind::BuildingDome { .. }))
                .then(|| l.get(instance.unit_type))
                .flatten()
        });
        let Some(look) = look else {
            hide_pillar_child(&mut parts, children.column);
            hide_pillar_child(&mut parts, children.sheet);
            sync_bubble_body_glow(bubble_materials, &bubble_mat.0, 0.0);
            continue;
        };

        state.advance_lean(battle_time, instance.velocity, &look.pillar);
        let presence = presence_of(fog, instance);
        if !presence.draws_bubble() {
            hide_pillar_child(&mut parts, children.column);
            hide_pillar_child(&mut parts, children.sheet);
            sync_bubble_body_glow(bubble_materials, &bubble_mat.0, 0.0);
            continue;
        }

        let Ok(style) = owners.palette.resolve(instance.owner) else {
            continue;
        };
        let foot_xz = Vec2::new(instance.world_pos[0], instance.world_pos[1]) + state.lean_pos;
        let half_width = look.sheet_radius + look.pillar.lean_limit + GRID_MARGIN;
        state.refresh_height_grid(foot_xz, half_width, map, instance.ground_z);

        let foot_ground_y = map.map_or(instance.ground_z, |m| {
            m.terrain_altitude_at(clamped_sim_pos(m, foot_xz.x, foot_xz.y))
        });
        let reach = (instance.world_pos[2] - foot_ground_y).max(0.0);
        let age = ripple.age(battle_time);
        let glow = ripple.lower_glass_glow(battle_time, reach, look.pillar.ripple_speed);
        sync_bubble_body_glow(bubble_materials, &bubble_mat.0, glow);

        let density_scale = if instance.concealment == Concealment::Cloaked {
            CLOAK_PILLAR_SHARE
        } else {
            1.0
        };
        let grid_center = state.grid_center.unwrap_or(foot_xz);
        let (col_tf, sheet_tf, base) = build_pillar_transforms_and_uniform(
            instance,
            style,
            look,
            state.lean_pos,
            foot_ground_y,
            grid_center,
            state.grid_half_width,
            state.grid_min_y,
            state.grid_max_y,
            &state.heights,
            age,
            density_scale,
        );
        sync_pillar_child(
            &mut parts,
            pillar_materials,
            children.column,
            col_tf,
            Visibility::Inherited,
            Some(base.with_part(false)),
        );
        sync_pillar_child(
            &mut parts,
            pillar_materials,
            children.sheet,
            sheet_tf,
            Visibility::Inherited,
            Some(base.with_part(true)),
        );
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::cast_precision_loss)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell, RampDir};

    fn test_pillar_look() -> PillarLookF32 {
        PillarLookF32 {
            top_radius: 1.0,
            foot_radius: 0.85,
            spread: 1.45,
            flow_speed: 1.8,
            density: 1.2,
            noise_scale: 3.7,
            lean_seconds: 0.35,
            lean_limit: 0.8,
            ripple_speed: 7.5,
        }
    }

    #[test]
    fn u4_lean_target_cap_half_life_pause_freeze_and_reset() {
        let look = test_pillar_look();
        // Low speed: -v_u_per_s * lean_seconds, uncapped.
        let slow_per_tick = [2.0 / f32::from(TICKS_PER_SECOND), 0.0];
        let at_foot = column_axis_offset(slow_per_tick, &look, 0.0);
        let at_mouth = column_axis_offset(slow_per_tick, &look, 1.0);
        assert!((at_foot.x + 2.0 * 0.35).abs() < 1e-5, "{at_foot:?}");
        assert!(at_mouth.length() < 1e-6, "{at_mouth:?}");

        // High speed (Tripod 3.15 u/s -> 1.1025 u uncapped) is clamped to lean_limit (0.8).
        let fast_per_tick = [0.126, 0.0];
        let capped = column_axis_offset(fast_per_tick, &look, 0.0);
        assert!((capped.length() - 0.8).abs() < 1e-5, "{capped:?}");
        assert!(capped.x < 0.0);

        // Critically damped filter half-life is LEAN_SETTLE_HALF_LIFE (0.12 s).
        let mut state = RaisedPillarState::default();
        state.advance_lean(1.0, slow_per_tick, &look);
        assert_eq!(state.lean_pos, Vec2::ZERO);
        state.advance_lean(1.0 + LEAN_SETTLE_HALF_LIFE, slow_per_tick, &look);
        let target = target_foot_lean(slow_per_tick, &look);
        let ratio = state.lean_pos.x / target.x;
        assert!(
            (ratio - 0.5).abs() < 1e-3,
            "half-life ratio {ratio} != 0.5 (pos={:?}, target={:?})",
            state.lean_pos,
            target
        );

        // Frozen while battle clock stands still (paused).
        let frozen_pos = state.lean_pos;
        let frozen_vel = state.lean_vel;
        state.advance_lean(1.0 + LEAN_SETTLE_HALF_LIFE, slow_per_tick, &look);
        assert_eq!(state.lean_pos, frozen_pos);
        assert_eq!(state.lean_vel, frozen_vel);

        // Reset on restyle clears lean state.
        state.reset();
        assert_eq!(state.lean_pos, Vec2::ZERO);
        assert_eq!(state.lean_vel, Vec2::ZERO);
        assert_eq!(state.last_battle_time, None);
    }

    #[test]
    fn u11_height_grid_matches_terrain_and_rewrites_only_past_quarter_cell() {
        let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 16 * 16];
        for y in 0..16 {
            for x in 9..16 {
                cells[y * 16 + x] = MapCell::default_ground(CliffLevel(1));
            }
            cells[y * 16 + 8] = MapCell {
                ramp: Some(RampDir::East),
                ..MapCell::default_ground(CliffLevel(0))
            };
        }
        let map = GameMap::from_cells(16, 16, cells, Vec::new(), Vec::new()).expect("ramp map");
        let half_width = 2.0_f32;
        let cell_size = (2.0 * half_width) / ((HEIGHT_GRID_SIDE - 1) as f32);

        let mut state = RaisedPillarState::default();
        let origin = Vec2::new(8.5, 8.5);
        assert!(state.refresh_height_grid(origin, half_width, Some(&map), 0.0));

        // Verify all 81 sampled points equal terrain_altitude_at.
        for row in 0..HEIGHT_GRID_SIDE {
            for col in 0..HEIGHT_GRID_SIDE {
                let wx = origin.x - half_width + (col as f32) * cell_size;
                let wz = origin.y - half_width + (row as f32) * cell_size;
                let expected = map.terrain_altitude_at(clamped_sim_pos(&map, wx, wz));
                let idx = row * HEIGHT_GRID_SIDE + col;
                let got = state.heights[idx >> 2][idx & 3];
                assert!(
                    (got - expected).abs() < 1e-6,
                    "cell ({col}, {row}) at ({wx}, {wz}): {got} != {expected}"
                );
            }
        }

        // Standing or moving <= 0.25 cell does NOT rewrite.
        assert!(!state.refresh_height_grid(origin, half_width, Some(&map), 0.0));
        let sub_quarter = origin + Vec2::new(0.24 * cell_size, 0.0);
        assert!(!state.refresh_height_grid(sub_quarter, half_width, Some(&map), 0.0));
        assert_eq!(state.grid_center, Some(origin));

        // Moving past 0.25 cell rewrites.
        let past_quarter = origin + Vec2::new(0.26 * cell_size, 0.0);
        assert!(state.refresh_height_grid(past_quarter, half_width, Some(&map), 0.0));
        assert_eq!(state.grid_center, Some(past_quarter));
    }

    #[test]
    fn u12_uniform_and_material_properties() {
        assert_eq!(size_of::<MistPillarUniformGpu>(), 448);
        assert_eq!(align_of::<MistPillarUniformGpu>(), 16);
        assert_eq!(
            size_of::<crate::bubble_shader::ShellUniformGpu>(),
            80
        );
        assert_eq!(
            align_of::<crate::bubble_shader::ShellUniformGpu>(),
            16
        );

        let col = MistPillarMaterial::new(MistPillarUniformGpu::default().with_part(false));
        let sheet = MistPillarMaterial::new(MistPillarUniformGpu::default().with_part(true));
        assert_eq!(col.alpha_mode(), AlphaMode::Blend);
        assert_eq!(sheet.alpha_mode(), AlphaMode::Blend);
        assert!(col.depth_bias() < 0.0);
        assert_eq!(sheet.depth_bias(), 0.0);
    }
}
