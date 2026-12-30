//! Dresses units in their models and poses them, every frame.
//!
//! # Responsibility
//! - [`dress_units`] gives a live bubble whose unit has a model its three children: the model, its
//!   image where the terrain covers it, and the ring at its feet. A parked render entity keeps them
//!   for the next unit that wears a model.
//! - [`pose_models`] writes each worn model's transform, visibility and row of [`ModelInstances`]
//!   from the bubble's record, its uniform (the still looks' lanes, [`BubbleStills::restyle`]) and
//!   its effect shell, and hides the children of every other bubble.
//!
//! # Invariants
//! - A model shows nothing its bubble does not know: its children inherit the bubble's visibility,
//!   and what they tell is read from the bubble.
//! - The rows in use are the first ones; a unit's row may change from frame to frame, and its
//!   transform names it.

use bevy::math::Vec3A;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::primitives::Aabb;
use sim_types::{AnimState, BubbleRenderInstance, Tick, UnitTypeId};

use super::material::{slot_scale, ModelInstanceGpu, UnitModelMaterial, MOST_MODELS, SELECTED};
use super::pose::{shown, Act, Pose, TICK_SECONDS};
use super::{UnitModel, UnitModels};
use crate::behind_terrain::{BehindTerrainChild, BehindTerrainImage};
use crate::bubble_look::{still_sign, BubbleStills, STILL_HIT_BIT, STILL_SHIELD_BIT};
use crate::bubble_shader::{
    BubbleDomeMaterial, BubbleInstance, BubbleUniformGpu, ShellUniformGpu, FLAG_MODEL,
};
use crate::flipbook_clock::{FlipbookClock, FlipbookPhase, CLOCK_UNITS_PER_TICK};
use crate::indicators::SHADOW_LIFT;
use crate::scene_controller::LiveBattleBubble;

/// How far a ring's quad reaches, in radii (`REACH` in `unit_ring.wgsl`).
const RING_REACH: f32 = 1.8;
/// Longest step of a walk taken as one, in world units: a longer one is a jump.
const LONGEST_STEP: f32 = 2.0;

/// The rows of the models worn this frame, which extraction uploads.
#[derive(Resource, Debug, Default)]
pub struct ModelInstances {
    rows: Vec<ModelInstanceGpu>,
}

impl ModelInstances {
    /// The rows in use.
    #[must_use]
    pub fn rows(&self) -> &[ModelInstanceGpu] {
        &self.rows
    }
}

/// A unit's model on its bubble: its children and what it has shown so far.
#[derive(Component, Debug, Clone)]
pub struct WornModel {
    /// The unit type whose model the children hold.
    pub kind: UnitTypeId,
    /// The model.
    pub model: Entity,
    /// The model where the terrain covers it.
    pub covered: Entity,
    /// The ring at its feet.
    pub ring: Entity,
    /// What it did in the last frame.
    pub act: Act,
    /// The pose it showed in the last frame, without a fade.
    pub pose: Pose,
    /// The pose a change of clip fades from.
    faded: u32,
    /// Seconds of game time since that change.
    since_change: f32,
    /// Loops of its walk so far.
    walked: f32,
    /// Where it stood in the last frame, on the map plane.
    at: Vec2,
    /// The flipbook clock of the last frame.
    clock: u32,
}

/// Marker of the children of a [`WornModel`].
#[derive(Component, Debug, Clone, Copy)]
pub struct ModelPart;

/// The live bubbles that never wore a model.
type UndressedBubbles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BubbleInstance,
        &'static MeshMaterial3d<BubbleDomeMaterial>,
    ),
    (With<LiveBattleBubble>, Without<WornModel>),
>;

