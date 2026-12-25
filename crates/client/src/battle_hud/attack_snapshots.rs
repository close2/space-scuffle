//! Draws the attack snapshots the viewer keeps: still images of attackers that struck it unseen.
//!
//! # Responsibility
//! Owns [`AttackSnapshotPool`] and [`sync_attack_snapshots`], which show each entry of
//! [`BattleFog::attack_snapshots`] on a pooled bubble entity: the attacker's own flipbook, held on
//! the first layer of its idle clip, at the pose of its last strike, with the catalog's snapshot
//! look (`effects.ron` `defaults.snapshot`) written into the bubble's shell. This is `StarCraft`
//! II's damage `Visibility Snapshot` in the fog (plan `2026-11-24-attacker-snapshot` D-5); the
//! minimap draws the same list as squares (B-204, plan `2026-12-01-minimap` D-6).
//!
//! Every image is opaque, as a live bubble is, and dimmed as the fog dims the ground under it:
//! its shell carries the fog darkening of its cell (`1 - level`, from [`FogField`]), and
//! `bubble_dome.wgsl` shades it with the ground's own fog term (plan
//! `2026-12-02-fog-of-war-presentation` D-5, B-278). No bar is drawn: `StarCraft` II publishes no
//! health for a snapshot.
//!
//! The pool shows a second list the same way: [`BattleFog::remembered_structures`], the
//! structures of other players the viewer was shown and does not see now, each as it last saw it
//! (`FogVisibility Snapshot`; plan `2026-12-01-minimap` Amendment 1, D-17). Entries `0..a` are the
//! attack snapshots and `a..a + r` the remembered structures; both take the one snapshot look. A
//! structure remembered as a foundation is held on the Constructing layer of the progress it was
//! seen at, with the dome's build fill of that progress, as the live structure showed it then
//! (plan `2026-12-02-fog-of-war-presentation` D-5, B-277): a foundation seen as a foundation
//! stays a foundation, however far it builds since.
//!
//! # How it fits
//! Runs in `PreparePresentation` after [`refresh_battle_fog`](super::fog::refresh_battle_fog) and
//! [`refresh_fog_field`](crate::fog_of_war::refresh_fog_field), under `BattleProfile::Player`
//! only: the sandbox, the editor and the headless check have no
//! fog, so no pool and nothing changes for them. A pooled entity carries [`AttackSnapshotBubble`]
//! and never `LiveBattleBubble`, so picking, box selection, inspection, the selection panel, the
//! health bars, the stance and effect systems and the command path, which all query
//! `With<LiveBattleBubble>`, never meet it, and the smog excludes it by its marker. It has no
//! selection ring, no bars and no indicator children. A right-click on it finds no bubble and
//! issues the point order bare ground issues.
//!
//! # Invariants
//! - Entry `i` of the two lists, attack snapshots first, is shown on pooled entity `i`; every
//!   entity past their end is hidden on the same frame.
//! - An entity is restyled only when the `(session, image kind, entity, tick, fog level)` it
//!   shows changes, where the tick is the strike's or the last sight's and the level its cell's,
//!   so a held image modifies no material and no component.
//! - The pool grows by spawning only when a list is longer than every list before it; in steady
//!   state it spawns nothing and allocates nothing.
//! - No colour or number of the look is written here: the look is data (`effects.ron`).

use bevy::app::AppExit;
use bevy::prelude::*;
use sim_types::{AnimState, BubbleRenderInstance, EntityId, ShapeKind, Tick};

use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::fog_field::FogField;
use crate::battle_pipeline::session::BattleSession;
use crate::bubble_look::{
    still_sign, still_signs, BubbleLook, BubbleStills, OwnCast, StillInstant, StillTrack,
};
use crate::bubble_shader::{
    sync_bubble_material, sync_bubble_shell, BubbleDomeMaterial, BubbleInstance,
    BubbleSharedMeshes, BubbleUniformGpu, FlipbookRegistry, ShellUniformGpu,
};
use crate::effects::catalog::{EffectCatalog, ShellLook};
use crate::effects::stance::ShellSum;
use crate::flipbook_clock::{scene_lanes, FlipbookLanes, FlipbookLanesError, FlipbookSpan};
use crate::player_presentation::{PlayerStyle, PresentationContext, PresentationError};

