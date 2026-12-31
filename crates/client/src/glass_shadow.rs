//! The glass shadow: the one shadow of a bubble on the ground, a decal of its glass sphere.
//!
//! # Responsibility
//! A bubble is a glass sphere (a unit) or a glass hemisphere on the ground (a structure's dome).
//! Its shadow is the glass's own, whatever its media shows (plan
//! `2026-12-09-grey-backdrop-ml-matting` Amendment 4, the owner's "a shadow of the bubble itself,
//! as if there was nothing inside"): a faint darkening of the sphere's shadow and a caustic ring
//! of light the sphere focuses onto the ground, drawn by `glass_shadow.wgsl` on one ground quad per
//! bubble. The profile is data ([`GlassShadowOptics`] in `bubble_optics.ron`).
//!
//! # How it fits
//! - No bubble casts a shadow-map shadow: [`BubbleInstance`] requires [`NotShadowCaster`], so
//!   every path that draws a bubble (the battle's spawn, pool reuse and re-bind, the fog's snapshot
//!   images, the swarm, the smog showcase, the lab) is covered by one rule.
//! - [`attach_glass_shadows`] gives every new [`BubbleInstance`] one decal child
//!   ([`GlassShadowMarker`]) and records it on the bubble ([`GlassShadowChild`]); a parked render
//!   entity keeps it, so every pooled child set has the same shape.
//! - [`update_glass_shadows`] writes [`GlassShadowPose::of`] into every unparked bubble's decal
//!   each frame, from the bubble's record, its primary light (the one its glass is lit by,
//!   [`primary_light`]) and its effect shell, after `effects::stance::present_stances` wrote the
//!   shell. The light is read from the scene, not from the bubble's material, so a material
//!   whose optics lanes are not filled yet (a shared one first drawn late) moves no shadow.
//!
//! # Invariants
//! - The shell's shadow lane is the source of truth, as it was for the shadow caster this decal
//!   replaces: the shadowing sphere shrinks towards the bubble's foot by `1 − driven.z` and sinks by
//!   `shape.x`, and the strength is `1 − driven.z`, so a burrow or a cloak fades the shadow on the
//!   frames the shell moves, never by a timer of its own.
//! - A unit in the air has no glass shadow: cast along the light, it would lie far from the unit
//!   and read as a stray ring; the disc and tether of [`crate::indicators`] show where it is. The
//!   strength falls with the record's height above its ground (the air plane's altitude, or a
//!   lift's), so a take-off, a landing or a lift fades it and never pops it. A cliff jump is a
//!   ground unit's and keeps it.
//! - Fog needs no rule here: a bubble the fog hides is hidden, and its decal, a child, with it.
//! - The uniform is in radii of the shadowing sphere and relative to the quad, so it changes only
//!   when the shadow's shape does: a walking unit moves its decal through its parent's transform
//!   and writes no material. Every write compares first; a steady frame writes nothing.
//! - `GlassShadowUniformGpu` is 48 bytes, three 16-byte rows, as `struct GlassShadowUniform` in
//!   `glass_shadow.wgsl`.

use crate::bubble_look::{BubbleLook, BubbleStills};
use crate::bubble_optics::{primary_light, BubbleOptics, GlassShadowOptics, OpticsLights};
use crate::bubble_shader::{BubbleDomeMaterial, BubbleInstance, ShellUniformGpu, FLAG_MODEL};
use crate::indicators::SHADOW_LIFT;
use crate::render_pool::ParkedBattleBubble;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderRef};
use bevy::render::view::RenderLayers;
use sim_types::enums::ShapeKind;
use sim_types::snapshot::BubbleRenderInstance;

/// Marker of a bubble's glass shadow decal, a child of the bubble.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct GlassShadowMarker;

/// The glass shadow decal of the bubble that holds it ([`attach_glass_shadows`]).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlassShadowChild(pub Entity);

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// GPU uniform matching `struct GlassShadowUniform` in `glass_shadow.wgsl`. Lengths are in
    /// radii of the shadowing sphere, along the quad's local axes: `x` runs away from the light
    /// on the ground, `z` across it.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct GlassShadowUniformGpu {
        /// The quad's length along `x` and across (`z`), the sphere centre's offset from the
        /// quad's centre along `x`, and the centre's height above the ground (negative when sunk).
        pub frame: Vec4,
        /// The unit direction towards the light in the quad's `x`-up plane (`x ≤ 0`, `y > 0`),
        /// the strength (`1 − driven.z`, less as the unit rises off the ground) and 0.
        pub light: Vec4,
        /// [`GlassShadowOptics::profile`](crate::bubble_optics::GlassShadowOptics::profile):
        /// darkening, caustic gain, ring radius and ring width.
        pub profile: Vec4,
    }
}
pub use gpu_layout::GlassShadowUniformGpu;