/// Gives every live bubble whose unit has a model, and that never wore one, its children.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn dress_units(
    mut commands: Commands<'_, '_>,
    models: Res<'_, UnitModels>,
    materials: Res<'_, Assets<BubbleDomeMaterial>>,
    bubbles: UndressedBubbles<'_, '_>,
) {
    for (bubble, record, material) in &bubbles {
        let Some(model) = models.models.get(&record.0.unit_type) else {
            continue;
        };
        let wears = |bubble: &BubbleDomeMaterial| bubble.uniform.feature_flags & FLAG_MODEL != 0;
        if !materials.get(&material.0).is_some_and(wears) {
            continue;
        }
        let mut part = |parts: (Handle<Mesh>, Handle<UnitModelMaterial>)| {
            let (mesh, material) = parts;
            commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    model.bounds,
                    Transform::default(),
                    Visibility::Hidden,
                    ModelPart,
                ))
                .set_parent(bubble)
                .id()
        };
        let worn = part((model.mesh.clone(), model.material.clone()));
        let covered = part((model.mesh.clone(), model.covered.clone()));
        commands.entity(covered).insert(NotShadowCaster);
        let ring = commands
            .spawn((
                Mesh3d(models.ring_mesh.clone()),
                Aabb::from_min_max(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0)),
                MeshMaterial3d(models.ring.clone()),
                Transform::default(),
                Visibility::Hidden,
                NotShadowCaster,
                ModelPart,
            ))
            .set_parent(bubble)
            .id();
        let pose = Pose::still(model.clips.attack.first);
        commands.entity(bubble).insert(WornModel {
            kind: record.0.unit_type,
            model: worn,
            covered,
            ring,
            act: Act::Rest,
            pose,
            faded: pose.to,
            since_change: f32::MAX,
            walked: 0.0,
            at: Vec2::new(record.0.world_pos[0], record.0.world_pos[1]),
            clock: 0,
        });
    }
}

/// The bubbles that have ever worn a model.
type WearingBubbles<'w, 's> = Query<
    'w,
    's,
    (
        &'static BubbleInstance,
        &'static MeshMaterial3d<BubbleDomeMaterial>,
        &'static FlipbookPhase,
        Option<&'static BehindTerrainChild>,
        &'static mut WornModel,
    ),
    With<LiveBattleBubble>,
>;

/// The children [`pose_models`] writes.
type ModelParts<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static mut Visibility,
        &'static mut Mesh3d,
        &'static mut Aabb,
        Option<&'static mut MeshMaterial3d<UnitModelMaterial>>,
    ),
    (With<ModelPart>, Without<BehindTerrainImage>),
>;

/// Poses every worn model and fills its row; hides the children of a bubble that wears none.
// PERFORMANCE RATIONALE:
// Why: It runs every frame for every unit with a model (200 in a large fight), and a client at 16 ms
// of CPU time has none to give.
// What: One pass of lookups by handle and `Copy` values; a row is 80 bytes in a vector that keeps its
// storage; transforms and visibilities are compared before they are written.
// Trade-off: Every row is written each frame, also of a unit that stands still.
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes system parameters by value, one per declared dependency"
)]
pub fn pose_models(
    models: Res<'_, UnitModels>,
    stills: Option<Res<'_, BubbleStills>>,
    clock: Res<'_, FlipbookClock>,
    materials: Res<'_, Assets<BubbleDomeMaterial>>,
    mut instances: ResMut<'_, ModelInstances>,
    mut bubbles: WearingBubbles<'_, '_>,
    images: Query<'_, '_, &Visibility, With<BehindTerrainImage>>,
    mut parts: ModelParts<'_, '_>,
) {
    instances.rows.clear();
    let hit_units = stills.map_or(1.0, |stills| {
        stills.looks.solid.signals.hit_seconds / TICK_SECONDS * CLOCK_UNITS
    });
    for (bubble, material, phase, behind, mut worn) in &mut bubbles {
        let shown = materials
            .get(&material.0)
            .filter(|shown| shown.uniform.feature_flags & FLAG_MODEL != 0)
            .zip(models.models.get(&bubble.0.unit_type))
            .filter(|_| instances.rows.len() < MOST_MODELS);
        let Some((shown, model)) = shown else {
            for part in [worn.model, worn.covered, worn.ring] {
                if let Ok((_, mut visibility, ..)) = parts.get_mut(part) {
                    visibility.set_if_neq(Visibility::Hidden);
                }
            }
            continue;
        };
        worn.step(&bubble.0, &shown.uniform, model, &models, phase, clock.now);
        let slot = instances.rows.len();
        let row = worn.row(&bubble.0, shown, &models, hit_units, clock.now);
        instances.rows.push(row);
        let covered = behind
            .and_then(|child| images.get(child.0).ok())
            .is_some_and(|visibility| *visibility != Visibility::Hidden);
        worn.place(&bubble.0, &shown.shell, model, slot, covered, &mut parts);
    }
}

