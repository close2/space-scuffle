//! The zone rings: the circle a zoned mode holds, and the circle a zone switch would place under
//! the cursor (plan `2026-12-08-liberator-defender-viking-landing` §10, C-2, C-4).
//!
//! # Responsibility
//! Owns [`ZoneRingPool`] and [`update_zone_rings`]. Every shown unit whose bubble carries a
//! `mode_zone` (5.0.14's Defender Mode circle, drawn for every player in play) gets one ring of
//! its zone's radius on the ground at that point, and while [`CommandMode::ZoneAtPoint`] is
//! armed one more ring of the armed mode's radius follows the cursor. A ring is a UI decal on the
//! ground, as the power-field rings are, and is drawn with their mesh ([`mesh_ring`]).
//!
//! # How it fits
//! Reads the presented [`RenderSnapshot`](sim_types::RenderSnapshot) bubbles of the session, so a
//! circle appears with the zone the simulation set and goes with it; which bubbles the viewer is
//! shown is [`presence_of`]'s rule. The radius is the catalog's zone of the bubble's stance (the
//! mode it is in, or the one it is entering).
//!
//! # Invariants
//! - Nothing here decides anything: a ring is sight only; the zone is the simulation's.
//! - A ring is meshed only when what is shown changes, so a frame on which it does not allocates
//!   nothing and touches no asset; ring entities are pooled as the power rings are.
//! - Nothing here names a unit or a mode: every rule reads the zone data.

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::mesh::PrimitiveTopology;
use bevy::render::render_asset::RenderAssetUsages;
use sim_core::UnitCatalog;
use sim_map::SimMap;
use sim_types::{BubbleRenderInstance, EntityId, SimScalar, SimVec2};

use super::power_rings::{mesh_ring, ShownRing};
use crate::battle_input::command_mode::CommandMode;
use crate::battle_input::BattleView;
use crate::battle_pipeline::fog::{presence_of, BattleFog};
use crate::battle_pipeline::session::BattleSession;

/// Linear RGBA of a held zone's ring.
const ZONE_COLOR: Color = Color::srgba(1.0, 0.55, 0.2, 0.6);

/// The source a cursor ring is filed under, above every entity id a world hands out.
const CURSOR_SOURCE: EntityId = EntityId(u32::MAX);

/// The zone radius of `bubble`'s stance, world units: the zone of the mode it is in or, while it
/// switches, of the mode it is switching to; `None` without one.
#[must_use]
pub fn zone_radius(catalog: &UnitCatalog, bubble: &BubbleRenderInstance) -> Option<f32> {
    let archetype = catalog.get(bubble.unit_type).ok()?;
    let index = bubble
        .stance
        .transition
        .map_or(bubble.stance.mode, |transition| transition.entering)?;
    let zone = archetype.modes.get(usize::from(index))?.zone.as_ref()?;
    Some(zone.radius.to_f32())
}

/// Fills `out` with one ring per bubble of `bubbles` shown under `fog` that carries a zone point,
/// in bubble order, each of its stance's zone radius ([`zone_radius`]).
pub fn held_zone_rings(
    bubbles: &[BubbleRenderInstance],
    catalog: &UnitCatalog,
    fog: Option<&BattleFog>,
    out: &mut Vec<ShownRing>,
) {
    out.clear();
    for bubble in bubbles {
        let Some(centre) = bubble.mode_zone else {
            continue;
        };
        if !presence_of(fog, bubble).draws_bubble() {
            continue;
        }
        if let Some(radius) = zone_radius(catalog, bubble) {
            out.push(ShownRing {
                source: bubble.entity_id,
                level: 1,
                centre,
                radius,
            });
        }
    }
}

/// The presentation altitude of the map at Bevy world point `(x, z)`.
fn ground_at(map: &SimMap, x: f32, z: f32) -> f32 {
    map.terrain_altitude_at(SimVec2::new(
        SimScalar::from_f32_lossy(x),
        SimScalar::from_f32_lossy(z),
    ))
}

/// Marks a pooled zone ring entity.
#[derive(Component, Debug)]
#[require(NotShadowCaster)]
pub struct ZoneRing;

/// The pooled zone rings and what they show.
#[derive(Resource, Debug, Default)]
pub struct ZoneRingPool {
    /// Pooled ring entities, each with its own mesh, in the order they were spawned.
    rings: Vec<(Entity, Handle<Mesh>)>,
    /// What is shown: the first `shown.len()` pooled rings, in this order.
    shown: Vec<ShownRing>,
    /// Scratch for the rings wanted this frame.
    wanted: Vec<ShownRing>,
    /// The ring material, made on first use.
    material: Option<Handle<StandardMaterial>>,
    /// How many times a ring was meshed, the evidence that an unchanged frame meshes nothing.
    meshed: u64,
}

impl ZoneRingPool {
    /// The rings on show now, in pool order.
    #[must_use]
    pub fn shown(&self) -> &[ShownRing] {
        &self.shown
    }

    /// How many times a ring was meshed since the pool was made.
    #[must_use]
    pub const fn meshed(&self) -> u64 {
        self.meshed
    }
}