impl Default for GlassShadowUniformGpu {
    /// A zero-strength uniform: the shader discards every fragment.
    fn default() -> Self {
        Self {
            frame: Vec4::new(2.0, 2.0, 0.0, 1.0),
            light: Vec4::new(0.0, 1.0, 0.0, 0.0),
            profile: GlassShadowOptics::default().profile(),
        }
    }
}

/// Sort bias of the decal among transparent items: after the smog volume
/// ([`crate::smog::material::SMOG_SORT_BIAS`], drawn behind everything) and before every other
/// transparent item, bubbles included.
///
/// Bubbles write no depth, so a decal drawn after a bubble in front of it would darken the
/// bubble; drawn first, it darkens only the ground the bubbles are then blended over. The value
/// only has to exceed any camera distance, and it affects sorting alone.
pub const GLASS_SHADOW_SORT_BIAS: f32 = -5.0e5;

// Between the smog's bias and every unbiased item, at every camera distance on the widest map.
const _: () = assert!(
    GLASS_SHADOW_SORT_BIAS > crate::smog::material::SMOG_SORT_BIAS + 4096.0
        && GLASS_SHADOW_SORT_BIAS < -(crate::camera::MAX_CAMERA_DISTANCE + 4096.0)
);

/// Step, in world units, the bubble's height above its ground is rounded to for the uniform.
// PERFORMANCE RATIONALE:
// Why: The height of a unit held above the ground is `(ground + height) − ground` in `f32`,
// which moves by an ulp as the ground under it changes; an exact height would rewrite
// (re-prepare) the decal's material on every frame it moves over uneven ground.
// What: The height that shapes the shadow is rounded to 1/64 world unit; the quad's height on
// the ground stays exact (it is a transform, which costs no material change).
// Trade-off: The shadow's shape follows height in 1/64-unit steps, far below a pixel at any zoom.
const HEIGHT_STEP: f32 = 1.0 / 64.0;

/// Share of its radius, and strength, below which a faded shadow is hidden rather than drawn.
const MIN_SHADOW_SHARE: f32 = 1.0e-3;

/// Height above its ground, world units, at which a unit's glass shadow is wholly gone. Below
/// the air plane's altitude, so a flyer casts none.
const AIRBORNE_FADE_HEIGHT: f32 = 2.0;

/// The decal material: one per bubble, its uniform written by [`update_glass_shadows`].
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GlassShadowMaterial {
    /// The decal's shape, light and profile.
    #[uniform(0)]
    pub uniform: GlassShadowUniformGpu,
}

impl Material for GlassShadowMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/glass_shadow.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn depth_bias(&self) -> f32 {
        GLASS_SHADOW_SORT_BIAS
    }
}

/// The quad every decal is drawn on: a 1×1 ground plane, shared.
#[derive(Resource, Debug, Clone)]
pub struct GlassShadowAssets {
    /// `Plane3d` of side 1 facing up, its uv along local `x` and `z`.
    pub quad: Handle<Mesh>,
}

/// Creates [`GlassShadowAssets`] once.
pub fn setup_glass_shadow_assets(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
) {
    commands.insert_resource(GlassShadowAssets {
        quad: meshes.add(Plane3d::default().mesh().size(1.0, 1.0)),
    });
}

/// Where a bubble's decal lies, whether it shows, and its uniform: a pure function of the
/// bubble's record, light and shell ([`GlassShadowPose::of`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassShadowPose {
    /// The quad relative to the bubble (whose transform is its centre, scaled by its radius,
    /// unrotated): on the ground [`SHADOW_LIFT`] above the record's `ground_z`, centred under the
    /// shadowing sphere's centre projected along the light, turned so its `x` runs away from the
    /// light, and sized to the shadow. Not written while hidden.
    pub transform: Transform,
    /// Shown, or hidden when the shell has taken the whole shadow away or sunk the sphere below
    /// the ground, or the unit is in the air.
    pub visibility: Visibility,
    /// The decal's uniform. Not written while hidden.
    pub uniform: GlassShadowUniformGpu,
}