/// Marker of a pooled attack-snapshot bubble: drawn, never a unit. Nothing that picks, selects
/// or orders queries it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackSnapshotBubble;

/// Which list an image comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageKind {
    /// An attack snapshot: the tick is its strike's.
    Attack,
    /// A remembered structure: the tick is its last sight's.
    Remembered,
}

/// What a pooled entity shows: the session, the image's list, its entity, its tick and the fog
/// level of its cell. A new session restarts entity IDs, so the session is part of the identity.
type Shown = (Option<SessionGeneration>, ImageKind, EntityId, Tick, u8);

/// The fog level a cell is drawn at in full sight: the field's bytes are unsigned-normalized, so
/// this byte is a level of 1, which darkens nothing.
const CLEAR_LEVEL: u8 = u8::MAX;

/// One pooled entity and the image it was last styled for.
#[derive(Debug, Clone, Copy)]
struct PoolSlot {
    /// The bubble entity.
    entity: Entity,
    /// The image it shows (or showed last, while hidden); `None` forces a restyle.
    shown: Option<Shown>,
}

/// The pooled bubble entities that draw the viewer's attack snapshots (plan
/// `2026-11-24-attacker-snapshot` D-5).
// PERFORMANCE RATIONALE:
// Why: A snapshot appears, refreshes and disappears with strikes; spawning and despawning an
// entity and a material for each would churn assets and the allocator during every fight.
// What: Entities are kept and reused by index, hidden when unused, and restyled only when the
// image they show changes.
// Trade-off: The pool holds its high-water mark of entities and materials for the session.
#[derive(Resource, Debug, Default)]
pub struct AttackSnapshotPool {
    /// Pooled entities, in list order.
    slots: Vec<PoolSlot>,
    /// The catalog's snapshot look, read when the catalog was last added or changed.
    look: Option<ShellLook>,
}

impl AttackSnapshotPool {
    /// The pooled entities, in list order: entry `i` of the fog's list is drawn on entity `i`.
    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.slots.iter().map(|slot| slot.entity)
    }

    /// Every growable buffer the pool retains, as `(name, address, capacity in elements)`, for
    /// the steady-state tests. Not part of the pool's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        std::iter::once((
            "attack_snapshots.slots",
            self.slots.as_ptr().addr(),
            self.slots.capacity(),
        ))
    }

    /// The shell the look gives a bubble of `radius` whose ground lies at height `ground`, in a
    /// cell of fog level `level` (a byte, [`CLEAR_LEVEL`] in sight): the look's lanes, and the
    /// fog darkening `1 - level / 255` that `bubble_dome.wgsl` shades the image with.
    fn shell(&self, radius: f32, ground: f32, level: u8) -> ShellUniformGpu {
        let mut sum = ShellSum::default();
        if let Some(look) = &self.look {
            sum.add_look(look, 1.0);
        }
        let mut shell = sum.uniform(radius, ground);
        shell.driven.w = 1.0 - f32::from(level) / f32::from(CLEAR_LEVEL);
        shell
    }
}

/// The action a still image of `bubble` is held on: Constructing for a foundation, else Idle.
fn held_action(bubble: &BubbleRenderInstance) -> AnimState {
    if bubble.anim_state == AnimState::Constructing {
        AnimState::Constructing
    } else {
        AnimState::Idle
    }
}

/// The lanes of a still image of `bubble` in the atlas `meta`, held for good: a foundation's
/// Constructing layer of the progress it was seen at, as the live structure showed it
/// (`flipbook_clock`'s construction lanes, B-277), and otherwise the first layer of the idle
/// clip. Layer 0 without an atlas or the slice, as a live bubble without one shows.
///
/// # Errors
/// As [`FlipbookSpan::new`].
fn still_lanes(
    meta: Option<&asset_baker::manifest::FlipbookAtlasMeta>,
    bubble: &BubbleRenderInstance,
) -> Result<FlipbookLanes, FlipbookLanesError> {
    if held_action(bubble) == AnimState::Constructing {
        return scene_lanes(
            meta,
            AnimState::Constructing,
            bubble.build_or_queue_progress,
            0,
        );
    }
    let Some(slice) = meta.and_then(|meta| meta.actions.get(&AnimState::Idle)) else {
        return Ok(FlipbookLanes::fixed(0));
    };
    let span = FlipbookSpan::new(slice.start_frame, 1, 1)?;
    Ok(FlipbookLanes::once(span, 0, true, false))
}

