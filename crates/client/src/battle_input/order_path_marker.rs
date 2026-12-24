//! The queued order paths of selected units, drawn on the ground (plan
//! `2026-12-02-small-fixes-round` N-4, B-249).
//!
//! # Responsibility
//! Owns a pool of order-path reticles and lines, as [`super::rally_marker`] does for rallies. For
//! each group of selected units of the local player that go the same way
//! ([`super::order_path_bundles`]), every place of the queued orders that the view publishes has
//! a reticle, and a thin, translucent ground line runs from the group's middle to the first place
//! and from each place to the next, so an army's orders do not hide its fight (Q0289). A leg takes the colour of the order it leads
//! into: green for a move and for any order without its own colour, red for an attack-move or an
//! attack (5.0.14 `core` `AbilData`: `CAbilMove` `OrderArray` 0, :534–539; `CAbilAttack`,
//! :121–126; the `CAbil` default, :25–30). Every other pooled pair is hidden.
//!
//! # How it fits
//! Reads the published [`PlayerView::order_paths`](sim_types::PlayerView::order_paths) of the HUD
//! model, which the simulation writes every tick (an order on a unit follows that unit, one on an
//! enemy is published only while the viewer is shown it, and a target a unit found by itself is
//! never published), the selection, the presented bubbles
//! for the unit's own position, and the world's map for the ground's altitude. It runs in
//! `BattleSet::Present`, after the HUD model was refreshed for the frame, and writes nothing but
//! the pool's transforms, visibility and material handles.
//!
//! # Invariants
//! - The pool grows to the most places ever shown at once and never shrinks, so a steady state
//!   spawns nothing and allocates nothing; unused pairs are hidden.
//! - A pair is shown only for a place of a selected unit of the viewer that the view lists; the
//!   view never lists another player's units.
//! - Simulation values become `f32` only here, on the way to the screen (charter §3.2).

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use sim_types::{BubbleRenderInstance, EntityId, OrderPathKind, SimScalar, SimVec2};

use super::order_path_bundles::OrderPathBundles;
use super::rally_marker::ground_line;
use crate::battle_hud::model::HudModel;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_selection::BattleSelection;
use crate::indicators::{IndicatorAssets, SelectionRingMaterial, SelectionRingUniformGpu};

/// sRGB of a move's leg and of any order without its own colour: 5.0.14's `CAbilMove` and
/// `CAbil` default `OrderArray` colour, `255,0,255,0` (ARGB).
pub const MOVE_PATH_SRGB: [u8; 3] = [0, 255, 0];

/// sRGB of an attack-move's or an attack's leg: 5.0.14's `CAbilAttack` `OrderArray` colour,
/// `255,255,0,0` (ARGB).
pub const ATTACK_PATH_SRGB: [u8; 3] = [255, 0, 0];

/// Width of an order-path line in world units: about half of 5.0.14's
/// `DefaultPathLineWidth index="World"` 0.15 (`core` `GameUIData`:539), so that shots and spells
/// stay visible under it (Q0289).
const LINE_WIDTH: f32 = 0.08;

/// Opacity of an order-path line, 0 to 1 (Q0289).
const LINE_ALPHA: f32 = 0.6;

/// Width of an order-path reticle in world units, as the rally reticle's.
const RETICLE_SIZE: f32 = 1.6;

/// Height above the ground in world units, which keeps both quads out of the terrain surface.
const GROUND_CLEARANCE: f32 = 0.07;

/// Reticle pulse speed, in radians per second.
const RETICLE_PULSE_SPEED: f32 = 4.0;

/// Which half of a pooled pair an entity is.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub enum OrderPathMarker {
    /// The reticle at an order's place, pool index.
    Reticle(usize),
    /// The line into an order's place, from the unit or the place before it, pool index.
    Line(usize),
}

/// The pool's materials, one pair per tint, and its size.
#[derive(Resource, Debug)]
pub struct OrderPathMarkerAssets {
    /// Reticle materials: the move tint's, then the attack tint's.
    reticle_materials: [Handle<SelectionRingMaterial>; 2],
    /// Line materials: the move tint's, then the attack tint's.
    line_materials: [Handle<StandardMaterial>; 2],
    mesh: Handle<Mesh>,
    /// Pairs spawned so far: the most places ever shown at once.
    pub pool: usize,
}

