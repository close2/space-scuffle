//! Diegetic tactical indicators: procedural SDF ground selection reticle and overhead HUD bars.
//!
//! # Architectural Responsibilities
//! This module renders tactical combat indicators:
//! - **Procedural SDF Holographic Selection Reticle:** Dual anti-aliased concentric rings, 4 rotating
//!   swept-arc corner brackets, 12 radial compass tick marks, and an inner ambient energy haze.
//! - **Floating Overhead Health & Shield Bar:** Billboarded dual-segment progress bar displaying live HP and shield ratios.
//! - **Air Unit Drop Shadow & Tether:** Ground shadow circle and vertical tether line for hovering air units.
//! - **Building Foundation Plate:** Metallic grid baseplate under building domes.
//!
//! Hull facing direction and attack target-lock aperture are rendered directly on the sphere's glass shell
//! in `bubble_dome.wgsl` (`FLAG_FACING_STRIPE` and `FLAG_ATTACK_APERTURE`).
//!
//! # Invariants
//! - `SelectionRingUniformGpu` memory layout is strictly 32 bytes and 16-byte aligned matching `selection_ring.wgsl`.
//! - Tactical reticle mesh is a flat ground quad plane pre-allocated once and shared across all entities.
//! - Every bubble has the same children: ring, bar root (background, HP and shield bars), air
//!   shadow and tether; the shadow and tether are hidden on a bubble that is not airborne.
//!   [`IndicatorPose::of`] is the only source of their values, for a fresh spawn
//!   ([`attach_bubble_indicators`]) and for a reused render entity ([`IndicatorWriter`]), so a
//!   reused bubble's children are a fresh bubble's (plan `2026-11-29-render-entity-pool` D-5, D-6).
//! - The shadow and tether follow the record's ground: [`update_indicators_system`] writes
//!   [`AirPose::of`] (which [`IndicatorPose::of`] uses too) into them when what a bubble's
//!   indicators show moved ([`IndicatorsWritten`]), so a steady frame looks no indicator up. The shadow lies [`SHADOW_LIFT`] above the record's `ground_z`
//!   for every radius, and the tether runs from the bubble's centre to it (plan
//!   `2026-11-30-terrain-and-air-indicators` D-5, D-6).
//! - No indicator casts a shadow-map shadow ([`NotShadowCaster`]): they are symbols, and the shadow
//!   maps draw a whole mesh whatever its shader leaves clear. The ring of a selected flyer hangs in
//!   the air, so its quad would lie on the ground beside the unit as a black square.
//! - A parked render entity ([`ParkedBattleBubble`]) is never written by
//!   [`update_indicators_system`].

use crate::bubble_look::BubbleLook;
use crate::bubble_shader::BubbleInstance;
use crate::lab_ui::LabState;
use crate::raised::RaisedLooks;
use crate::render_pool::ParkedBattleBubble;
use crate::scene_controller::LiveBattleBubble;
use bevy::ecs::system::SystemParam;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderRef};
use sim_types::enums::ShapeKind;
use sim_types::snapshot::BubbleRenderInstance;

/// Marker for the ground selection ring entity.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct GroundRingMarker;

/// Marker for the air unit ground shadow circle.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct AirShadowMarker;

/// Marker for the vertical air tether helper line.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct AirTetherMarker;

/// Marker for the floating overhead Health and Shield bar root.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverheadBarRootMarker;

/// Marker for the active Health fill mesh inside the overhead bar.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct OverheadHpBarMarker;

/// Marker for the active Shield fill mesh inside the overhead bar.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct OverheadShieldBarMarker;

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// GPU uniform buffer struct matching `struct SelectionRingUniform` in `selection_ring.wgsl`.
    // PERFORMANCE RATIONALE:
    // Why: WebGPU uniform buffers require strict 16-byte alignment.
    // What: Fields total exactly 32 bytes (16B Vec4 + 4x 4B fields).
    // Trade-off: A field more or less must keep the total a multiple of 16 bytes.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct SelectionRingUniformGpu {
        /// Team tint color (RGBA).
        pub team_color: Vec4,
        /// Ground reticle radius in world units.
        pub radius: f32,
        /// Active selection visibility flag (1 = selected/visible, 0 = hidden).
        pub is_selected: u32,
        /// Breathing pulse oscillation speed.
        pub pulse_speed: f32,
        /// 1 round a building drawn as a tile (a still look): only what lies clear of the tile
        /// is drawn, and it is drawn behind it.
        pub on_tile: u32,
    }
}
pub use gpu_layout::SelectionRingUniformGpu;

impl Default for SelectionRingUniformGpu {
    fn default() -> Self {
        Self {
            team_color: Vec4::ZERO,
            radius: 1.0,
            is_selected: 0,
            pulse_speed: 5.0,
            on_tile: 0,
        }
    }
}

/// Custom Bevy 3D material implementing the procedural SDF holographic selection reticle.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SelectionRingMaterial {
    /// GPU uniform buffer for selection ring reticle.
    #[uniform(0)]
    pub uniform: SelectionRingUniformGpu,
}

impl Material for SelectionRingMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/selection_ring.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn depth_bias(&self) -> f32 {
        // World units towards the camera in the back-to-front sort: a tile covers its own reticle.
        if self.uniform.on_tile == 1 {
            -0.1
        } else {
            0.0
        }
    }
}