/// Clock units of a tick, as the arithmetic of this module wants them.
#[expect(clippy::cast_precision_loss, reason = "1024 is exact in f32")]
const CLOCK_UNITS: f32 = CLOCK_UNITS_PER_TICK as f32;

/// Seconds of game time from `then` to `now` on the flipbook clock, below 0 when it lies ahead.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "the difference of two clock times wraps to a signed one, exact enough in f32"
)]
fn seconds_between(then: u32, now: u32) -> f32 {
    now.wrapping_sub(then) as i32 as f32 / CLOCK_UNITS * TICK_SECONDS
}

impl WornModel {
    /// Advances the model to `now`: what its unit does, how far it has walked, and its pose.
    fn step(
        &mut self,
        record: &BubbleRenderInstance,
        uniform: &BubbleUniformGpu,
        model: &UnitModel,
        models: &UnitModels,
        phase: &FlipbookPhase,
        now: u32,
    ) {
        let at = Vec2::new(record.world_pos[0], record.world_pos[1]);
        let elapsed = seconds_between(self.clock, now).clamp(0.0, 1.0);
        let metres = at.distance(self.at) / (record.radius * model.row.scale).max(1e-3);
        if at.distance(self.at) < LONGEST_STEP {
            let most = models.style.most_steps * elapsed;
            self.walked = (self.walked + (metres / model.row.travel).min(most)).fract();
        }
        (self.at, self.clock) = (at, now);
        let act = match (phase.action, record.attack_swing) {
            (AnimState::Walk, _) => Act::Walk(self.walked),
            (_, Some(swing)) => {
                let start = uniform_tick(now, swing.elapsed_ticks);
                Act::Strike(swing, seconds_between(start, now))
            }
            (AnimState::Attack, None) => {
                phase.hold.stopped_swing().map_or(Act::Rest, |(swing, _)| {
                    Act::Strike(swing, f32::from(swing.elapsed_ticks) * TICK_SECONDS)
                })
            }
            (AnimState::Cast, None) => Act::Work,
            _ => Act::Rest,
        };
        self.since_change += elapsed;
        if self.kind != record.unit_type {
            self.since_change = f32::MAX;
        } else if !act.continues(&self.act) {
            self.faded = self.pose.nearest();
            self.since_change = 0.0;
        }
        self.act = act;
        #[expect(clippy::cast_precision_loss, reason = "a small number and a clock")]
        let (seed, seconds) = (
            (uniform.seed % 64) as f32 * 0.618_034,
            (now % (CLOCK_UNITS_PER_TICK * 100_000)) as f32 / CLOCK_UNITS * TICK_SECONDS,
        );
        self.pose = shown(&model.clips, model.row.attack, act, seconds, seed);
    }