/// What one snapshot entry looks like on its pooled entity.
struct SnapshotFrame {
    /// Main uniform: the image's record with its still lanes.
    uniform: BubbleUniformGpu,
    /// The unit type's atlas (of the mode it was in, or its load), if loaded.
    texture: Option<Handle<Image>>,
    /// The snapshot look.
    shell: ShellUniformGpu,
    /// Bubble centre in Bevy world space: spheres rest on the ground, domes sit in it.
    translation: Vec3,
    /// Whether the image is a building dome.
    is_dome: bool,
}

impl SnapshotFrame {
    /// Resolves the atlas, uniform, shell and pose of the image `bubble`, standing in a cell of
    /// fog level `level`. Pure: touches no ECS state.
    ///
    /// # Errors
    /// [`PresentationError::Flipbook`] when the held slice cannot be held by the flipbook clock.
    fn new(
        bubble: &BubbleRenderInstance,
        registry: &FlipbookRegistry,
        style: PlayerStyle,
        pool: &AttackSnapshotPool,
        level: u8,
    ) -> Result<Self, PresentationError> {
        let stance = registry.shown_stance(bubble, held_action(bubble));
        let (meta, texture) = registry.shown_atlas(bubble.unit_type, stance);
        let lanes = still_lanes(meta, bubble).map_err(|source| PresentationError::Flipbook {
            unit_type: bubble.unit_type,
            action: held_action(bubble),
            source,
        })?;
        let is_dome = matches!(bubble.shape, ShapeKind::BuildingDome { .. });
        let lift = if is_dome { 0.0 } else { bubble.radius };
        Ok(Self {
            uniform: BubbleUniformGpu::from_instance(bubble, style, lanes)
                .with_media_alpha(meta)
                .with_content_window(registry.content_window(texture.as_ref())),
            texture,
            shell: pool.shell(bubble.radius, bubble.ground_z, level),
            translation: Vec3::new(
                bubble.world_pos[0],
                bubble.world_pos[2] + lift,
                bubble.world_pos[1],
            ),
            is_dome,
        })
    }
}

/// A pooled entity's components the pool writes.
type SnapshotQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static mut BubbleInstance,
        &'static mut Mesh3d,
        &'static MeshMaterial3d<BubbleDomeMaterial>,
        &'static mut Visibility,
    ),
    With<AttackSnapshotBubble>,
>;

/// The stores a pooled entity is spawned and restyled from.
#[derive(bevy::ecs::system::SystemParam)]
pub struct SnapshotAssets<'w> {
    registry: Res<'w, FlipbookRegistry>,
    look: Option<Res<'w, BubbleLook>>,
    stills: Option<Res<'w, BubbleStills>>,
    meshes: Res<'w, BubbleSharedMeshes>,
    materials: ResMut<'w, Assets<BubbleDomeMaterial>>,
}

impl SnapshotAssets<'_> {
    /// `frame`, the image `bubble`, in the look the player chose ([`crate::bubble_look`]): it
    /// shows what the unit is, not what it does, so it neither flashes nor blinks.
    fn in_chosen_look(&self, bubble: &BubbleRenderInstance, frame: SnapshotFrame) -> SnapshotFrame {
        let (Some(look), Some(stills)) = (self.look.as_deref(), self.stills.as_deref()) else {
            return frame;
        };
        let stance = self.registry.shown_stance(bubble, held_action(bubble));
        let (meta, _) = self.registry.shown_atlas(bubble.unit_type, stance);
        let at = StillInstant {
            turreted: false,
            signs: still_signs(bubble, None, OwnCast::default()) & still_sign::HIDDEN,
            presented: Tick(0),
            flash_gap: 1,
        };
        SnapshotFrame {
            uniform: stills.restyle(*look, frame.uniform, meta, None, StillTrack::default(), at),
            ..frame
        }
    }

    /// The shared mesh for a dome (`is_dome`) or a sphere.
    fn mesh(&self, is_dome: bool) -> &Handle<Mesh> {
        if is_dome {
            &self.meshes.dome_mesh
        } else {
            &self.meshes.sphere_mesh
        }
    }
}