impl GlassShadowPose {
    /// The glass shadow of `instance` under the light `towards_light` (world space, towards the
    /// light; normalized here, straight up if zero), with the bubble's effect `shell` and the
    /// authored `optics`. Pure.
    ///
    /// With `r` the radius and `c` the bubble centre's height above its ground (`r` above the
    /// record's altitude for a sphere, at it for a dome), the shadowing sphere is the bubble's
    /// shrunk towards its foot by `fade = driven.z` and sunk by `shape.x`, as the shadow caster
    /// was (`bubble_shadow.wgsl` before Amendment 4): radius `(1 − fade)·r`, centre height
    /// `c − fade·r − shape.x`, in world units. The light's upward component is raised to
    /// `min_light_up`, so a low sun stretches the shadow to at most `1 / min_light_up` radii.
    /// The strength is `1 − fade` times the [`footing`] of the record.
    #[must_use]
    pub fn of(
        instance: &BubbleRenderInstance,
        towards_light: Vec3,
        shell: &ShellUniformGpu,
        optics: &GlassShadowOptics,
    ) -> Self {
        let is_dome = matches!(instance.shape, ShapeKind::BuildingDome { .. });
        let radius = instance.radius.max(f32::MIN_POSITIVE);
        let lift = if is_dome { 0.0 } else { radius };
        let height = instance.world_pos[2] - instance.ground_z;
        let fade = shell.driven.z.clamp(0.0, 1.0);
        let share = 1.0 - fade;
        let rounded = (height / HEIGHT_STEP).round() * HEIGHT_STEP;
        // Radii of the shadowing sphere: its centre's height above the ground.
        let centre = (rounded + lift - fade * radius - shell.shape.x) / (share * radius);
        let strength = share * footing(instance, rounded);
        if strength < MIN_SHADOW_SHARE || centre <= -1.0 {
            return Self {
                transform: Transform::IDENTITY,
                visibility: Visibility::Hidden,
                uniform: GlassShadowUniformGpu::default(),
            };
        }
        let (away, up) = light_frame(towards_light, optics.min_light_up);
        let level = (1.0 - up * up).max(0.0).sqrt();
        // The centre projected along the light onto the ground, from the quad's centre; a sunk
        // centre's cap lies within the shadow of the same sphere centred on the ground.
        let reach = centre.max(0.0) * level / up;
        let along = 2.0 * optics.decal_scale / up;
        let across = 2.0 * optics.decal_scale;
        let ground = -(height + lift - SHADOW_LIFT) / radius;
        let transform = Transform::from_xyz(away.x * reach * share, ground, away.y * reach * share)
            .with_rotation(Quat::from_rotation_y(f32::atan2(-away.y, away.x)))
            .with_scale(Vec3::new(along * share, 1.0, across * share));
        Self {
            transform,
            visibility: Visibility::Inherited,
            uniform: GlassShadowUniformGpu {
                frame: Vec4::new(along, across, -reach, centre),
                light: Vec4::new(-level, up, strength, 0.0),
                profile: optics.profile(),
            },
        }
    }
}

/// How much of its glass shadow the record keeps at `height` world units above its ground: 1 on
/// the ground and during a cliff jump, 0 from [`AIRBORNE_FADE_HEIGHT`] up, smooth between.
fn footing(instance: &BubbleRenderInstance, height: f32) -> f32 {
    if instance.cliff_jump.is_some() {
        return 1.0;
    }
    let risen = (height / AIRBORNE_FADE_HEIGHT).clamp(0.0, 1.0);
    1.0 - risen * risen * (3.0 - 2.0 * risen)
}

/// The ground direction away from `towards_light` (Bevy `x`, `z`; `+x` for a light straight up)
/// and the light's upward component, raised to `min_up`.
fn light_frame(towards_light: Vec3, min_up: f32) -> (Vec2, f32) {
    let light = towards_light.try_normalize().unwrap_or(Vec3::Y);
    let level = Vec2::new(light.x, light.z);
    let away = (-level).try_normalize().unwrap_or(Vec2::X);
    (away, light.y.clamp(min_up, 1.0))
}