/// One order's place to draw, Bevy world space: where its line starts, the place, and its tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownPlace {
    /// The middle of the units' presented positions for their first place, else the place before.
    pub from: Vec3,
    /// The place.
    pub to: Vec3,
    /// Index into the tinted materials: 0 for a move or another order, 1 for an attack.
    pub tint: usize,
}

/// The tint index of a leg into a place of `kind`.
#[must_use]
pub const fn tint_of(kind: OrderPathKind) -> usize {
    match kind {
        OrderPathKind::Move | OrderPathKind::Other => 0,
        OrderPathKind::Attack => 1,
    }
}

/// Creates the order-path materials; the pool starts empty and grows on first use.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn setup_order_path_markers(
    mut commands: Commands<'_, '_>,
    indicators: Res<'_, IndicatorAssets>,
    mut ring_materials: ResMut<'_, Assets<SelectionRingMaterial>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
) {
    let tint = |[r, g, b]: [u8; 3]| {
        let linear = Color::srgb_u8(r, g, b).to_linear();
        Vec4::new(linear.red, linear.green, linear.blue, 1.0)
    };
    let tints = [tint(MOVE_PATH_SRGB), tint(ATTACK_PATH_SRGB)];
    let mut reticle = |tint: Vec4| {
        ring_materials.add(SelectionRingMaterial {
            uniform: SelectionRingUniformGpu {
                team_color: tint,
                radius: 1.0,
                is_selected: 1,
                pulse_speed: RETICLE_PULSE_SPEED,
                padding: 0.0,
            },
        })
    };
    let reticle_materials = [reticle(tints[0]), reticle(tints[1])];
    let mut line = |tint: Vec4| {
        let color = Color::linear_rgba(tint.x, tint.y, tint.z, LINE_ALPHA);
        materials.add(StandardMaterial {
            base_color: color,
            emissive: LinearRgba::from(color) * 1.5,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })
    };
    let line_materials = [line(tints[0]), line(tints[1])];
    commands.insert_resource(OrderPathMarkerAssets {
        reticle_materials,
        line_materials,
        mesh: indicators.selection_plane_mesh.clone(),
        pool: 0,
    });
}

/// The parts of a pooled marker the update writes: its kind, placement, visibility, and the
/// material handle of a reticle or of a line, whichever it carries.
type PooledMarker<'a> = (
    &'a OrderPathMarker,
    &'a mut Transform,
    &'a mut Visibility,
    Option<&'a mut MeshMaterial3d<SelectionRingMaterial>>,
    Option<&'a mut MeshMaterial3d<StandardMaterial>>,
);

/// Adds the published path of the selected unit `id`, from its presented position, to `bundles`
/// (the view lists the places sorted by entity and index). Nothing for a unit that is not
/// presented or not the viewer's.
fn push_path(
    model: &HudModel,
    session: &BattleSession,
    id: EntityId,
    bundles: &mut OrderPathBundles,
) {
    let bubbles = &session.frames.presented().bubbles;
    let Some(bubble) = bubble_at(bubbles, id).filter(|bubble| bubble.owner == model.view.viewer)
    else {
        return;
    };
    let paths = &model.view.order_paths;
    let first = paths.partition_point(|path| path.entity < id);
    let places = paths[first..].partition_point(|path| path.entity == id);
    let start = Vec2::new(bubble.world_pos[0], bubble.world_pos[1]);
    bundles.push(start, first, places);
}

/// Refills `shown` with the legs of the selected units' paths, one path for each bundle.
fn collect_places(
    model: &HudModel,
    session: &BattleSession,
    selected: &[EntityId],
    bundles: &mut OrderPathBundles,
    shown: &mut Vec<ShownPlace>,
) {
    let Some(world) = session.world() else {
        return;
    };
    bundles.clear();
    for &id in selected {
        push_path(model, session, id, bundles);
    }
    let ground = |at: Vec2| {
        let point = SimVec2::new(SimScalar::from_num(at.x), SimScalar::from_num(at.y));
        let altitude = world.map.terrain_altitude_at(point);
        Vec3::new(at.x, altitude + GROUND_CLEARANCE, at.y)
    };
    bundles.for_each_leg(&model.view.order_paths, |leg| {
        shown.push(ShownPlace {
            from: ground(leg.from),
            to: ground(leg.to),
            tint: tint_of(leg.kind),
        });
    });
}