/// Shared mesh and material assets for tactical indicators.
#[derive(Resource)]
pub struct IndicatorAssets {
    /// Procedural SDF holographic ground selection plane mesh.
    pub selection_plane_mesh: Handle<Mesh>,
    /// Air drop shadow disc mesh.
    pub shadow_disc_mesh: Handle<Mesh>,
    /// Air vertical tether cylinder mesh.
    pub tether_line_mesh: Handle<Mesh>,
    /// Baseplate grid mesh for building domes.
    pub baseplate_mesh: Handle<Mesh>,
    // Overhead UI meshes
    /// Overhead bar background dark border quad.
    pub bar_bg_mesh: Handle<Mesh>,
    /// Overhead HP fill quad.
    pub hp_bar_mesh: Handle<Mesh>,
    /// Overhead Shield fill quad.
    pub shield_bar_mesh: Handle<Mesh>,
    // Indicator materials
    /// High-health green material.
    pub hp_green_mat: Handle<StandardMaterial>,
    /// Mid-health gold/yellow material.
    pub hp_yellow_mat: Handle<StandardMaterial>,
    /// Critical health red material.
    pub hp_red_mat: Handle<StandardMaterial>,
    /// Shield cyan emissive material.
    pub shield_cyan_mat: Handle<StandardMaterial>,
    /// Dark HUD bar background material.
    pub bar_bg_mat: Handle<StandardMaterial>,
    /// The air shadow's translucent black.
    pub air_shadow_mat: Handle<StandardMaterial>,
}

// PERFORMANCE RATIONALE:
// Why: Generating procedural indicator meshes on every frame causes catastrophic memory allocation.
// What: All indicator meshes (selection ground quad, shadows, bars) are pre-allocated once
// at startup and shared across all active bubble instances.
// Trade-off: Fixed set of indicator geometries in exchange for zero garbage collection during battle.
/// Initializes pre-allocated indicator meshes and shared materials.
pub fn setup_indicator_assets_system(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
) {
    let hp_green_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.2, 0.9, 0.3),
        emissive: LinearRgba::rgb(0.3, 1.8, 0.4),
        unlit: true,
        ..default()
    });

    let hp_yellow_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.85, 0.2),
        emissive: LinearRgba::rgb(2.0, 1.6, 0.3),
        unlit: true,
        ..default()
    });

    let hp_red_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.2, 0.15),
        emissive: LinearRgba::rgb(2.5, 0.4, 0.3),
        unlit: true,
        ..default()
    });

    let shield_cyan_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.15, 0.8, 1.0),
        emissive: LinearRgba::rgb(0.4, 2.0, 3.2),
        unlit: true,
        ..default()
    });

    let bar_bg_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.04, 0.05, 0.08),
        unlit: true,
        ..default()
    });

    let air_shadow_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.0, 0.0, 0.0, 0.6),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });

    let assets = IndicatorAssets {
        selection_plane_mesh: meshes.add(Plane3d::default().mesh().size(1.0, 1.0)),
        shadow_disc_mesh: meshes.add(Cylinder::new(0.9, 0.02)),
        tether_line_mesh: meshes.add(Cylinder::new(0.02, 1.0)),
        baseplate_mesh: meshes.add(Cuboid::new(2.4, 0.1, 2.4)),
        bar_bg_mesh: meshes.add(Cuboid::new(1.04, 0.14, 0.02)),
        hp_bar_mesh: meshes.add(Cuboid::new(1.0, 0.07, 0.03)),
        shield_bar_mesh: meshes.add(Cuboid::new(1.0, 0.04, 0.03)),
        hp_green_mat,
        hp_yellow_mat,
        hp_red_mat,
        shield_cyan_mat,
        bar_bg_mat,
        air_shadow_mat,
    };
    commands.insert_resource(assets);
}

/// Height above its ground, world units, beyond which a bubble is airborne and shows its air
/// shadow and tether.
const AIRBORNE_HEIGHT: f32 = 0.5;

/// Height of the air shadow disc's centre above its record's ground, world units (plan
/// `2026-11-30-terrain-and-air-indicators` D-5). The disc is `0.02` radii thick and centred, so its
/// underside stays above the ground for every drawn radius below `2`.
pub const SHADOW_LIFT: f32 = 0.02;

/// Scale of the selection reticle plane relative to its bubble.
const RING_SCALE: f32 = 2.8;

/// Height of the overhead bar root above the bubble's centre, in bubble radii. The bar is opaque and
/// tested by depth against the bubble below it, so every look keeps the depth of what it draws
/// within one radius of the centre (`still_depth_point` of `bubble_dome.wgsl`).
const BAR_HEIGHT: f32 = 1.35;

/// Smallest radius the overhead bar and the air indicators are scaled against, world units.
const MIN_INDICATOR_RADIUS: f32 = 0.4;

/// The HP bar at rest: full, centred in the bar, in front of the background.
const HP_BAR_REST: Transform = Transform::from_xyz(0.0, 0.025, 0.01);

/// The shield bar at rest: full, below the HP bar.
const SHIELD_BAR_REST: Transform = Transform::from_xyz(0.0, -0.035, 0.01);

/// Breathing pulse of the selection reticle.
const RING_PULSE_SPEED: f32 = 5.0;

/// Local Y offset of a selection reticle plane relative to its parent bubble's centre.
///
/// Non-raised records keep their existing fixed offsets (`0.02` for domes, `-0.98` for spheres);
/// raised records place the ring on the ground under the pillar foot (`ground_z + SHADOW_LIFT`).
fn ring_y_offset(instance: &BubbleRenderInstance, looks: Option<&RaisedLooks>) -> f32 {
    let is_dome = matches!(instance.shape, ShapeKind::BuildingDome { .. });
    if is_dome {
        return 0.02;
    }
    if looks.is_some_and(|looks| looks.is_raised(instance.unit_type)) {
        let radius = instance.radius.max(f32::MIN_POSITIVE);
        let span = (instance.world_pos[2] - instance.ground_z) + radius - SHADOW_LIFT;
        -span / radius
    } else {
        -0.98
    }
}