/// Gives every new bubble its glass shadow decal: a hidden child with its own material, which
/// [`update_glass_shadows`] places and shows. Runs once per bubble, never in a steady frame.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn attach_glass_shadows(
    mut commands: Commands<'_, '_>,
    assets: Option<Res<'_, GlassShadowAssets>>,
    materials: Option<ResMut<'_, Assets<GlassShadowMaterial>>>,
    added: Query<'_, '_, Entity, (Added<BubbleInstance>, Without<GlassShadowChild>)>,
) {
    let (Some(assets), Some(mut materials)) = (assets, materials) else {
        return;
    };
    for bubble in &added {
        let material = materials.add(GlassShadowMaterial {
            uniform: GlassShadowUniformGpu::default(),
        });
        let decal = commands
            .spawn((
                Mesh3d(assets.quad.clone()),
                MeshMaterial3d(material),
                Transform::IDENTITY,
                Visibility::Hidden,
                GlassShadowMarker,
            ))
            .set_parent(bubble)
            .id();
        commands.entity(bubble).insert(GlassShadowChild(decal));
    }
}

/// The decals [`update_glass_shadows`] writes.
type DecalQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static mut Visibility,
        &'static MeshMaterial3d<GlassShadowMaterial>,
    ),
    With<GlassShadowMarker>,
>;

/// The bubbles whose decals [`update_glass_shadows`] writes: every one that is not parked.
type ShadowingBubbles<'w, 's> = Query<
    'w,
    's,
    (
        &'static BubbleInstance,
        &'static MeshMaterial3d<BubbleDomeMaterial>,
        &'static GlassShadowChild,
        Option<&'static RenderLayers>,
    ),
    Without<ParkedBattleBubble>,
>;