/// The presented bubble of `id`, by binary search.
fn bubble_at(bubbles: &[BubbleRenderInstance], id: EntityId) -> Option<&BubbleRenderInstance> {
    bubbles
        .binary_search_by_key(&id, |bubble| bubble.entity_id)
        .ok()
        .and_then(|index| bubbles.get(index))
}

/// Places a reticle at each place of each bundle of selected own units and the chained lines to
/// them, tinted by the order's kind, and hides the rest.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_order_path_markers(
    mut commands: Commands<'_, '_>,
    session: Option<Res<'_, BattleSession>>,
    model: Option<Res<'_, HudModel>>,
    selection: Res<'_, BattleSelection>,
    assets: Option<ResMut<'_, OrderPathMarkerAssets>>,
    mut markers: Query<'_, '_, PooledMarker<'_>>,
    mut lists: Local<'_, (OrderPathBundles, Vec<ShownPlace>)>,
) {
    let Some(mut assets) = assets else {
        return;
    };
    // PERFORMANCE RATIONALE:
    // Why: This runs every frame of a battle.
    // What: Refill retained lists of the paths and of the places to show, then walk the pool
    // once.
    // Trade-off: The lists keep the capacity of the most ever shown.
    let (bundles, shown) = &mut *lists;
    shown.clear();
    if let (Some(session), Some(model)) = (session.as_deref(), model.as_deref()) {
        collect_places(model, session, selection.ids(), bundles, shown);
    }
    let wanted = shown.len();
    while assets.pool < wanted {
        let slot = assets.pool;
        commands.spawn((
            OrderPathMarker::Reticle(slot),
            Mesh3d(assets.mesh.clone()),
            MeshMaterial3d(assets.reticle_materials[0].clone()),
            Transform::default(),
            Visibility::Hidden,
        ));
        commands.spawn((
            OrderPathMarker::Line(slot),
            Mesh3d(assets.mesh.clone()),
            MeshMaterial3d(assets.line_materials[0].clone()),
            Transform::default(),
            Visibility::Hidden,
        ));
        assets.pool += 1;
    }
    for (marker, mut transform, mut visibility, reticle, line) in &mut markers {
        let (OrderPathMarker::Reticle(slot) | OrderPathMarker::Line(slot)) = *marker;
        let Some(&place) = shown.get(slot) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let placed = match *marker {
            OrderPathMarker::Reticle(_) => {
                Transform::from_translation(place.to).with_scale(Vec3::splat(RETICLE_SIZE))
            }
            OrderPathMarker::Line(_) => ground_line(place.from, place.to, LINE_WIDTH),
        };
        if let Some(mut material) = reticle {
            let wanted = &assets.reticle_materials[place.tint];
            if material.0 != *wanted {
                material.0 = wanted.clone();
            }
        }
        if let Some(mut material) = line {
            let wanted = &assets.line_materials[place.tint];
            if material.0 != *wanted {
                material.0 = wanted.clone();
            }
        }
        transform.set_if_neq(placed);
        visibility.set_if_neq(Visibility::Inherited);
    }
}

#[cfg(test)]
mod tests {
    use super::{tint_of, ATTACK_PATH_SRGB, MOVE_PATH_SRGB};
    use sim_types::OrderPathKind;

    #[test]
    fn a_leg_takes_its_orders_colour() {
        assert_eq!(tint_of(OrderPathKind::Move), 0);
        assert_eq!(
            tint_of(OrderPathKind::Other),
            0,
            "the CAbil default is green"
        );
        assert_eq!(tint_of(OrderPathKind::Attack), 1);
        assert_eq!(MOVE_PATH_SRGB, [0, 255, 0]);
        assert_eq!(ATTACK_PATH_SRGB, [255, 0, 0]);
    }
}