/// Where the air shadow and tether of one bubble are drawn, and whether: a pure function of its
/// record, written at arrival ([`IndicatorPose::of`]) and every frame after
/// ([`update_indicators_system`]). Transforms are relative to the bubble, whose transform the live
/// synchroniser writes: translation `(x, altitude + lift, y)` with `lift` the radius for a sphere
/// and 0 for a dome, scale the radius, no rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirPose {
    /// The shadow disc: centred [`SHADOW_LIFT`] world units above the record's ground.
    pub shadow: Transform,
    /// The tether line: from the bubble's centre down to the shadow.
    pub tether: Transform,
    /// Visibility of the ground shadow disc: shown while airborne or raised.
    pub shadow_visibility: Visibility,
    /// Visibility of the vertical tether line: shown while airborne and not raised.
    pub tether_visibility: Visibility,
}

impl AirPose {
    /// The air pose of `instance`, accounting for `looks` when present. Pure.
    ///
    /// With `r` the drawn radius, `lift` the bubble centre's height above the record's altitude
    /// and `h` that altitude above `ground_z` (world units), the shadow lies
    /// `span = h + lift − SHADOW_LIFT` below the centre, which the bubble's scale `r` turns into
    /// `−span / r` local units: its world height is `ground_z + SHADOW_LIFT` for every radius.
    /// The tether is centred halfway and `span` long. Sizes (the disc's width, the line's
    /// thickness) keep their scale against `max(r, MIN_INDICATOR_RADIUS)`. A tether shorter than
    /// `SHADOW_LIFT` (a dome on the ground, whose air indicators are hidden) keeps that length, so
    /// no scale collapses to zero. For a raised unit (`looks` lookup), the shadow stays visible
    /// on the ground while the tether is hidden because the mist pillar is the visual link.
    #[must_use]
    pub fn of(instance: &BubbleRenderInstance, looks: Option<&RaisedLooks>) -> Self {
        let is_dome = matches!(instance.shape, ShapeKind::BuildingDome { .. });
        let raised = looks.is_some_and(|looks| looks.is_raised(instance.unit_type));
        let radius = instance.radius.max(f32::MIN_POSITIVE);
        let lift = if is_dome { 0.0 } else { radius };
        let height = instance.world_pos[2] - instance.ground_z;
        let span = height + lift - SHADOW_LIFT;
        let tether_span = if span.abs() < SHADOW_LIFT {
            SHADOW_LIFT.copysign(span)
        } else {
            span
        };
        let size = 1.0 / radius.max(MIN_INDICATOR_RADIUS);
        let shadow_visibility = if raised || height > AIRBORNE_HEIGHT {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let tether_visibility = if !raised && height > AIRBORNE_HEIGHT {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        Self {
            shadow: Transform::from_xyz(0.0, -span / radius, 0.0)
                .with_scale(Vec3::new(size, 1.0, size)),
            tether: Transform::from_xyz(0.0, -tether_span / (2.0 * radius), 0.0)
                .with_scale(Vec3::new(size, tether_span / radius, size)),
            shadow_visibility,
            tether_visibility,
        }
    }
}

/// Where and how every indicator child of one bubble is drawn when the bubble arrives: the one
/// source of child values for a fresh spawn and for a reused render entity (plan
/// `2026-11-29-render-entity-pool` D-5, D-6). Transforms are relative to the bubble, whose scale
/// is its radius in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndicatorPose {
    /// The selection reticle plane.
    pub ring: Transform,
    /// The reticle's material uniform: team colour, radius and selection.
    pub ring_uniform: SelectionRingUniformGpu,
    /// Visibility of the reticle and the overhead bar: shown while selected.
    pub selection: Visibility,
    /// The overhead bar root.
    pub bar_root: Transform,
    /// The HP bar, full.
    pub hp_bar: Transform,
    /// The shield bar, full.
    pub shield_bar: Transform,
    /// The air shadow disc ([`AirPose::shadow`]).
    pub shadow: Transform,
    /// The air tether line ([`AirPose::tether`]).
    pub tether: Transform,
    /// Visibility of the air shadow disc ([`AirPose::shadow_visibility`]).
    pub shadow_visibility: Visibility,
    /// Visibility of the air tether line ([`AirPose::tether_visibility`]).
    pub tether_visibility: Visibility,
    /// The owner's colour, of the tether's team material.
    pub team_color: Color,
}

impl IndicatorPose {
    /// The pose of `instance`'s indicators in its owner's `style`. Pure.
    #[must_use]
    pub fn of(
        instance: &BubbleRenderInstance,
        style: crate::player_presentation::PlayerStyle,
        looks: Option<&RaisedLooks>,
    ) -> Self {
        let ground_y_offset = ring_y_offset(instance, looks);
        let selection = if instance.selected {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let air = AirPose::of(instance, looks);
        let inv_r = 1.0 / instance.radius.max(MIN_INDICATOR_RADIUS);
        Self {
            ring: Transform::from_xyz(0.0, ground_y_offset, 0.0)
                .with_scale(Vec3::splat(RING_SCALE)),
            ring_uniform: SelectionRingUniformGpu {
                team_color: style.linear,
                radius: instance.radius,
                is_selected: u32::from(instance.selected),
                pulse_speed: RING_PULSE_SPEED,
                on_tile: 0,
            },
            selection,
            bar_root: Transform::from_xyz(0.0, BAR_HEIGHT, 0.0).with_scale(Vec3::splat(inv_r)),
            hp_bar: HP_BAR_REST,
            shield_bar: SHIELD_BAR_REST,
            shadow: air.shadow,
            tether: air.tether,
            shadow_visibility: air.shadow_visibility,
            tether_visibility: air.tether_visibility,
            team_color: style.color(),
        }
    }
}

/// What [`update_indicators_system`] last wrote a bubble's indicators from, on the bubble itself;
/// `None` before the first time and after anything else wrote them ([`IndicatorWriter::restyle`]).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct IndicatorsWritten(Option<IndicatorInputs>);

/// All that [`update_indicators_system`] derives a bubble's indicators from.
#[derive(Debug, Clone, Copy, PartialEq)]
struct IndicatorInputs {
    /// The owner's colour.
    style: crate::player_presentation::PlayerStyle,
    /// The drawn radius, world units.
    radius: f32,
    /// The record's altitude above its ground, world units.
    height: f32,
    /// Whether the bubble is a building's dome.
    is_dome: bool,
    /// Whether the unit is drawn raised on a mist pillar.
    raised: bool,
    /// Health and shield ratios of the bar; `None` while the unit is not marked as selected.
    bar: Option<(f32, f32)>,
    /// [`SelectionRingUniformGpu::on_tile`].
    on_tile: u32,
}

/// The team material of a bubble's tether: unlit, glowing in the owner's colour.
fn team_material(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        emissive: LinearRgba::from(color) * 1.5,
        unlit: true,
        ..default()
    }
}

/// Spawns indicator child entities (SDF selection reticle plane, overhead HP/Shield bar, air
/// shadow and tether) under a bubble entity, placed by [`IndicatorPose::of`].
pub fn attach_bubble_indicators(
    commands: &mut Commands<'_, '_>,
    parent: Entity,
    instance: &BubbleRenderInstance,
    assets: &IndicatorAssets,
    materials: &mut Assets<StandardMaterial>,
    ring_materials: &mut Assets<SelectionRingMaterial>,
    style: crate::player_presentation::PlayerStyle,
) {
    attach_bubble_indicators_with_looks(
        commands,
        parent,
        instance,
        assets,
        materials,
        ring_materials,
        style,
        None,
    );
}

/// Spawns indicator child entities under a bubble entity with optional [`RaisedLooks`] metadata
/// for raised-body ring and tether suppression.
// PERFORMANCE RATIONALE:
// Why: A render pool can reuse any parked bubble only if all bubbles have the same children.
// What: Every bubble carries the air shadow and tether, hidden on the ground (and tether hidden
//       for raised units).
// Trade-off: Two hidden entities per ground bubble.
#[expect(
    clippy::too_many_arguments,
    reason = "matches attach_bubble_indicators plus optional RaisedLooks"
)]
pub fn attach_bubble_indicators_with_looks(
    commands: &mut Commands<'_, '_>,
    parent: Entity,
    instance: &BubbleRenderInstance,
    assets: &IndicatorAssets,
    materials: &mut Assets<StandardMaterial>,
    ring_materials: &mut Assets<SelectionRingMaterial>,
    style: crate::player_presentation::PlayerStyle,
    looks: Option<&RaisedLooks>,
) {
    let pose = IndicatorPose::of(instance, style, looks);
    let team_mat = shared_team_material(materials, pose.team_color);
    let ring_mat_handle = ring_materials.add(SelectionRingMaterial {
        uniform: pose.ring_uniform,
    });

    let mut bubble = commands.entity(parent);
    bubble.insert(IndicatorsWritten::default());
    bubble.with_children(|builder| {
        // 1. Procedural SDF Holographic Ground Selection Reticle Quad Plane
        builder.spawn((
            Mesh3d(assets.selection_plane_mesh.clone()),
            MeshMaterial3d(ring_mat_handle),
            pose.ring,
            pose.selection,
            GroundRingMarker,
        ));

        // 2. Floating Overhead Health & Shield Bar
        builder
            .spawn((pose.bar_root, pose.selection, OverheadBarRootMarker))
            .with_children(|bar_builder| {
                // Background dark border
                bar_builder.spawn((
                    Mesh3d(assets.bar_bg_mesh.clone()),
                    MeshMaterial3d(assets.bar_bg_mat.clone()),
                    Transform::IDENTITY,
                    NotShadowCaster,
                ));
                // Green HP bar (upper half)
                bar_builder.spawn((
                    Mesh3d(assets.hp_bar_mesh.clone()),
                    MeshMaterial3d(assets.hp_green_mat.clone()),
                    pose.hp_bar,
                    OverheadHpBarMarker,
                ));
                // Cyan Shield bar (lower half)
                bar_builder.spawn((
                    Mesh3d(assets.shield_bar_mesh.clone()),
                    MeshMaterial3d(assets.shield_cyan_mat.clone()),
                    pose.shield_bar,
                    OverheadShieldBarMarker,
                ));
            });

        // 3. Air Drop Shadow & Tether Line, hidden unless airborne (tether hidden for raised)
        builder.spawn((
            Mesh3d(assets.shadow_disc_mesh.clone()),
            MeshMaterial3d(assets.air_shadow_mat.clone()),
            pose.shadow,
            pose.shadow_visibility,
            AirShadowMarker,
        ));
        builder.spawn((
            Mesh3d(assets.tether_line_mesh.clone()),
            MeshMaterial3d(team_mat),
            pose.tether,
            pose.tether_visibility,
            AirTetherMarker,
        ));
    });
}