/// Shows the held zones of the presented snapshot and the cursor's zone while a zone switch is
/// armed, as rings on the ground.
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes system parameters by value, one per resource the system touches"
)]
pub fn update_zone_rings(
    view: BattleView<'_, '_>,
    mode: Res<'_, CommandMode>,
    session: Res<'_, BattleSession>,
    fog: Option<Res<'_, BattleFog>>,
    mut pool: ResMut<'_, ZoneRingPool>,
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    mut rings: Query<'_, '_, &mut Visibility, With<ZoneRing>>,
) {
    let pool = &mut *pool;
    let world = session.world();
    match world.filter(|_| session.is_ready()) {
        Some(world) => {
            let bubbles = &session.frames.presented().bubbles;
            held_zone_rings(bubbles, &world.catalog, fog.as_deref(), &mut pool.wanted);
            let cursor = mode.zone_key().and_then(|key| key.mode(world)).zip(
                view.cursor_in_viewport()
                    .and_then(|cursor| view.ray(cursor))
                    .and_then(|ray| view.ground_point(ray)),
            );
            if let Some(((_, zone), ground)) = cursor {
                pool.wanted.push(ShownRing {
                    source: CURSOR_SOURCE,
                    level: 1,
                    centre: [ground.x, ground.z],
                    radius: zone.radius.to_f32(),
                });
            }
        }
        None => pool.wanted.clear(),
    }
    if pool.wanted == pool.shown {
        return;
    }
    let material = pool
        .material
        .get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: ZONE_COLOR,
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                cull_mode: None,
                ..default()
            })
        })
        .clone();
    for (index, ring) in pool.wanted.iter().enumerate() {
        if index == pool.rings.len() {
            let mesh = meshes.add(Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            ));
            let entity = commands
                .spawn((
                    ZoneRing,
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::default(),
                    Visibility::Inherited,
                ))
                .id();
            pool.rings.push((entity, mesh));
        }
        let (entity, mesh) = &pool.rings[index];
        if pool.shown.get(index) != Some(ring) {
            if let (Some(mesh), Some(world)) = (meshes.get_mut(mesh), world) {
                mesh_ring(ring, |x, z| ground_at(&world.map, x, z), mesh);
                pool.meshed += 1;
            }
        }
        if let Ok(mut visibility) = rings.get_mut(*entity) {
            *visibility = Visibility::Inherited;
        }
    }
    for (entity, _) in pool.rings.iter().skip(pool.wanted.len()) {
        if let Ok(mut visibility) = rings.get_mut(*entity) {
            *visibility = Visibility::Hidden;
        }
    }
    std::mem::swap(&mut pool.shown, &mut pool.wanted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::{ModeTransitionView, StanceView};

    /// The shipped catalog's first archetype with a zoned mode: its id, the mode's index and
    /// radius.
    fn zoned(catalog: &UnitCatalog) -> Option<(sim_types::UnitTypeId, u8, f32)> {
        catalog.archetypes().find_map(|archetype| {
            let (index, mode) = archetype
                .modes
                .iter()
                .enumerate()
                .find(|(_, mode)| mode.zone.is_some())?;
            let radius = mode.zone.as_ref()?.radius.to_f32();
            Some((archetype.unit_type_id, u8::try_from(index).ok()?, radius))
        })
    }

    fn bubble(
        id: u32,
        unit_type: sim_types::UnitTypeId,
        stance: StanceView,
        zone: Option<[f32; 2]>,
    ) -> BubbleRenderInstance {
        use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
        BubbleRenderInstance {
            entity_id: EntityId(id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type,
            owner: sim_types::PlayerId(0),
            world_pos: [0.0, 0.0, 0.5],
            ground_z: 0.0,
            radius: 0.5,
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
            stance,
            status: sim_types::StatusFlags::default(),
            construction_hp_ratio: None,
            raises_itself: false,
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: zone,
            cliff_jump: None,
            carried: None,
        }
    }

    /// C-4: a ring is drawn at `mode_zone` for every shown unit that has one, of its stance's
    /// zone radius (in the mode, or entering it), and none for a unit without one.
    #[test]
    fn a_ring_is_drawn_at_every_held_zone() -> Result<(), Box<dyn std::error::Error>> {
        let catalogs = sim_fixtures::shipped_catalogs();
        let (kind, index, radius) = zoned(&catalogs.units).ok_or("a zoned mode")?;
        let settled = StanceView {
            mode: Some(index),
            transition: None,
        };
        let entering = StanceView {
            mode: None,
            transition: Some(ModeTransitionView {
                entering: Some(index),
                remaining_ticks: 10,
                nominal_ticks: 73,
            }),
        };
        let bubbles = [
            bubble(1, kind, settled, Some([10.0, 12.0])),
            bubble(2, kind, entering, Some([20.0, 22.0])),
            bubble(3, kind, StanceView::default(), None),
        ];
        let mut out = Vec::new();
        held_zone_rings(&bubbles, &catalogs.units, None, &mut out);
        assert_eq!(
            out,
            [
                ShownRing {
                    source: EntityId(1),
                    level: 1,
                    centre: [10.0, 12.0],
                    radius,
                },
                ShownRing {
                    source: EntityId(2),
                    level: 1,
                    centre: [20.0, 22.0],
                    radius,
                },
            ]
        );
        // The ring goes with the zone.
        held_zone_rings(&bubbles[2..], &catalogs.units, None, &mut out);
        assert_eq!(out, []);
        Ok(())
    }
}