/// Writes [`GlassShadowPose::of`] into the decal of every bubble that is not parked: from its
/// record, its primary light ([`primary_light`], as `bubble_optics::sync_optics` gives its
/// glass) and its shell. Every write compares first. Without the loaded [`BubbleOptics`] it
/// writes nothing and the decals stay hidden.
// PERFORMANCE RATIONALE:
// Why: It runs every frame for every bubble (400 in a battle), and the steady-state tests require
// that a frame with nothing new neither allocates nor flags a change.
// What: Lookups by entity and handle, `Copy` values and compare-first writes; the material is
// reached through `get_mut` only when its uniform differs.
// Trade-off: A pose is computed per bubble and frame (a square root and an arc tangent), in
// exchange for a decal that follows the record and the shell with no change-detection noise.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_glass_shadows(
    optics: Option<Res<'_, BubbleOptics>>,
    stills: Option<Res<'_, BubbleStills>>,
    bubble_materials: Option<Res<'_, Assets<BubbleDomeMaterial>>>,
    materials: Option<ResMut<'_, Assets<GlassShadowMaterial>>>,
    lights: OpticsLights<'_, '_>,
    bubbles: ShadowingBubbles<'_, '_>,
    mut decals: DecalQuery<'_, '_>,
) {
    let (Some(optics), Some(bubble_materials), Some(mut materials)) =
        (optics, bubble_materials, materials)
    else {
        return;
    };
    for (bubble, bubble_material, child, layers) in &bubbles {
        let Some(shown) = bubble_materials.get(&bubble_material.0) else {
            continue;
        };
        let Ok((mut transform, mut visibility, material)) = decals.get_mut(child.0) else {
            continue;
        };
        // A look with a still picture casts its own shadow: a solid token's is darker than glass.
        let look = BubbleLook::of_flags(shown.uniform.feature_flags);
        let profile = stills
            .as_deref()
            .and_then(|stills| stills.look(look))
            .map_or(&optics.glass_shadow, |look| &look.shadow);
        let pose = GlassShadowPose::of(
            &bubble.0,
            primary_light(&lights, layers).truncate(),
            &shown.shell,
            profile,
        );
        // A 3D model casts its own shadow into the shadow maps.
        if shown.uniform.feature_flags & FLAG_MODEL != 0 {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(pose.visibility);
        if pose.visibility == Visibility::Hidden {
            continue;
        }
        transform.set_if_neq(pose.transform);
        if materials
            .get(&material.0)
            .is_some_and(|current| current.uniform != pose.uniform)
        {
            if let Some(current) = materials.get_mut(&material.0) {
                current.uniform = pose.uniform;
            }
        }
    }
}

/// Registers the decal material, its quad and the two systems, which run in
/// [`BattleSet::Present`](crate::battle_pipeline::BattleSet::Present) after the stance system
/// has written the shells.
pub struct GlassShadowPlugin;

impl Plugin for GlassShadowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<GlassShadowMaterial>::default())
            .add_systems(Startup, setup_glass_shadow_assets)
            .add_systems(
                Update,
                (attach_glass_shadows, update_glass_shadows)
                    .chain()
                    .after(crate::effects::stance::present_stances)
                    .in_set(crate::battle_pipeline::BattleSet::Present),
            );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sim_types::enums::{AnimState, SilhouetteClass, WeaponVisualKind};
    use sim_types::{CliffJumpPhaseView, CliffJumpView};
    use sim_types::{EntityId, FootprintShape, PlayerId, UnitTypeId};

    /// Agreement of composed world values, world units.
    const TOLERANCE: f32 = 1e-4;

    /// A record of shape `shape`, radius `radius`, `height` above ground `ground_z` at `(x, y)`.
    pub(crate) fn record(
        shape: ShapeKind,
        radius: f32,
        height: f32,
        ground_z: f32,
        (x, y): (f32, f32),
    ) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(1),
            shape,
            silhouette: SilhouetteClass::LightProngs,
            unit_type: UnitTypeId(1),
            owner: PlayerId(0),
            world_pos: [x, y, ground_z + height],
            ground_z,
            radius,
            velocity: [0.0, 0.0],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state: AnimState::Idle,
            attack_swing: None,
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

    fn dome() -> ShapeKind {
        ShapeKind::BuildingDome {
            footprint_w: 2,
            footprint_h: 2,
            shape: FootprintShape::full(2, 2),
        }
    }

    /// The bubble's transform as the live synchroniser writes it.
    fn parent_of(instance: &BubbleRenderInstance) -> Transform {
        let is_dome = matches!(instance.shape, ShapeKind::BuildingDome { .. });
        let lift = if is_dome { 0.0 } else { instance.radius };
        Transform::from_xyz(
            instance.world_pos[0],
            instance.world_pos[2] + lift,
            instance.world_pos[1],
        )
        .with_scale(Vec3::splat(instance.radius))
    }

    /// The shell of a unit with a fade `fade` and a sink of `sink` world units.
    fn shell(fade: f32, sink: f32) -> ShellUniformGpu {
        ShellUniformGpu {
            shape: Vec4::new(sink, 0.0, 0.0, 0.0),
            driven: Vec4::new(1.0, 0.0, fade, 0.0),
            ..ShellUniformGpu::default()
        }
    }

    /// The world point a uv of the decal's quad lies at.
    fn world_of(parent: &Transform, pose: &GlassShadowPose, uv: Vec2) -> Vec3 {
        let local = Vec3::new(uv.x - 0.5, 0.0, uv.y - 0.5);
        parent.mul_transform(pose.transform).transform_point(local)
    }

    /// `glass_shadow.wgsl`'s test, on the CPU: the share `q` of the shadowing sphere's radius at
    /// which the light ray from the decal's point at `uv` passes its centre, if it is shadowed.
    fn shadow_q(uniform: &GlassShadowUniformGpu, uv: Vec2) -> Option<f32> {
        let ground = (uv - Vec2::splat(0.5)) * uniform.frame.truncate().truncate();
        let to_point = Vec3::new(ground.x - uniform.frame.z, -uniform.frame.w, ground.y);
        let light = Vec3::new(uniform.light.x, uniform.light.y, 0.0);
        let along = to_point.dot(light);
        let distance_sq = to_point.length_squared();
        let miss_sq = distance_sq - along * along;
        let inside = distance_sq <= 1.0;
        (inside || (along < 0.0 && miss_sq < 1.0)).then(|| miss_sq.clamp(0.0, 1.0).sqrt())
    }

    /// The exact shadow test in world space: whether the ray from `point` towards `light` passes
    /// within `radius` of `centre`, ahead of the point or from inside the sphere.
    fn shadowed_in_world(point: Vec3, light: Vec3, centre: Vec3, radius: f32) -> bool {
        let to_point = point - centre;
        let along = to_point.dot(light);
        let inside = to_point.length_squared() <= radius * radius;
        inside || (along < 0.0 && to_point.length_squared() - along * along < radius * radius)
    }

    /// U-GS1 (plan `2026-12-09-grey-backdrop-ml-matting` Amendment 4): for spheres on the ground
    /// and above it, domes and several lights, the decal lies on the record's ground, and every
    /// point of its quad is shadowed in the shader's frame exactly when the light ray from its
    /// world point passes through the bubble's sphere; the quad holds the whole shadow.
    #[test]
    fn the_decal_is_the_exact_shadow_of_the_sphere_on_the_ground() {
        let optics = GlassShadowOptics::default();
        let lights = [
            Vec3::new(-0.4, 0.8, -0.2),
            Vec3::new(0.3, 0.5, 0.6),
            Vec3::Y,
            Vec3::new(1.0, 0.05, 0.0),
        ];
        let cases = [
            (ShapeKind::UnitSphere, 0.75, 0.0),
            (ShapeKind::UnitSphere, 0.5, 1.0),
            (dome(), 1.5, 0.0),
        ];
        for towards in lights {
            for (shape, radius, height) in cases {
                let instance = record(shape, radius, height, 2.0, (3.0, 4.0));
                let parent = parent_of(&instance);
                let pose = GlassShadowPose::of(&instance, towards, &shell(0.0, 0.0), &optics);
                assert_eq!(pose.visibility, Visibility::Inherited);
                let (_, up) = light_frame(towards, optics.min_light_up);
                let light = {
                    let level = Vec2::new(towards.x, towards.z).normalize_or_zero()
                        * (1.0 - up * up).sqrt();
                    Vec3::new(level.x, up, level.y)
                };
                let mut shadowed = 0;
                let mut border = 0;
                for step_u in 0_u8..=40 {
                    for step_v in 0_u8..=40 {
                        let uv = Vec2::new(f32::from(step_u), f32::from(step_v)) / 40.0;
                        let point = world_of(&parent, &pose, uv);
                        let case = format!("{shape:?} r {radius} h {height} L {towards} uv {uv}");
                        assert!(
                            (point.y - (instance.ground_z + SHADOW_LIFT)).abs() < TOLERANCE,
                            "{case}: the quad lies at {}",
                            point.y
                        );
                        let ground_point = Vec3::new(point.x, instance.ground_z, point.z);
                        let in_world =
                            shadowed_in_world(ground_point, light, parent.translation, radius);
                        let in_shader = shadow_q(&pose.uniform, uv);
                        let q_margin = in_shader.is_some_and(|q| q > 0.98);
                        if !q_margin {
                            assert_eq!(in_shader.is_some(), in_world, "{case}");
                        }
                        shadowed += usize::from(in_shader.is_some());
                        let edge = step_u == 0 || step_u == 40 || step_v == 0 || step_v == 40;
                        border += usize::from(edge && in_shader.is_some());
                    }
                }
                assert!(
                    shadowed > 50,
                    "{shape:?} {towards}: {shadowed} points shadowed"
                );
                assert_eq!(
                    border, 0,
                    "{shape:?} {towards}: the shadow reaches the quad's edge"
                );
            }
        }
    }

    /// U-GS1: a ground unit's uniform does not depend on where it stands or on its ground's
    /// height, so walking (over ramps, too) writes no material; and the uniform is three rows.
    #[test]
    fn a_walking_unit_keeps_its_uniform() {
        assert_eq!(size_of::<GlassShadowUniformGpu>(), 48);
        assert_eq!(align_of::<GlassShadowUniformGpu>(), 16);
        let optics = GlassShadowOptics::default();
        let light = Vec3::new(-0.4, 0.8, -0.2);
        let first = GlassShadowPose::of(
            &record(ShapeKind::UnitSphere, 0.6, 0.0, 0.0, (1.0, 1.0)),
            light,
            &shell(0.0, 0.0),
            &optics,
        );
        for (ground_z, at) in [(0.0, (40.0, 7.5)), (3.25, (12.0, 90.0)), (6.5, (0.1, 0.2))] {
            let pose = GlassShadowPose::of(
                &record(ShapeKind::UnitSphere, 0.6, 0.0, ground_z, at),
                light,
                &shell(0.0, 0.0),
                &optics,
            );
            assert_eq!(pose, first);
        }
        // A unit held above uneven ground: the f32 height `(ground + 1) − ground` moves by ulps.
        let held = |ground_z: f32| {
            let mut instance = record(ShapeKind::UnitSphere, 0.6, 0.0, ground_z, (5.0, 5.0));
            instance.world_pos[2] = ground_z + 1.0;
            GlassShadowPose::of(&instance, light, &shell(0.0, 0.0), &optics).uniform
        };
        for ground_z in [0.1, 0.7, 1.3, 2.9, 3.3] {
            assert_eq!(held(ground_z), held(0.0), "ground {ground_z}");
        }
    }

    /// A unit in the air casts no glass shadow, one on the ground does, the change between them
    /// has no step, and a cliff jumper keeps its shadow.
    #[test]
    fn only_a_unit_on_the_ground_casts_a_glass_shadow() {
        let optics = GlassShadowOptics::default();
        let light = Vec3::new(-0.4, 0.8, -0.2);
        let at = |height: f32, jumping: bool| {
            let mut instance = record(ShapeKind::UnitSphere, 0.8, height, 1.0, (2.0, 2.0));
            instance.cliff_jump = jumping.then_some(CliffJumpView {
                phase: CliffJumpPhaseView::Flight,
                progress: 0.5,
            });
            let pose = GlassShadowPose::of(&instance, light, &shell(0.0, 0.0), &optics);
            if pose.visibility == Visibility::Hidden {
                0.0
            } else {
                pose.uniform.light.z
            }
        };
        assert!((at(0.0, false) - 1.0).abs() < 1e-6);
        assert!(at(2.5, false).abs() < f32::EPSILON);
        assert!((at(2.5, true) - 1.0).abs() < 1e-6);
        let mut last = at(0.0, false);
        for step in 1_u8..=50 {
            let strength = at(f32::from(step) * 0.05, false);
            assert!(
                strength <= last && last - strength < 0.05,
                "step {step}: {last} to {strength}"
            );
            last = strength;
        }
        assert!(last.abs() < f32::EPSILON);
    }

    /// U-GS2: the shadowing sphere shrinks towards the foot by the shadow lane and sinks by the
    /// shell's sink, as the shadow caster did; its strength is `1 − driven.z`; a whole fade or a
    /// sink below the ground hides it.
    #[test]
    fn the_shadow_follows_the_shell_lane_and_sink() {
        let optics = GlassShadowOptics::default();
        let light = Vec3::new(-0.4, 0.8, -0.2);
        let unit = record(ShapeKind::UnitSphere, 0.8, 0.0, 1.0, (2.0, 2.0));
        let parent = parent_of(&unit);
        for fade in [0.0, 0.25, 0.5, 0.9] {
            for sink in [0.0, 0.3, 1.1, 1.75] {
                let pose = GlassShadowPose::of(&unit, light, &shell(fade, sink), &optics);
                let share = 1.0 - fade;
                let foot_height = 0.0;
                let centre = foot_height + share * unit.radius - sink;
                let case = format!("fade {fade} sink {sink}");
                let hidden = centre <= -share * unit.radius;
                assert_eq!(pose.visibility == Visibility::Hidden, hidden, "{case}");
                if hidden {
                    continue;
                }
                assert!((pose.uniform.light.z - share).abs() < 1e-6, "{case}");
                assert!(
                    (pose.uniform.frame.w - centre / (share * unit.radius)).abs() < 1e-4,
                    "{case}: centre {}",
                    pose.uniform.frame.w
                );
                let world = parent.mul_transform(pose.transform);
                let full = 2.0 * optics.decal_scale * unit.radius;
                assert!(
                    (world.scale.z - full * share).abs() < TOLERANCE,
                    "{case}: across {}",
                    world.scale.z
                );
            }
        }
        let gone = GlassShadowPose::of(&unit, light, &shell(1.0, 0.0), &optics);
        assert_eq!(gone.visibility, Visibility::Hidden);
    }

    /// The material sorts after the smog and before bubbles, blends premultiplied, and casts no
    /// shadow of its own.
    #[test]
    fn the_decal_material_sorts_before_bubbles_and_blends_premultiplied() {
        let material = GlassShadowMaterial {
            uniform: GlassShadowUniformGpu::default(),
        };
        assert_eq!(material.alpha_mode(), AlphaMode::Premultiplied);
        assert!(material.depth_bias() < -crate::camera::MAX_CAMERA_DISTANCE);
        let mut world = World::new();
        let decal = world.spawn(GlassShadowMarker).id();
        assert!(world.entity(decal).contains::<NotShadowCaster>());
    }
}