/// One indicator entity as [`IndicatorWriter`] writes it.
type IndicatorPart = (
    &'static mut Transform,
    Option<&'static mut Visibility>,
    Option<&'static MeshMaterial3d<SelectionRingMaterial>>,
    Option<&'static mut MeshMaterial3d<StandardMaterial>>,
    Option<&'static Children>,
    (
        Has<GroundRingMarker>,
        Has<OverheadBarRootMarker>,
        Has<OverheadHpBarMarker>,
        Has<AirShadowMarker>,
        Has<AirTetherMarker>,
        Has<OverheadShieldBarMarker>,
    ),
);

/// Writes a reused bubble's indicator children to the [`IndicatorPose`] of its new unit (plan
/// `2026-11-29-render-entity-pool` D-5). Its query reaches indicator entities only: never a live
/// or parked bubble, whose components the live synchroniser writes through its own queries.
#[derive(SystemParam)]
pub struct IndicatorWriter<'w, 's> {
    /// The shared indicator meshes and materials.
    assets: Res<'w, IndicatorAssets>,
    /// Indicator children and grandchildren.
    parts: Query<'w, 's, IndicatorPart, (Without<LiveBattleBubble>, Without<ParkedBattleBubble>)>,
    /// What the bubbles' indicators were last written from.
    written: Query<'w, 's, &'static mut IndicatorsWritten>,
}