/// Shows the fog's attack snapshots, then its remembered structures, on the pool, on every frame
/// on which the fog or its field was rewritten or the effect catalog changed (plan
/// `2026-11-24-attacker-snapshot` D-5, plan `2026-12-01-minimap` D-17).
///
/// Entry `i` is shown on pooled entity `i`, restyled only when its `(session, kind, entity,
/// tick, level)` differs from what the entity shows; a list longer than the pool spawns the
/// missing entities; every entity past the list's end is hidden. The level is the
/// [`FogField`]'s at the image's centre (plan `2026-12-02-fog-of-war-presentation` D-5); with no
/// level there (no field, or none built yet) the image is drawn without fog, as every cell of a
/// battle without a field is. A player style or flipbook failure is reported as the live sync
/// reports it, and nothing is substituted (charter §1.2).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn sync_attack_snapshots(
    mut owners: PresentationContext<'_>,
    mut exit_events: EventWriter<'_, AppExit>,
    mut commands: Commands<'_, '_>,
    fog: Res<'_, BattleFog>,
    field: Option<Res<'_, FogField>>,
    session: Res<'_, BattleSession>,
    catalog: Option<Res<'_, EffectCatalog>>,
    mut pool: ResMut<'_, AttackSnapshotPool>,
    mut assets: SnapshotAssets<'_>,
    mut query: SnapshotQuery<'_, '_>,
) {
    let catalog_changed = catalog.as_ref().is_some_and(DetectChanges::is_changed);
    let look_changed = assets.look.as_ref().is_some_and(DetectChanges::is_changed);
    if catalog_changed {
        pool.look = catalog.as_deref().and_then(EffectCatalog::snapshot_look);
    }
    if catalog_changed || look_changed {
        for slot in &mut pool.slots {
            slot.shown = None;
        }
    }
    let field_changed = field.as_ref().is_some_and(DetectChanges::is_changed);
    if !fog.is_changed() && !field_changed && !catalog_changed && !look_changed {
        return;
    }
    let generation = session.commands.generation();
    let attacks = fog
        .attack_snapshots()
        .iter()
        .map(|entry| (ImageKind::Attack, entry.entity, entry.struck, &entry.bubble));
    let remembered = fog.remembered_structures().iter().map(|entry| {
        (
            ImageKind::Remembered,
            entry.entity,
            entry.seen,
            &entry.bubble,
        )
    });
    let count = fog.attack_snapshots().len() + fog.remembered_structures().len();
    for (index, (kind, id, tick, bubble)) in attacks.chain(remembered).enumerate() {
        let level = field
            .as_deref()
            .and_then(|field| field.target_at(Vec2::new(bubble.world_pos[0], bubble.world_pos[1])))
            .unwrap_or(CLEAR_LEVEL);
        let wanted = (generation, kind, id, tick, level);
        let slot = pool.slots.get(index).copied();
        if let Some(slot) = slot.filter(|slot| slot.shown == Some(wanted)) {
            if let Ok((.., mut visibility)) = query.get_mut(slot.entity) {
                visibility.set_if_neq(Visibility::Inherited);
            }
            continue;
        }
        let style = match owners.palette.battle_style(bubble.owner, &session.metadata) {
            Ok(style) => style,
            Err(error) => {
                owners.reject(error, &mut exit_events);
                return;
            }
        };
        let frame = match SnapshotFrame::new(bubble, &assets.registry, style, &pool, level) {
            Ok(frame) => assets.in_chosen_look(bubble, frame),
            Err(error) => {
                owners.reject(error, &mut exit_events);
                return;
            }
        };
        if let Some(slot) = slot {
            restyle(&mut query, &mut assets, slot.entity, bubble, frame);
            pool.slots[index].shown = Some(wanted);
        } else {
            let entity = spawn(&mut commands, &mut assets, bubble, frame);
            pool.slots.push(PoolSlot {
                entity,
                shown: Some(wanted),
            });
        }
    }
    for slot in pool.slots.iter().skip(count) {
        if let Ok((.., mut visibility)) = query.get_mut(slot.entity) {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Spawns a pooled entity showing the image `bubble` as `frame`, and returns it.
fn spawn(
    commands: &mut Commands<'_, '_>,
    assets: &mut SnapshotAssets<'_>,
    bubble: &BubbleRenderInstance,
    frame: SnapshotFrame,
) -> Entity {
    let mesh = assets.mesh(frame.is_dome).clone();
    let material = assets.materials.add(BubbleDomeMaterial {
        shell: frame.shell,
        ..BubbleDomeMaterial::new(frame.uniform, frame.texture)
    });
    commands
        .spawn((
            AttackSnapshotBubble,
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform::from_translation(frame.translation).with_scale(Vec3::splat(bubble.radius)),
            Visibility::Inherited,
            BubbleInstance(bubble.clone()),
        ))
        .id()
}

/// Brings the pooled `entity` up to the image `image` as `frame`, shown; every write compares
/// first.
fn restyle(
    query: &mut SnapshotQuery<'_, '_>,
    assets: &mut SnapshotAssets<'_>,
    entity: Entity,
    image: &BubbleRenderInstance,
    frame: SnapshotFrame,
) {
    let Ok((mut transform, mut bubble, mut mesh, material, mut visibility)) = query.get_mut(entity)
    else {
        return;
    };
    sync_bubble_material(
        &mut assets.materials,
        &material.0,
        &frame.uniform,
        frame.texture,
    );
    sync_bubble_shell(&mut assets.materials, &material.0, &frame.shell);
    transform.set_if_neq(
        Transform::from_translation(frame.translation).with_scale(Vec3::splat(image.radius)),
    );
    let target = assets.mesh(frame.is_dome);
    if mesh.0 != *target {
        mesh.0.clone_from(target);
    }
    bubble.0.clone_from(image);
    visibility.set_if_neq(Visibility::Inherited);
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a failed test is a panic; each message states the invariant it relies on"
)]
mod tests {
    use super::*;
    use asset_baker::manifest::{ActionSlice, FlipbookAtlasMeta, FlipbookLayout};
    use sim_types::{PlayerId, UnitTypeId};
    use std::collections::BTreeMap;

    /// The structure type of the fixtures.
    const STRUCTURE: UnitTypeId = UnitTypeId(3);
    /// First layer of the fixture atlas's Idle slice.
    const IDLE_START: u32 = 0;
    /// First layer of the fixture atlas's Constructing slice.
    const CONSTRUCTING_START: u32 = 30;
    /// Layers in each slice of the fixture atlas.
    const SLICE_FRAMES: u32 = 10;

    /// An atlas laid out as the shipped structure manifests: Idle 0..10 looping, Constructing
    /// 30..40 held.
    fn atlas() -> FlipbookAtlasMeta {
        let slice = |start_frame, looping, hold_last_frame| ActionSlice {
            start_frame,
            frame_count: SLICE_FRAMES,
            looping,
            hold_last_frame,
            duration_ms: None,
        };
        FlipbookAtlasMeta {
            name: "fixture-structure".to_owned(),
            frame_width: 8,
            frame_height: 8,
            fps: 15,
            total_frames: 40,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::from([
                (AnimState::Idle, slice(IDLE_START, true, false)),
                (
                    AnimState::Constructing,
                    slice(CONSTRUCTING_START, false, true),
                ),
            ]),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            alpha: asset_baker::manifest::AtlasAlpha::Opaque,
        }
    }

    fn registry() -> FlipbookRegistry {
        let mut registry = FlipbookRegistry::default();
        registry.manifests_by_id.insert(STRUCTURE, atlas());
        registry
    }

    fn style() -> PlayerStyle {
        PlayerStyle {
            srgb: [1.0, 0.0, 0.0],
            linear: Vec4::new(1.0, 0.0, 0.0, 1.0),
            ui: bevy_egui::egui::Color32::RED,
        }
    }

    /// A remembered structure's image in `anim_state` with the seen `progress`.
    fn structure(anim_state: AnimState, progress: Option<f32>) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(11),
            shape: ShapeKind::BuildingDome {
                footprint_w: 5,
                footprint_h: 5,
                shape: sim_types::FootprintShape::Box {
                    half_width_q: 10,
                    half_height_q: 10,
                    chamfer_q: 0,
                },
            },
            silhouette: sim_types::SilhouetteClass::LightProngs,
            unit_type: STRUCTURE,
            owner: PlayerId(1),
            world_pos: [10.5, 12.5, 0.0],
            ground_z: 0.0,
            radius: 2.5,
            velocity: [0.0; 2],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: sim_types::WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state,
            attack_swing: None,
            hp_ratio: 0.3,
            shield_ratio: 0.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: progress,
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

    fn frame_of(bubble: &BubbleRenderInstance, level: u8) -> SnapshotFrame {
        SnapshotFrame::new(
            bubble,
            &registry(),
            style(),
            &AttackSnapshotPool::default(),
            level,
        )
        .expect("invariant: the fixture's slices are playable")
    }

    /// F-5 (plan `2026-12-02-fog-of-war-presentation` WP2, B-277): a foundation seen at 30 %
    /// is held on the Constructing layer of 30 %, as the live structure showed it; a finished
    /// structure is held on the first layer of its Idle clip.
    #[test]
    fn a_remembered_foundation_holds_the_constructing_layer_of_its_seen_progress() {
        let foundation = frame_of(&structure(AnimState::Constructing, Some(0.3)), CLEAR_LEVEL);
        assert_eq!(
            foundation.uniform.flipbook_lanes(),
            FlipbookLanes::fixed(CONSTRUCTING_START + 3),
            "the Constructing layer of 0.3"
        );
        assert_eq!(
            foundation.uniform.anim_state,
            AnimState::Constructing as u32
        );
        assert!((foundation.uniform.build_progress - 0.3).abs() < 1e-6);
        let finished = frame_of(&structure(AnimState::Idle, None), CLEAR_LEVEL);
        let lanes = finished.uniform.flipbook_lanes();
        assert_eq!(lanes.base, IDLE_START, "Idle layer 0");
        assert_eq!(lanes.count, 1, "held on one layer");
        assert!((finished.uniform.build_progress - 1.0).abs() < 1e-6);
    }

    /// D-5 (B-278): the shell carries the fog darkening of the image's cell, `1 - level`, and
    /// none in sight.
    #[test]
    fn the_shell_carries_the_fog_darkening_of_the_images_cell() {
        let image = structure(AnimState::Idle, None);
        let fogged = frame_of(&image, 77);
        assert!((fogged.shell.driven.w - (1.0 - 77.0 / 255.0)).abs() < 1e-6);
        let black = frame_of(&image, 0);
        assert!((black.shell.driven.w - 1.0).abs() < 1e-6);
        let clear = frame_of(&image, CLEAR_LEVEL);
        assert!(clear.shell.driven.w.abs() < 1e-6, "in sight: no darkening");
    }

    /// A foundation's atlas without a Constructing slice holds layer 0, as the live structure
    /// shows it.
    #[test]
    fn a_foundation_without_a_constructing_slice_holds_layer_zero() {
        let mut registry = FlipbookRegistry::default();
        let mut meta = atlas();
        meta.actions.remove(&AnimState::Constructing);
        registry.manifests_by_id.insert(STRUCTURE, meta);
        let frame = SnapshotFrame::new(
            &structure(AnimState::Constructing, Some(0.6)),
            &registry,
            style(),
            &AttackSnapshotPool::default(),
            CLEAR_LEVEL,
        )
        .expect("invariant: the fixture's slices are playable");
        assert_eq!(frame.uniform.flipbook_lanes(), FlipbookLanes::fixed(0));
    }
}