    /// The model's row at `now`.
    fn row(
        &self,
        record: &BubbleRenderInstance,
        shown: &BubbleDomeMaterial,
        models: &UnitModels,
        hit_units: f32,
        now: u32,
    ) -> ModelInstanceGpu {
        let (uniform, shell) = (&shown.uniform, &shown.shell);
        let faded = self.since_change / models.style.fade_seconds;
        let pose = if faded < 1.0 {
            Pose {
                from: self.faded,
                to: self.pose.nearest(),
                share: faded * faded * (3.0 - 2.0 * faded),
            }
        } else {
            self.pose
        };
        #[expect(clippy::cast_precision_loss, reason = "the age of a hit is short")]
        let hit = if uniform.anim_mode & STILL_HIT_BIT == 0 {
            0.0
        } else {
            let left = 1.0 - (now.wrapping_sub(uniform.frame_count) as f32 / hit_units).min(1.0);
            left * left
        };
        let on_shield = uniform.anim_mode & STILL_SHIELD_BIT != 0;
        let hidden = uniform.is_attacking & still_sign::HIDDEN != 0;
        let drawn = if hidden { models.style.hidden } else { 1.0 };
        let progress = progress_at(uniform, now);
        let health = ((0.35 - record.hp_ratio) / 0.2).clamp(0.0, 1.0);
        ModelInstanceGpu {
            poses: UVec2::new(pose.from, pose.to),
            share: pose.share,
            signs: uniform.is_attacking | if record.selected { SELECTED } else { 0 },
            owner: uniform.team_color.truncate().extend(drawn),
            tint: shell.tint,
            state: Vec4::new(
                if on_shield { 0.0 } else { hit },
                if on_shield { hit } else { 0.0 },
                health,
                progress,
            ),
        }
    }

    /// Writes the children's transforms and visibilities, and their model when the unit's kind
    /// changed.
    fn place(
        &mut self,
        record: &BubbleRenderInstance,
        shell: &ShellUniformGpu,
        model: &UnitModel,
        slot: usize,
        covered: bool,
        parts: &mut ModelParts<'_, '_>,
    ) {
        let radius = record.radius.max(1e-3);
        let turned = Quat::from_rotation_y(-record.heading_angle_rad);
        // The bubble's transform is the ball's middle, a radius above its foot, scaled by it.
        let foot = Transform::from_xyz(0.0, -1.0 - shell.shape.x / radius, 0.0)
            .with_rotation(turned)
            .with_scale(slot_scale(model.row.scale, slot));
        let ground = record.ground_z + SHADOW_LIFT - record.world_pos[2];
        let ring = Transform::from_xyz(0.0, ground / radius - 1.0, 0.0)
            .with_rotation(turned)
            .with_scale(slot_scale(RING_REACH, slot));
        let changed = self.kind != record.unit_type;
        for (part, transform, seen, material) in [
            (self.model, foot, true, Some(&model.material)),
            (self.covered, foot, covered, Some(&model.covered)),
            (self.ring, ring, true, None),
        ] {
            let Ok((mut at, mut visibility, mut mesh, mut bounds, worn)) = parts.get_mut(part)
            else {
                continue;
            };
            at.set_if_neq(transform);
            visibility.set_if_neq(if seen {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
            let Some((material, mut worn)) = material.zip(worn) else {
                continue;
            };
            // The row stretches the transform's height, which the box takes back.
            let flat = Vec3A::new(1.0, 1.0 / slot_scale(1.0, slot).y, 1.0);
            bounds.set_if_neq(Aabb {
                center: model.bounds.center * flat,
                half_extents: model.bounds.half_extents * flat,
            });
            if changed {
                mesh.0.clone_from(&model.mesh);
                worn.0.clone_from(material);
            }
        }
        self.kind = record.unit_type;
    }
}

/// The clock time `elapsed` ticks before the tick `now` lies in.
fn uniform_tick(now: u32, elapsed: u16) -> u32 {
    (now - now % CLOCK_UNITS_PER_TICK).wrapping_sub(u32::from(elapsed) * CLOCK_UNITS_PER_TICK)
}

/// Progress of the cast or change of mode in a still bubble's lanes, 0 to 1, or -1 without one.
fn progress_at(uniform: &BubbleUniformGpu, now: u32) -> f32 {
    let length = uniform.hull_hit_angle_rad;
    if length <= 0.0 {
        return -1.0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the lane holds a whole tick"
    )]
    let end = Tick(uniform.hull_hit_flash.max(0.0) as u32);
    let left = -seconds_between(end.0.wrapping_mul(CLOCK_UNITS_PER_TICK), now) / TICK_SECONDS;
    if left < 0.0 {
        return -1.0;
    }
    (1.0 - left / length).clamp(0.0, 1.0)
}