/// Sets `value` to `target` only if it differs, so an equal write flags no change.
fn set_if_neq<T: PartialEq + Copy>(value: &mut Mut<'_, T>, target: T) {
    if **value != target {
        **value = target;
    }
}

impl IndicatorWriter<'_, '_> {
    /// Writes every child of `children`, those of the bubble `bubble`, and the bar's grandchildren to `pose`:
    /// transforms, visibilities, the reticle's uniform, the HP bar's full green material and the
    /// tether's team material. Each is written only if it differs.
    pub fn restyle(
        &mut self,
        bubble: Entity,
        children: &Children,
        pose: &IndicatorPose,
        materials: &mut Assets<StandardMaterial>,
        ring_materials: &mut Assets<SelectionRingMaterial>,
    ) {
        if let Ok(mut written) = self.written.get_mut(bubble) {
            *written = IndicatorsWritten::default();
        }
        for &child in children {
            let mut bar_children = [None; 3];
            if let Ok((mut transform, visibility, ring, team, grandchildren, roles)) =
                self.parts.get_mut(child)
            {
                let (is_ring, is_bar, _, is_shadow, is_tether, _) = roles;
                let (target, shown) = if is_ring {
                    (pose.ring, pose.selection)
                } else if is_bar {
                    (pose.bar_root, pose.selection)
                } else if is_shadow {
                    (pose.shadow, pose.shadow_visibility)
                } else if is_tether {
                    (pose.tether, pose.tether_visibility)
                } else {
                    continue;
                };
                set_if_neq(&mut transform, target);
                if let Some(mut visibility) = visibility {
                    set_if_neq(&mut visibility, shown);
                }
                if let Some(ring) = ring {
                    write_ring(ring_materials, &ring.0, pose.ring_uniform);
                }
                if let (true, Some(mut team)) = (is_tether, team) {
                    wear_team_colour(materials, &mut team, pose.team_color);
                }
                for (slot, grandchild) in bar_children
                    .iter_mut()
                    .zip(grandchildren.into_iter().flatten())
                {
                    *slot = Some(*grandchild);
                }
            }
            for grandchild in bar_children.into_iter().flatten() {
                self.restyle_bar_part(grandchild, pose);
            }
        }
    }

    /// Resets one overhead bar part: the HP bar to full with the green material, the shield bar
    /// to full; the background never changes.
    fn restyle_bar_part(&mut self, part: Entity, pose: &IndicatorPose) {
        let Ok((mut transform, _, _, material, _, roles)) = self.parts.get_mut(part) else {
            return;
        };
        let (_, _, is_hp, _, _, is_shield) = roles;
        if is_hp {
            set_if_neq(&mut transform, pose.hp_bar);
            if let Some(mut material) = material {
                if material.0 != self.assets.hp_green_mat {
                    material.0.clone_from(&self.assets.hp_green_mat);
                }
            }
        } else if is_shield {
            set_if_neq(&mut transform, pose.shield_bar);
        }
    }
}

/// Writes `uniform` into the reticle material `handle` if it differs.
fn write_ring(
    ring_materials: &mut Assets<SelectionRingMaterial>,
    handle: &Handle<SelectionRingMaterial>,
    uniform: SelectionRingUniformGpu,
) {
    if ring_materials
        .get(handle)
        .is_some_and(|material| material.uniform != uniform)
    {
        if let Some(material) = ring_materials.get_mut(handle) {
            material.uniform = uniform;
        }
    }
}

/// The one tether material of the team colour `color`, added to `materials` on its first use.
///
/// Bubbles share it: a `StandardMaterial` binds six samplers, and wgpu's Direct3D 12 backend has room
/// for 2048 in all, so a material per bubble ended a battle of some 300 units. The handle is made
/// from the colour's bits, so it needs no table, and the materials number as many as the players'
/// colours.
fn shared_team_material(
    materials: &mut Assets<StandardMaterial>,
    color: Color,
) -> Handle<StandardMaterial> {
    /// Tells these handles from others made from a number.
    const TETHER_HANDLES: u128 = 0x7e74_e25a << 96;
    let srgba = color.to_srgba();
    let bits = [srgba.red, srgba.green, srgba.blue]
        .iter()
        .fold(0_u128, |bits, part| bits << 32 | u128::from(part.to_bits()));
    let handle = Handle::weak_from_u128(TETHER_HANDLES | bits);
    if !materials.contains(&handle) {
        materials.insert(&handle, team_material(color));
    }
    handle
}

/// Gives a tether the shared material of the team colour `color` unless it wears it.
fn wear_team_colour(
    materials: &mut Assets<StandardMaterial>,
    worn: &mut Mut<'_, MeshMaterial3d<StandardMaterial>>,
    color: Color,
) {
    let wanted = shared_team_material(materials, color);
    if worn.0 != wanted {
        worn.0 = wanted;
    }
}

/// The overhead bar parts [`update_indicators_system`] writes: the bar roots' visibility, the HP
/// bar's scale and material, the shield bar's scale, and the bar roots' children.
#[derive(SystemParam)]
#[expect(
    clippy::type_complexity,
    reason = "a Bevy query declares its whole data access in one type"
)]
pub struct OverheadBarParts<'w, 's> {
    /// Bar roots.
    roots: Query<
        'w,
        's,
        &'static mut Visibility,
        (With<OverheadBarRootMarker>, Without<GroundRingMarker>),
    >,
    /// HP bars.
    hp: Query<
        'w,
        's,
        (
            &'static mut Transform,
            &'static mut MeshMaterial3d<StandardMaterial>,
        ),
        (
            With<OverheadHpBarMarker>,
            Without<GroundRingMarker>,
            Without<OverheadBarRootMarker>,
        ),
    >,
    /// Shield bars.
    shield: Query<
        'w,
        's,
        &'static mut Transform,
        (
            With<OverheadShieldBarMarker>,
            Without<GroundRingMarker>,
            Without<OverheadBarRootMarker>,
            Without<OverheadHpBarMarker>,
        ),
    >,
    /// The children of a bar root.
    children: Query<'w, 's, &'static Children>,
}

/// The air shadows and tethers [`update_indicators_system`] writes: transform, visibility and
/// which of the two it is. Disjoint from every other indicator query of the system by its
/// filters.
type AirParts<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static mut Visibility,
        Has<AirShadowMarker>,
    ),
    (
        Or<(With<AirShadowMarker>, With<AirTetherMarker>)>,
        Without<GroundRingMarker>,
        Without<OverheadBarRootMarker>,
        Without<OverheadHpBarMarker>,
        Without<OverheadShieldBarMarker>,
    ),
>;

/// Writes [`AirPose::of`] `instance` into the air shadow and tether among `children`, each value
/// only if it differs (plan `2026-11-30-terrain-and-air-indicators` D-6).
fn follow_air_pose(
    instance: &BubbleRenderInstance,
    looks: Option<&RaisedLooks>,
    children: &Children,
    air: &mut AirParts<'_, '_>,
) {
    let pose = AirPose::of(instance, looks);
    for &child in children {
        if let Ok((mut transform, mut visibility, is_shadow)) = air.get_mut(child) {
            let (target, shown) = if is_shadow {
                (pose.shadow, pose.shadow_visibility)
            } else {
                (pose.tether, pose.tether_visibility)
            };
            set_if_neq(&mut transform, target);
            set_if_neq(&mut visibility, shown);
        }
    }
}

/// Shows or hides the overhead bar root `child` with the selection, and while it is shown scales
/// its HP and shield bars to `instance`'s ratios and picks the HP bar's material by threshold.
fn update_overhead_bar(
    bars: &mut OverheadBarParts<'_, '_>,
    assets: &IndicatorAssets,
    instance: &BubbleRenderInstance,
    child: Entity,
    selection_vis: Visibility,
) {
    let Ok(mut bar_vis) = bars.roots.get_mut(child) else {
        return;
    };
    if *bar_vis != selection_vis {
        *bar_vis = selection_vis;
    }
    if selection_vis == Visibility::Hidden {
        return;
    }
    let Ok(bar_children) = bars.children.get(child) else {
        return;
    };
    for &grandchild in bar_children {
        // Update Health Bar Scale & Dynamic Material Threshold
        if let Ok((mut hp_tf, mut hp_mat)) = bars.hp.get_mut(grandchild) {
            let clamped_hp = instance.hp_ratio.clamp(0.0, 1.0);
            if (hp_tf.scale.x - clamped_hp).abs() > 1e-4 {
                hp_tf.scale.x = clamped_hp;
                hp_tf.translation.x = (clamped_hp - 1.0) * 0.5;
            }

            let target_mat = if clamped_hp > 0.50 {
                &assets.hp_green_mat
            } else if clamped_hp > 0.25 {
                &assets.hp_yellow_mat
            } else {
                &assets.hp_red_mat
            };
            if hp_mat.0 != *target_mat {
                hp_mat.0.clone_from(target_mat);
            }
        }

        // Update Shield Bar Scale
        if let Ok(mut shield_tf) = bars.shield.get_mut(grandchild) {
            let clamped_shield = instance.shield_ratio.clamp(0.0, 1.0);
            if (shield_tf.scale.x - clamped_shield).abs() > 1e-4 {
                shield_tf.scale.x = clamped_shield;
                shield_tf.translation.x = (clamped_shield - 1.0) * 0.5;
            }
        }
    }
}

/// The selection reticles [`update_indicators_system`] writes.
type RingParts<'w, 's> = Query<
    'w,
    's,
    (
        &'static MeshMaterial3d<SelectionRingMaterial>,
        &'static mut Visibility,
        &'static mut Transform,
    ),
    With<GroundRingMarker>,
>;

/// Shows or hides the selection reticle `child` with the selection and writes its height and
/// uniform, each only if it differs.
fn update_ring(
    rings: &mut RingParts<'_, '_>,
    ring_materials: &mut Assets<SelectionRingMaterial>,
    child: Entity,
    inputs: &IndicatorInputs,
    (selection_vis, target_y): (Visibility, f32),
) {
    let Ok((material, mut visibility, mut transform)) = rings.get_mut(child) else {
        return;
    };
    set_if_neq(&mut visibility, selection_vis);
    if (transform.translation.y - target_y).abs() > 1e-6 {
        transform.translation.y = target_y;
    }
    if let Some(worn) = ring_materials.get(&material.0) {
        let uniform = SelectionRingUniformGpu {
            is_selected: u32::from(inputs.bar.is_some()),
            team_color: inputs.style.linear,
            on_tile: inputs.on_tile,
            ..worn.uniform
        };
        write_ring(ring_materials, &material.0, uniform);
    }
}

/// Updates, for every bubble that is not parked, the selection reticle ([`update_ring`]), the
/// overhead bar ([`update_overhead_bar`]), the tether's team colour, and the air shadow's and
/// tether's pose ([`follow_air_pose`]), when what they are derived from moved.
// PERFORMANCE RATIONALE:
// Why: It runs in every picture for every bubble, whose indicators are eight entities, and most
// pictures change none of them. Looking them up to compare them took 0.5 million instructions a
// picture with 300 to 400 bodies.
// What: The bubble keeps what its indicators were last written from ([`IndicatorsWritten`]), and
// they are looked up only when that moved. No collection, handle or asset is touched before.
// Trade-off: Whoever else writes the indicators must clear it; [`IndicatorWriter`] does.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn update_indicators_system(
    mut owners: crate::player_presentation::PresentationContext<'_>,
    mut exit: EventWriter<'_, AppExit>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    mut tether_query: Query<
        '_,
        '_,
        &mut MeshMaterial3d<StandardMaterial>,
        (With<AirTetherMarker>, Without<OverheadHpBarMarker>),
    >,
    lab_state: Option<Res<'_, LabState>>,
    look: Option<Res<'_, BubbleLook>>,
    raised_looks: Option<Res<'_, RaisedLooks>>,
    assets: Res<'_, IndicatorAssets>,
    mut bubbles: Query<
        '_,
        '_,
        (&BubbleInstance, &Children, &mut IndicatorsWritten),
        Without<ParkedBattleBubble>,
    >,
    mut ring_materials: ResMut<'_, Assets<SelectionRingMaterial>>,
    mut rings: RingParts<'_, '_>,
    mut bars: OverheadBarParts<'_, '_>,
    mut air: AirParts<'_, '_>,
) {
    let opt_brackets = lab_state.as_ref().is_none_or(|s| s.opt_selection_brackets);
    let looks = raised_looks.as_deref();
    let still = look.is_some_and(|look| *look != BubbleLook::Video);

    for (BubbleInstance(instance), children, mut written) in &mut bubbles {
        let style = match owners.palette.resolve(instance.owner) {
            Ok(style) => style,
            Err(error) => {
                owners.reject(error, &mut exit);
                return;
            }
        };
        let is_selected = instance.selected && opt_brackets;
        let is_dome = matches!(instance.shape, ShapeKind::BuildingDome { .. });
        let inputs = IndicatorInputs {
            style,
            radius: instance.radius,
            height: instance.world_pos[2] - instance.ground_z,
            is_dome,
            raised: looks.is_some_and(|looks| looks.is_raised(instance.unit_type)),
            bar: is_selected.then_some((instance.hp_ratio, instance.shield_ratio)),
            on_tile: u32::from(is_selected && still && is_dome),
        };
        if written.0 == Some(inputs) {
            continue;
        }
        written.0 = Some(inputs);
        let selection_vis = if is_selected {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let ring = (selection_vis, ring_y_offset(instance, looks));
        for &child in children {
            if let Ok(mut worn) = tether_query.get_mut(child) {
                wear_team_colour(&mut materials, &mut worn, style.color());
            }
            update_ring(&mut rings, &mut ring_materials, child, &inputs, ring);
            update_overhead_bar(&mut bars, &assets, instance, child, selection_vis);
        }
        follow_air_pose(instance, looks, children, &mut air);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::enums::{AnimState, SilhouetteClass, WeaponVisualKind};
    use sim_types::{EntityId, FootprintShape, PlayerId, UnitTypeId};

    /// Height of the tether line mesh (`Cylinder::new(0.02, 1.0)`), in its local units.
    const TETHER_MESH_HEIGHT: f32 = 1.0;

    /// Agreement of composed world heights, world units: a few `f32` roundings of values below 16.
    const HEIGHT_TOLERANCE: f32 = 1e-5;

    /// A record of shape `shape`, drawn radius `radius`, `height` above ground `ground_z`.
    fn record(shape: ShapeKind, radius: f32, height: f32, ground_z: f32) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(1),
            shape,
            silhouette: SilhouetteClass::LightProngs,
            unit_type: UnitTypeId(1),
            owner: PlayerId(0),
            world_pos: [3.0, 4.0, ground_z + height],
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

    /// The bubble's transform as the live synchroniser writes it (`LiveBubbleFrame::new`,
    /// `update_live_instance`): a sphere's centre one radius above its altitude, a dome's at it.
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

    fn style() -> crate::player_presentation::PlayerStyle {
        crate::player_presentation::PlayerStyle {
            srgb: [1.0, 1.0, 1.0],
            linear: Vec4::ONE,
            ui: bevy_egui::egui::Color32::WHITE,
        }
    }

    /// U-1 (plan `2026-11-30-terrain-and-air-indicators` §5.3): composed with the bubble's
    /// transform, the shadow lies `SHADOW_LIFT` above the record's ground for every radius,
    /// height, shape and ground, the tether runs from the bubble's centre to the shadow, the air
    /// indicators show exactly when airborne, and no scale is zero.
    #[test]
    fn the_air_shadow_lies_on_the_ground_for_every_radius() {
        let shapes = [
            ShapeKind::UnitSphere,
            ShapeKind::BuildingDome {
                footprint_w: 2,
                footprint_h: 2,
                shape: FootprintShape::full(2, 2),
            },
        ];
        let mut failures = Vec::new();
        for shape in shapes {
            for radius in [0.15, 0.25, 0.4, 1.25] {
                for height in [0.0, 0.4, 0.6, 2.5, 5.0] {
                    for ground_z in [0.0, 3.0, 6.0] {
                        let instance = record(shape, radius, height, ground_z);
                        let parent = parent_of(&instance);
                        let pose = IndicatorPose::of(&instance, style(), None);
                        let shadow = parent.mul_transform(pose.shadow);
                        let tether = parent.mul_transform(pose.tether);
                        let half = 0.5 * TETHER_MESH_HEIGHT * tether.scale.y;
                        let (top, bottom) =
                            (tether.translation.y + half, tether.translation.y - half);
                        let ground = ground_z + SHADOW_LIFT;
                        let case = format!("{shape:?} r {radius} h {height} ground {ground_z}");
                        if (shadow.translation.y - ground).abs() > HEIGHT_TOLERANCE {
                            failures.push(format!(
                                "{case}: shadow at {}, ground + lift {ground}",
                                shadow.translation.y
                            ));
                        }
                        if (top - parent.translation.y).abs() > HEIGHT_TOLERANCE
                            || (bottom - shadow.translation.y).abs() > HEIGHT_TOLERANCE
                        {
                            failures.push(format!(
                                "{case}: tether {bottom}..{top}, centre {}, shadow {}",
                                parent.translation.y, shadow.translation.y
                            ));
                        }
                        let shadow_shown = pose.shadow_visibility != Visibility::Hidden;
                        let tether_shown = pose.tether_visibility != Visibility::Hidden;
                        if shadow_shown != (height > AIRBORNE_HEIGHT)
                            || tether_shown != (height > AIRBORNE_HEIGHT)
                        {
                            failures.push(format!(
                                "{case}: air indicators shadow={shadow_shown}, tether={tether_shown}"
                            ));
                        }
                        for scale in [pose.shadow.scale, pose.tether.scale] {
                            if scale.cmpeq(Vec3::ZERO).any() {
                                failures.push(format!("{case}: zero scale {scale}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} air pose failures, e.g.:\n{}",
            failures.len(),
            failures
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn u8_raised_indicator_pose_puts_ring_and_shadow_on_ground_hides_tether_and_keeps_bar() {
        use crate::raised::RaisedLook;
        use sim_core::catalog::{MuzzleLook, PillarLook, RaisedBody};
        use sim_types::SimScalar;

        let raised_type = UnitTypeId(28);
        let non_raised_type = UnitTypeId(1);
        let body = RaisedBody {
            hover_height: SimScalar::from_num(3.0),
            glide_radius: SimScalar::from_num(1.6),
            pillar: PillarLook {
                top_radius: SimScalar::from_num(1.0),
                foot_radius: SimScalar::from_num(0.85),
                spread: SimScalar::from_num(1.45),
                flow_speed: SimScalar::from_num(1.8),
                density: SimScalar::from_num(1.2),
                noise_scale: SimScalar::from_num(3.7),
                lean_seconds: SimScalar::from_num(0.35),
                lean_limit: SimScalar::from_num(0.8),
                ripple_speed: SimScalar::from_num(7.5),
            },
            muzzle: MuzzleLook {
                drop: SimScalar::from_num(0.8),
                reach: SimScalar::from_num(0.35),
            },
        };
        let looks = RaisedLooks::from_entries([(raised_type, RaisedLook::from_body(body, 1.0))]);

        // Raised record on a cliff transition where body_ground differs from ground_z.
        let mut raised = record(ShapeKind::UnitSphere, 1.0, 0.3, 3.0);
        raised.unit_type = raised_type;
        raised.world_pos[2] = 3.5; // e.g. body_ground 1.5 + hover 3.0 - radius 1.0
        raised.selected = true;
        let parent = parent_of(&raised);
        let pose = IndicatorPose::of(&raised, style(), Some(&looks));

        let ring_world = parent.mul_transform(pose.ring);
        let shadow_world = parent.mul_transform(pose.shadow);
        let bar_world = parent.mul_transform(pose.bar_root);
        let expected_ground = raised.ground_z + SHADOW_LIFT;
        assert!(
            (ring_world.translation.y - expected_ground).abs() < HEIGHT_TOLERANCE,
            "ring world y {} != {expected_ground}",
            ring_world.translation.y
        );
        assert!(
            (shadow_world.translation.y - expected_ground).abs() < HEIGHT_TOLERANCE,
            "shadow world y {} != {expected_ground}",
            shadow_world.translation.y
        );
        assert_eq!(pose.shadow_visibility, Visibility::Inherited);
        assert_eq!(pose.tether_visibility, Visibility::Hidden);
        assert!(
            (bar_world.translation.y - (parent.translation.y + BAR_HEIGHT * raised.radius)).abs()
                < HEIGHT_TOLERANCE
        );

        // Non-raised pose is bit-identical with or without RaisedLooks.
        for height in [0.0, 2.5] {
            let mut normal = record(ShapeKind::UnitSphere, 0.5, height, 1.5);
            normal.unit_type = non_raised_type;
            normal.selected = true;
            assert_eq!(
                IndicatorPose::of(&normal, style(), Some(&looks)),
                IndicatorPose::of(&normal, style(), None)
            );
        }
    }
}
