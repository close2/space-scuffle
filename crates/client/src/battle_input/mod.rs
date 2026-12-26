//! Turns mouse and keyboard input into battle selection and orders.
//!
//! # Responsibility
//! Owns the player's hands on a live battle: left click and box drag change
//! [`BattleSelection`], right click and the order keys go through
//! [`BattleCommandQueue`](crate::battle_pipeline::commands::BattleCommandQueue), control group
//! keys store and recall selections, and a double or Ctrl click and the army key select many at
//! once ([`army_select`]). What a right click means is decided member by member by
//! [`smart_plan()`], and while a [`CommandMode`] is armed, the left button belongs to it. Keys
//! come from [`crate::input_bindings`].
//!
//! Where a press aims is kept apart from what order follows (plan `2026-12-01-minimap` D-7): a
//! press first becomes a [`PointerAim`] (the unit, the resource node and the ground it found),
//! built along a world ray by [`BattleView::aim_along`] or on the minimap by
//! [`crate::minimap::pick::aim_at`], and the order functions take only that aim. So the world and
//! the minimap ([`minimap_orders`]) share one order path with no second copy.
//!
//! # How it fits
//! These systems run in [`BattleSet::CollectIntent`], after UI ownership is sampled and before the
//! tick driver, so an order is executed on the frame it was issued. Selection is applied to the
//! bubbles later, by [`sync_live_battle_system`](crate::sync_live_battle_system).
//!
//! # Invariants
//! - Pointer and keyboard input act only when [`InputOwnership`] grants them to the world.
//! - Only units the player can see are picked: Bevy-visible, not behind terrain, pickable under
//!   the battle's fog ([`presence_of`]: never an undetected cloaked or burrowed enemy, plan
//!   `2026-11-09-effect-visualization` D-5), and for a unit of another player, one the simulation
//!   says that player can target.
//! - Orders go only to the local player's units; a foreign unit can be looked at, never ordered.
//! - Once the match is over no gesture orders anything or reports a refusal, and left click still
//!   selects, so the player can look around.
//! - Picking costs O(N) per click and box selection O(N) per release. Nothing here scans bubbles
//!   or resource nodes on a frame without a click or release, and such frames allocate nothing.

pub mod army_select;
pub mod command_mode;
pub mod context_order;
pub mod gesture;
pub mod minimap_orders;
pub mod order_marker;
pub mod order_path_bundles;
pub mod order_path_marker;
pub mod rally_marker;
pub mod right_presses;
pub mod warp_in;

use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::{egui, EguiContexts};
use sim_core::SimWorld;
use sim_types::enums::ShapeKind;
use sim_types::{BubbleRenderInstance, EntityId, PlayerId, ResourceNodeId, SimVec2, UnitOrder};

use crate::battle_hud::model::HudModel;
use crate::battle_pipeline::commands::{
    any_recipient, no_target_for, CastOrder, ModeDirection, SubmissionError,
};
use crate::battle_pipeline::fog::{presence_of, BattleFog};
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
use crate::battle_presentation::BattlePresentation;
use crate::battle_selection::BattleSelection;
use crate::bubble_shader::BubbleInstance;
use crate::camera::RtsCamera;
use crate::input_bindings::{
    any_pressed, ARMY_KEY, CANCEL_KEY, CONTROL_GROUP_KEYS, CONTROL_MODIFIERS, HOLD_POSITION_KEY,
    SHIFT_MODIFIERS, STOP_KEY,
};
use crate::input_policy::{world_to_window, InputOwnership, ViewportCoordinates};
use crate::lab_ui::{LabState, LabTab};
use crate::raised::RaisedLooks;
use crate::runtime_battle::MapPresentation;
use crate::scene_controller::LiveBattleBubble;
use crate::selection::ray_sphere_intersect;
use crate::terrain::{pick_terrain, TerrainState};

use army_select::{archetype_of, is_larva, Clicks};
use command_mode::{orders_open, CommandMode, ShiftKept};
use context_order::{is_passed_over, rally_target, resolve_target, smart_plan, PointerTarget};
use gesture::{GestureOutcome, SelectionGesture};
use order_marker::{OrderMarkerKind, OrderMarkers};
use right_presses::RightPresses;

/// Extra pick radius in world units, so small units stay clickable from a zoomed-out camera.
const PICK_RADIUS_PADDING: f32 = 0.15;

/// Pick radius of a resource billboard in world units, about its authored half diagonal.
const NODE_PICK_RADIUS: f32 = 1.0;

/// How far in front of a resource node, in world units, terrain must be to count as hiding it.
const TERRAIN_OCCLUSION_MARGIN: f32 = 0.05;

/// Fill of the box drawn during a drag.
const BOX_FILL: egui::Color32 = egui::Color32::from_rgba_premultiplied(12, 40, 18, 48);

/// Outline of the box drawn during a drag.
const BOX_STROKE: egui::Color32 = egui::Color32::from_rgb(90, 240, 130);

/// Registers selection, order and marker systems on the game client.
pub struct BattleInputPlugin;

impl Plugin for BattleInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BattleSelection>()
            .init_resource::<SelectionGesture>()
            .init_resource::<CommandMode>()
            .init_resource::<ShiftKept>()
            .init_resource::<warp_in::LastWarpIn>()
            .add_systems(
                Startup,
                (
                    order_marker::setup_order_markers,
                    rally_marker::setup_rally_markers,
                    order_path_marker::setup_order_path_markers,
                )
                    .after(crate::setup_indicator_assets_system),
            )
            .add_systems(
                Update,
                (
                    command_mode::release_shift_kept_mode
                        .before(crate::battle_hud::panels::battle_hud_system)
                        .before(collect_pointer_intent)
                        .in_set(BattleSet::CollectIntent),
                    warp_in::rearm_refused_warp_in
                        .before(crate::battle_hud::panels::battle_hud_system)
                        .before(collect_pointer_intent)
                        .in_set(BattleSet::CollectIntent),
                    (
                        collect_pointer_intent,
                        collect_key_intent,
                        draw_selection_box,
                    )
                        .chain()
                        .after(crate::input_policy::sample_input_ownership)
                        .after(crate::lab_ui_system)
                        .in_set(BattleSet::CollectIntent),
                    order_marker::update_order_markers.in_set(BattleSet::Present),
                    rally_marker::update_rally_markers.in_set(BattleSet::Present),
                    order_path_marker::update_order_path_markers.in_set(BattleSet::Present),
                ),
            );
    }
}

type BubbleQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static GlobalTransform,
        &'static BubbleInstance,
        &'static InheritedVisibility,
    ),
    With<LiveBattleBubble>,
>;

/// Read access to everything a pointer gesture is resolved against.
#[derive(SystemParam)]
pub struct BattleView<'w, 's> {
    windows: Query<'w, 's, (Entity, &'static Window), With<PrimaryWindow>>,
    cameras: Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<RtsCamera>>,
    ownership: Res<'w, InputOwnership>,
    lab: Res<'w, LabState>,
    presentation: Res<'w, BattlePresentation>,
    terrain: Option<Res<'w, TerrainState>>,
    /// Map billboards, absent until a battle first commits.
    map_objects: Option<Res<'w, MapPresentation>>,
    /// The viewer's knowledge, absent when nobody is kept from anything (the sandbox).
    fog: Option<Res<'w, BattleFog>>,
    /// Raised-body looks for pillar-capsule picking and foot box-selection.
    raised_looks: Option<Res<'w, RaisedLooks>>,
    /// The HUD's viewer-scoped model, whose `PlayerView` names each standing larva's spawner for
    /// conjoined selection (plan `2026-12-15-swarm-playable` D-10); absent without a HUD.
    hud: Option<Res<'w, HudModel>>,
    bubbles: BubbleQuery<'w, 's>,
}

/// Whether a battle is on screen and its controls may act.
#[must_use]
pub fn controls_open(lab: &LabState, session: &BattleSession) -> bool {
    lab.current_tab == LabTab::LiveBattle && session.is_ready() && lab.battle_failure.is_none()
}

/// A unit under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickedUnit {
    /// The unit.
    pub id: EntityId,
    /// Its owner.
    pub owner: PlayerId,
    /// Point on the ground below the unit, in Bevy world space.
    pub ground: Vec3,
    /// Whether a status makes it untargetable now (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §10, the published
    /// [`sim_types::StatusFlags::untargetable`]): it may be selected but is offered as no target,
    /// so a press on it aims at the ground below it.
    pub untargetable: bool,
}

/// What a press found where it aimed, before any order is chosen: the nearest unit the viewer
/// may pick, the nearest shown resource node with its billboard's centre, and the ground, each in
/// Bevy world space (plan `2026-12-01-minimap` D-7). Built along a world ray
/// ([`BattleView::aim_along`]) or on the minimap.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PointerAim {
    /// The unit under the aim, neutral ones included.
    pub unit: Option<PickedUnit>,
    /// The resource node under the aim and its billboard's centre.
    pub node: Option<(ResourceNodeId, Vec3)>,
    /// The ground under the aim.
    pub ground: Option<Vec3>,
}

impl BattleView<'_, '_> {
    /// `owner`'s view from the HUD, when the HUD is written for `owner`: what conjoined larva
    /// selection reads (plan `2026-12-15-swarm-playable` D-10).
    fn larva_view(&self, owner: PlayerId) -> Option<&sim_types::PlayerView> {
        self.hud
            .as_deref()
            .filter(|model| model.viewer == Some(owner))
            .map(|model| &model.view)
    }

    /// Whether a battle is on screen and its controls may act.
    pub(crate) fn is_open(&self, session: &BattleSession) -> bool {
        controls_open(&self.lab, session)
    }

    /// The local player, if one is bound.
    pub(crate) fn owner(&self) -> Option<PlayerId> {
        self.presentation.controlled
    }

    /// Whether the pointer is over the world rather than a panel.
    pub(crate) fn pointer_owned(&self) -> bool {
        self.ownership.pointer
    }

    /// Returns the camera's view ray through `cursor`, a window position.
    pub(crate) fn ray(&self, cursor: Vec2) -> Option<Ray3d> {
        let (camera, transform) = self.cameras.get_single().ok()?;
        let viewport = ViewportCoordinates::from_camera(camera)?.viewport_from_window(cursor)?;
        camera.viewport_to_world(transform, viewport).ok()
    }

    /// Returns the cursor clamped to the world viewport, in window coordinates.
    ///
    /// A drag that crosses a panel keeps following the pointer along the viewport's edge.
    pub(crate) fn cursor_in_viewport(&self) -> Option<Vec2> {
        let (_, window) = self.windows.get_single().ok()?;
        self.clamp_to_viewport(window.cursor_position()?)
    }

    /// The primary window and its cursor now, in window coordinates (none while the cursor is
    /// outside it).
    fn primary_window(&self) -> Option<(Entity, Option<Vec2>)> {
        let (entity, window) = self.windows.get_single().ok()?;
        Some((entity, window.cursor_position()))
    }

    /// Returns `cursor`, a window position, clamped to the world viewport by the rule of
    /// [`Self::cursor_in_viewport`]; none without a camera viewport.
    fn clamp_to_viewport(&self, cursor: Vec2) -> Option<Vec2> {
        let (camera, _) = self.cameras.get_single().ok()?;
        let rect = ViewportCoordinates::from_camera(camera)?.logical_rect;
        // `viewport_from_window` excludes the far edges, so stay a hair inside them.
        Some(cursor.clamp(rect.min, rect.max - Vec2::splat(0.5)))
    }

    /// Whether `id` is something `viewer` may see and pick. A unit whose archetype is not
    /// `selectable` or not `order_targetable` (a hangar's member) is never picked, so a click
    /// on it falls through to what is beneath it and a box leaves it out (plan
    /// `2026-11-28-carrier-interceptors` D-11 item 2).
    pub(crate) fn can_pick(
        world: &SimWorld,
        viewer: PlayerId,
        id: EntityId,
        owner: PlayerId,
    ) -> bool {
        let player_facing = world.entities.get(&id).is_none_or(|entity| {
            world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|arch| arch.selectable && arch.order_targetable)
        });
        if !player_facing {
            return false;
        }
        if owner == viewer {
            world
                .entities
                .get(&id)
                .is_some_and(sim_core::Entity::is_alive)
        } else {
            world.is_entity_available_for_combat(viewer, id)
        }
    }

    /// Distance along `ray` to the terrain surface, if the ray reaches it.
    fn terrain_distance(&self, ray: Ray3d) -> Option<f32> {
        let hit = pick_terrain(&self.terrain.as_ref()?.map, ray.origin, *ray.direction)?;
        Some(hit.point.distance(ray.origin))
    }

    /// Analytic intersection of a 3D ray with a vertical capsule spanning `base.y..=top_y`
    /// centred at `(base.x, base.z)` with `radius`.
    fn ray_vertical_capsule_intersect(
        origin: Vec3,
        dir: Vec3,
        base: Vec3,
        top_y: f32,
        radius: f32,
    ) -> Option<f32> {
        let top_y = top_y.max(base.y);
        let mut best: Option<f32> = None;
        for cap_center in [base, Vec3::new(base.x, top_y, base.z)] {
            if let Some(t) = ray_sphere_intersect(origin, dir, cap_center, radius) {
                best = Some(best.map_or(t, |cur| cur.min(t)));
            }
        }
        let ox = origin.x - base.x;
        let oz = origin.z - base.z;
        let a = dir.x * dir.x + dir.z * dir.z;
        if a > 1e-12 {
            let b = 2.0 * (ox * dir.x + oz * dir.z);
            let c = ox * ox + oz * oz - radius * radius;
            let disc = b * b - 4.0 * a * c;
            if disc >= 0.0 {
                let sqrt_d = disc.sqrt();
                for t in [(-b - sqrt_d) / (2.0 * a), (-b + sqrt_d) / (2.0 * a)] {
                    if t > 0.0 {
                        let y = origin.y + t * dir.y;
                        if y >= base.y && y <= top_y {
                            best = Some(best.map_or(t, |cur| cur.min(t)));
                        }
                    }
                }
            }
        }
        best
    }

    // PERFORMANCE RATIONALE:
    // Why: A click must find the nearest unit in a battle of up to 400.
    // What: One analytic ray-sphere test per bubble, with a lower-priority vertical capsule test
    //       for raised units only when no bubble sphere is hit, and the world lookup only after a
    //       hit.
    // Trade-off: O(N) per click rather than a spatial index, because this runs on a click, not
    // on a frame, and N stays in the hundreds.
    /// Returns the nearest pickable bubble under `ray` (spheres take strict priority over raised
    /// pillar capsules), along with its ray distance.
    fn pick_bubble_candidates<'a>(
        ray: Ray3d,
        looks: Option<&RaisedLooks>,
        candidates: impl IntoIterator<Item = (Vec3, &'a BubbleRenderInstance)>,
        mut can_pick: impl FnMut(&BubbleRenderInstance) -> bool,
    ) -> Option<(PickedUnit, f32)> {
        let mut nearest_sphere: Option<(PickedUnit, f32)> = None;
        let mut nearest_pillar: Option<(PickedUnit, f32)> = None;
        for (center, bubble) in candidates {
            let radius = bubble.radius + PICK_RADIUS_PADDING;
            if let Some(distance) = ray_sphere_intersect(ray.origin, *ray.direction, center, radius)
            {
                if !nearest_sphere.is_some_and(|(_, closest)| distance >= closest)
                    && can_pick(bubble)
                {
                    let unit = PickedUnit {
                        id: bubble.entity_id,
                        owner: bubble.owner,
                        ground: Vec3::new(center.x, bubble.ground_z, center.z),
                        untargetable: bubble.status.untargetable,
                    };
                    nearest_sphere = Some((unit, distance));
                }
                continue;
            }
            if nearest_sphere.is_some() {
                continue;
            }
            let Some(look) = looks.and_then(|looks| looks.get(bubble.unit_type)) else {
                continue;
            };
            let base = Vec3::new(center.x, bubble.ground_z, center.z);
            let top_y = (center.y - bubble.radius).max(bubble.ground_z);
            let Some(distance) = Self::ray_vertical_capsule_intersect(
                ray.origin,
                *ray.direction,
                base,
                top_y,
                look.pillar.foot_radius,
            ) else {
                continue;
            };
            if !nearest_pillar.is_some_and(|(_, closest)| distance >= closest) && can_pick(bubble) {
                let unit = PickedUnit {
                    id: bubble.entity_id,
                    owner: bubble.owner,
                    ground: base,
                    untargetable: bubble.status.untargetable,
                };
                nearest_pillar = Some((unit, distance));
            }
        }
        nearest_sphere.or(nearest_pillar)
    }

    /// Returns the nearest unit under `ray` that `viewer` may see. Terrain in front does not
    /// count: a unit behind the edge of higher ground is drawn through it
    /// ([`crate::behind_terrain`]), and what is drawn can be clicked.
    fn pick_unit(&self, world: &SimWorld, viewer: PlayerId, ray: Ray3d) -> Option<PickedUnit> {
        let fog = self.fog.as_deref();
        let looks = self.raised_looks.as_deref();
        Self::pick_bubble_candidates(
            ray,
            looks,
            self.bubbles
                .iter()
                .filter(|(_, bubble, visibility)| {
                    visibility.get() && presence_of(fog, &bubble.0).is_pickable()
                })
                .map(|(transform, bubble, _)| (transform.translation(), &bubble.0)),
            |bubble| Self::can_pick(world, viewer, bubble.entity_id, bubble.owner),
        )
        .map(|(unit, _)| unit)
    }

    // PERFORMANCE RATIONALE:
    // Why: A click must find the node under the pointer among the map's resource billboards.
    // What: One analytic ray-sphere test per node.
    // Trade-off: O(nodes) per click rather than a spatial index, because this runs on a click, and
    // a map holds tens of nodes.
    /// Returns the nearest shown resource node under `ray`, with its billboard's centre.
    fn pick_node(&self, world: &SimWorld, ray: Ray3d) -> Option<(ResourceNodeId, Vec3)> {
        let objects = &self.map_objects.as_ref()?.objects;
        // Records hold resources first, in map order, so a record's index is its node's ID.
        let resources = objects.get(..world.map.resources().len())?;
        let (index, center, distance) = (0_u32..)
            .zip(resources)
            .filter(|(_, object)| object.visible)
            .filter_map(|(index, object)| {
                let distance = ray_sphere_intersect(
                    ray.origin,
                    *ray.direction,
                    object.position,
                    NODE_PICK_RADIUS,
                )?;
                Some((index, object.position, distance))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        let hidden = self
            .terrain_distance(ray)
            .is_some_and(|ground| ground + TERRAIN_OCCLUSION_MARGIN < distance);
        (!hidden).then_some((ResourceNodeId(index), center))
    }

    /// Returns the terrain point under `ray`, in Bevy world space.
    pub(crate) fn ground_point(&self, ray: Ray3d) -> Option<Vec3> {
        let terrain = self.terrain.as_ref()?;
        let hit = pick_terrain(&terrain.map, ray.origin, *ray.direction)?;
        Some(hit.point)
    }

    /// What a press along `ray` aims at: [`Self::pick_unit`], [`Self::pick_node`] and
    /// [`Self::ground_point`] together.
    fn aim_along(&self, world: &SimWorld, owner: PlayerId, ray: Ray3d) -> PointerAim {
        PointerAim {
            unit: self
                .pick_unit(world, owner, ray)
                .filter(|unit| !unit.untargetable),
            node: self.pick_node(world, ray),
            ground: self.ground_point(ray),
        }
    }
}

/// Resolves what a right click at `aim` landed on, or `None` if it found nothing at all.
///
/// [`resolve_target`] chooses between a unit and a node. Neutral units count as ground.
fn pointer_target(
    world: &SimWorld,
    owner: PlayerId,
    selection: &[EntityId],
    aim: PointerAim,
) -> Option<PointerTarget> {
    let ground = aim.ground;
    let unit = aim
        .unit
        .filter(|unit| unit.owner != PlayerId::NEUTRAL)
        .map(|unit| {
            if unit.owner == owner {
                PointerTarget::Friendly(unit.id, ground.unwrap_or(unit.ground))
            } else {
                PointerTarget::Enemy(unit.id, unit.ground)
            }
        });
    let node = aim
        .node
        .map(|(node, center)| PointerTarget::Node(node, ground.unwrap_or(center)));
    resolve_target(world, owner, selection, unit, node).or(ground.map(PointerTarget::Ground))
}

/// Resolves what a rally click at `aim` landed on, as [`pointer_target`] does, but past the
/// player's own mobile units that carry nobody ([`is_passed_over`]): the node behind such a unit,
/// or the ground under the pointer.
fn rally_pointer_target(
    world: &SimWorld,
    owner: PlayerId,
    selection: &[EntityId],
    aim: PointerAim,
) -> Option<PointerTarget> {
    let aim = match aim.unit {
        Some(unit) if is_passed_over(world, owner, unit.id) => PointerAim {
            unit: None,
            ground: aim.ground.or(Some(unit.ground)),
            ..aim
        },
        _ => aim,
    };
    pointer_target(world, owner, selection, aim)
}

impl BattleView<'_, '_> {
    /// Returns whether `bubble` (at world `center`) falls inside screen-space `area`: either its
    /// projected centre (inflated by its projected bubble radius) or, for a raised unit, its
    /// projected foot (`world_pos[0], ground_z, world_pos[1]`).
    fn bubble_in_box(
        project: impl Fn(Vec3) -> Option<Vec2>,
        right: Vec3,
        center: Vec3,
        bubble: &BubbleRenderInstance,
        looks: Option<&RaisedLooks>,
        area: Rect,
    ) -> bool {
        let center_in = project(center).is_some_and(|on_screen| {
            let reach = project(center + right * bubble.radius)
                .map_or(0.0, |edge| edge.distance(on_screen));
            area.inflate(reach).contains(on_screen)
        });
        if center_in {
            return true;
        }
        if !looks.is_some_and(|looks| looks.is_raised(bubble.unit_type)) {
            return false;
        }
        let foot = Vec3::new(bubble.world_pos[0], bubble.ground_z, bubble.world_pos[1]);
        project(foot).is_some_and(|on_screen| area.contains(on_screen))
    }

    /// Returns the local player's units inside `area`, a rectangle in window coordinates.
    ///
    /// Mobile units win over structures, so sweeping an army past a base selects only the army,
    /// and larvae are left out when the box holds any other unit.
    fn units_in_box(&self, world: &SimWorld, owner: PlayerId, area: Rect) -> Vec<EntityId> {
        let Ok((camera, camera_transform)) = self.cameras.get_single() else {
            return Vec::new();
        };
        let right = *camera_transform.right();
        let looks = self.raised_looks.as_deref();
        let mut units = Vec::new();
        let mut larvae = Vec::new();
        let mut structures = Vec::new();
        for (transform, bubble, visibility) in &self.bubbles {
            if !visibility.get() || bubble.0.owner != owner {
                continue;
            }
            let center = transform.translation();
            if !Self::bubble_in_box(
                |point| world_to_window(camera, camera_transform, point),
                right,
                center,
                &bubble.0,
                looks,
                area,
            ) || !Self::can_pick(world, owner, bubble.0.entity_id, owner)
            {
                continue;
            }
            if matches!(bubble.0.shape, ShapeKind::BuildingDome { .. }) {
                structures.push(bubble.0.entity_id);
            } else if is_larva(world, bubble.0.entity_id) {
                larvae.push(bubble.0.entity_id);
            } else {
                units.push(bubble.0.entity_id);
            }
        }
        [units, larvae, structures]
            .into_iter()
            .find(|held| !held.is_empty())
            .unwrap_or_default()
    }
}

/// What this frame's pointer handlers share.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PointerFrame {
    /// The local player.
    owner: PlayerId,
    /// Whether Shift is held.
    shift: bool,
    /// The cursor clamped to the world viewport, in window coordinates.
    cursor: Option<Vec2>,
}

/// Reads the mouse: left button selects, right button orders, unless a [`CommandMode`] is armed.
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes each system parameter by value"
)]
pub fn collect_pointer_intent(
    mouse: Res<'_, ButtonInput<MouseButton>>,
    keyboard: Res<'_, ButtonInput<KeyCode>>,
    time: Res<'_, Time<Real>>,
    mut clicks: Local<'_, Clicks>,
    view: BattleView<'_, '_>,
    mut gesture: ResMut<'_, SelectionGesture>,
    mut selection: ResMut<'_, BattleSelection>,
    mut session: ResMut<'_, BattleSession>,
    mut markers: OrderMarkers<'_, '_>,
    (mut mode, mut kept): (ResMut<'_, CommandMode>, ResMut<'_, ShiftKept>),
    mut presses: RightPresses<'_, '_>,
) {
    let owner = view.presentation.controlled;
    selection.bind_owner(owner);
    mode.reconcile(session.world(), owner, selection.ids());
    let focused = view
        .windows
        .get_single()
        .is_ok_and(|(_, window)| window.focused);
    let window = view.primary_window();
    let (Some(owner), true, true) = (owner, focused, view.is_open(&session)) else {
        gesture.cancel();
        presses.skip(window.and_then(|(_, cursor)| cursor));
        return;
    };
    let frame = PointerFrame {
        owner,
        shift: any_pressed(&keyboard, &SHIFT_MODIFIERS),
        cursor: view.cursor_in_viewport(),
    };
    clicks.frame(time.elapsed(), any_pressed(&keyboard, &CONTROL_MODIFIERS));
    if *mode == CommandMode::Normal {
        handle_normal_pointer(
            &mouse,
            &view,
            frame,
            (&mut gesture, &mut clicks),
            &mut selection,
            &mut session,
        );
        issue_right_presses(
            &mut presses,
            window,
            &view,
            frame,
            &selection,
            &mut session,
            &mut markers,
        );
    } else {
        // A mode armed during a drag takes over the button, so the box is abandoned.
        gesture.cancel();
        // Its right press cancels the mode (`just_pressed`); no press of the frame orders.
        presses.skip(window.and_then(|(_, cursor)| cursor));
        handle_targeting_pointer(
            &mouse,
            &view,
            frame,
            (&mut mode, &mut kept),
            &selection,
            &mut session,
            &mut markers,
        );
    }
}

/// Left press and release select (a right press orders in [`issue_right_presses`]).
fn handle_normal_pointer(
    mouse: &ButtonInput<MouseButton>,
    view: &BattleView<'_, '_>,
    frame: PointerFrame,
    (gesture, clicks): (&mut SelectionGesture, &mut Clicks),
    selection: &mut BattleSelection,
    session: &mut BattleSession,
) {
    let PointerFrame {
        owner,
        shift,
        cursor,
    } = frame;
    if mouse.just_pressed(MouseButton::Left) && view.ownership.pointer {
        if let Some(cursor) = cursor {
            gesture.begin(cursor);
        }
    }
    if let Some(cursor) = cursor {
        gesture.track(cursor);
    }
    // A press and release can arrive in one frame, so the release is checked after the press.
    if !mouse.pressed(MouseButton::Left) {
        if let (Some(outcome), Some(world)) = (gesture.finish(), session.world()) {
            match outcome {
                GestureOutcome::Click(position) => {
                    apply_click(view, world, frame, position, clicks, selection);
                }
                GestureOutcome::Box(area) => {
                    clicks.forget();
                    if !shift {
                        selection.clear();
                    }
                    let boxed = view.units_in_box(world, owner, area);
                    selection.extend_conjoined(&boxed, view.larva_view(owner));
                }
            }
        }
    }
}

/// Every right press of the frame issues the order its target implies, each aimed at the cursor
/// position it was pressed at (plan `2026-12-03-harvest-yields-to-queued-orders` D-7), so two
/// Shift-right-clicks within one rendered frame queue two orders in press order.
///
/// Whether presses order at all is the frame's: the pointer over the world, a selection, and
/// orders open; Shift is the frame's held state. `window` is the primary window and its cursor
/// now. The frame's events are consumed either way.
fn issue_right_presses(
    presses: &mut RightPresses<'_, '_>,
    window: Option<(Entity, Option<Vec2>)>,
    view: &BattleView<'_, '_>,
    frame: PointerFrame,
    selection: &BattleSelection,
    session: &mut BattleSession,
    markers: &mut OrderMarkers<'_, '_>,
) {
    let Some((window, cursor)) = window else {
        presses.skip(None);
        return;
    };
    let ordering = view.ownership.pointer
        && !selection.ids().is_empty()
        && session.world().is_none_or(orders_open);
    presses.read(window, cursor, |pressed| {
        if !ordering {
            return;
        }
        let Some(cursor) = view.clamp_to_viewport(pressed) else {
            return;
        };
        if let Some(ray) = view.ray(cursor) {
            let aim = session.world().map_or_else(PointerAim::default, |world| {
                view.aim_along(world, frame.owner, ray)
            });
            let at = PointerFrame {
                cursor: Some(cursor),
                ..frame
            };
            issue_pointer_order(aim, at, selection, session, markers);
        }
    });
}

/// A left press issues the armed mode's order at the ground, aims the Attack mode at an enemy
/// unit under the pointer, or aims its cast at the ground or the unit under the pointer
/// ([`cast_target`]), and a right press cancels the mode.
///
/// Only an accepted order ends the mode, and Shift keeps it for the next site while it is held
/// ([`ShiftKept`]). A refusal leaves it armed, so the player can try elsewhere. No gesture begins, so the selection stays as it is.
fn handle_targeting_pointer(
    mouse: &ButtonInput<MouseButton>,
    view: &BattleView<'_, '_>,
    frame: PointerFrame,
    (mode, kept): (&mut CommandMode, &mut ShiftKept),
    selection: &BattleSelection,
    session: &mut BattleSession,
    markers: &mut OrderMarkers<'_, '_>,
) {
    if !view.ownership.pointer {
        return;
    }
    if mouse.just_pressed(MouseButton::Right) {
        *mode = CommandMode::Normal;
        return;
    }
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let ray = frame.cursor.and_then(|cursor| view.ray(cursor));
    let aim = match (ray, session.world()) {
        (Some(ray), Some(world)) => view.aim_along(world, frame.owner, ray),
        _ => PointerAim::default(),
    };
    targeting_press(aim, frame, (mode, kept), selection, session, markers);
}

/// A left press at `aim` with `mode` armed: the mode's order there, as the world's click and
/// the minimap's both issue it. Only an accepted order ends the mode, and Shift keeps it until it is
/// released.
pub(crate) fn targeting_press(
    aim: PointerAim,
    frame: PointerFrame,
    (mode, kept): (&mut CommandMode, &mut ShiftKept),
    selection: &BattleSelection,
    session: &mut BattleSession,
    markers: &mut OrderMarkers<'_, '_>,
) {
    let ground = aim.ground;
    let (world, queue) = session.world_and_commands();
    let result = world.ok_or(SubmissionError::NotReady).and_then(|world| {
        if let Some(key) = mode.cast_key() {
            let target = cast_target(world, *mode, aim, ground)?;
            let cast = CastOrder {
                key,
                target_pos: target.pos,
                target_entity: target.unit,
                queued: frame.shift,
            };
            queue.submit_cast(world, frame.owner, selection.ids(), cast)?;
            return Ok((OrderMarkerKind::Attack, target.marker));
        }
        // In the zone mode a click enters the selected holders into their zoned mode on the
        // ground point (plan `2026-12-08-liberator-defender-viking-landing` C-2).
        if let Some(key) = mode.zone_key() {
            let ground = ground.ok_or(SubmissionError::NoDestination)?;
            let (mode_name, _) = key.mode(world).ok_or(SubmissionError::UnsupportedOrder)?;
            queue.submit_mode_switch(
                world,
                frame.owner,
                selection.ids(),
                mode_name,
                (ModeDirection::Enter, Some(context_order::sim_point(ground))),
                frame.shift,
            )?;
            return Ok((OrderMarkerKind::Move, ground));
        }
        // In the A mode a click on any unit the viewer may pick, with the same fog rules as
        // selection and one's own units included, attacks it with the members that can attack
        // it and has the others follow it with Scan Move, or walk to the ground under a structure
        // (plans `2026-11-24-attack-orders` D-5 and `2026-11-26-follow-order` D-10; B-175,
        // Q0104's default, Q0119 (b)).
        if *mode == CommandMode::AttackMove {
            if let Some(unit) = aim.unit {
                queue.submit_attack_on_unit(
                    world,
                    frame.owner,
                    selection.ids(),
                    unit.id,
                    context_order::sim_point(unit.ground),
                    frame.shift,
                )?;
                return Ok((OrderMarkerKind::Attack, unit.ground));
            }
        }
        // In a rally mode the click rallies the slot on what is under the pointer, as a right
        // click would (plan `2026-11-25-rallies` D-8).
        if let CommandMode::Rally { slot } = *mode {
            let target = rally_pointer_target(world, frame.owner, selection.ids(), aim)
                .ok_or(SubmissionError::NoDestination)?;
            let rally = UnitOrder::SetRally {
                target: rally_target(world, frame.owner, target),
                slot: Some(slot),
            };
            queue.submit_selection(world, frame.owner, selection.ids(), rally, frame.shift)?;
            return Ok((OrderMarkerKind::Rally, target.ground()));
        }
        // In the Unload All At mode a click on one of the selected carriers unloads it in place,
        // and a click on any other unit unloads at the ground under it (plan
        // `2026-12-07-transport-unload-cadence` D-8).
        if *mode == CommandMode::UnloadAt {
            if let Some(unit) = aim.unit {
                let order = if selection.ids().contains(&unit.id) {
                    UnitOrder::UnloadAll
                } else {
                    UnitOrder::UnloadAt {
                        target: context_order::sim_point(unit.ground),
                    }
                };
                queue.submit_selection(world, frame.owner, selection.ids(), order, frame.shift)?;
                return Ok((OrderMarkerKind::Move, unit.ground));
            }
        }
        // In the Load mode a click on a unit has the selected carriers take it aboard (plan
        // `2026-12-09-bunker-garrison` D-7, D-12).
        if *mode == CommandMode::LoadUnit {
            let unit = aim.unit.ok_or(SubmissionError::NoDestination)?;
            let order = UnitOrder::LoadUnit { passenger: unit.id };
            queue.submit_selection(world, frame.owner, selection.ids(), order, frame.shift)?;
            return Ok((OrderMarkerKind::Move, unit.ground));
        }
        // In the targeted merge a click on a unit names the selection's partner (plan
        // `2026-12-15-hellbat-archon-battlecruiser` D-5, §10).
        if *mode == CommandMode::MergeWith {
            let unit = aim.unit.ok_or(SubmissionError::NoDestination)?;
            let order = UnitOrder::Merge {
                partner: Some(unit.id),
            };
            queue.submit_selection(world, frame.owner, selection.ids(), order, frame.shift)?;
            return Ok((OrderMarkerKind::Move, unit.ground));
        }
        let ground = ground.ok_or(SubmissionError::NoDestination)?;
        warp_in::check_click(*mode, world, frame.owner, selection.ids(), ground)?;
        let (order, kind, position) = mode.order_at(world, frame.owner, ground)?;
        queue.submit_selection(world, frame.owner, selection.ids(), order, frame.shift)?;
        Ok((kind, position))
    });
    match result {
        Ok((kind, position)) => {
            markers.show(kind, position);
            if frame.shift {
                kept.0 = Some(*mode);
            } else {
                *mode = CommandMode::Normal;
            }
        }
        Err(error) => queue.reject(&error),
    }
}

/// Where a cast click landed: the simulation's target and the Bevy world point of its marker.
#[derive(Debug, Clone, Copy)]
struct CastAim {
    /// The ground point of a point cast, in world units.
    pos: Option<SimVec2>,
    /// The unit of a unit cast.
    unit: Option<EntityId>,
    /// Where the order marker shows.
    marker: Vec3,
}

/// What a left click at `aim` aims the armed cast at.
///
/// A point cast takes the ground under the pointer; a unit cast takes the nearest unit the viewer
/// may pick there, with the same fog rules as selection ([`BattleView::pick_unit`]), so a hidden
/// unit cannot be aimed at. Range is not judged: the caster walks into range.
fn cast_target(
    world: &SimWorld,
    mode: CommandMode,
    aim: PointerAim,
    ground: Option<Vec3>,
) -> Result<CastAim, SubmissionError> {
    if let CommandMode::CastOnUnit(key) = mode {
        let unit = aim.unit.ok_or_else(|| no_target_for(world, key))?;
        return Ok(CastAim {
            pos: None,
            unit: Some(unit.id),
            marker: unit.ground,
        });
    }
    let ground = ground.ok_or(SubmissionError::NoDestination)?;
    Ok(CastAim {
        pos: Some(context_order::sim_point(ground)),
        unit: None,
        marker: ground,
    })
}

/// Applies a click at `position`. A click on nothing clears the selection unless Shift is held.
/// A double or Ctrl click on an own unit or structure selects all of its type in view, which Shift
/// adds to the selection.
fn apply_click(
    view: &BattleView<'_, '_>,
    world: &SimWorld,
    frame: PointerFrame,
    position: Vec2,
    clicks: &mut Clicks,
    selection: &mut BattleSelection,
) {
    let PointerFrame {
        owner,
        shift: additive,
        ..
    } = frame;
    let picked = view
        .ray(position)
        .and_then(|ray| view.pick_unit(world, owner, ray));
    // A larva comes with its spawner's other standing larva (plan `2026-12-15-swarm-playable`
    // D-10, B-281).
    let larva = view.larva_view(owner);
    let own_type = picked
        .filter(|unit| unit.owner == owner)
        .and_then(|unit| archetype_of(world, unit.id))
        .map(|archetype| archetype.unit_type_id);
    if let Some(unit_type) = clicks.all_of_type(position, own_type) {
        if !additive {
            selection.clear();
        }
        let all = view.units_of_type_in_view(world, owner, unit_type);
        selection.extend_conjoined(&all, larva);
        return;
    }
    match picked {
        Some(unit) if unit.owner == owner && additive => selection.toggle_conjoined(unit.id, larva),
        // Shift only adds to an army, and a foreign unit can never join one.
        _ if additive => {}
        Some(unit) if unit.owner == owner => selection.select_conjoined(unit.id, larva),
        Some(unit) => selection.inspect(unit.id),
        None => selection.clear(),
    }
}

/// Sends the selection the order that a right click at `aim` means, as the world's right click
/// and the minimap's both issue it.
pub(crate) fn issue_pointer_order(
    aim: PointerAim,
    frame: PointerFrame,
    selection: &BattleSelection,
    session: &mut BattleSession,
    markers: &mut OrderMarkers<'_, '_>,
) {
    let PointerFrame { owner, shift, .. } = frame;
    let (world, queue) = session.world_and_commands();
    let Some(world) = world else {
        queue.reject(&SubmissionError::NotReady);
        return;
    };
    let Some(target) = pointer_target(world, owner, selection.ids(), aim) else {
        queue.reject(&SubmissionError::NoDestination);
        return;
    };
    let plan = smart_plan(world, owner, selection.ids(), target);
    // The selection's production structures take the click as their rally (plan
    // `2026-11-23-production-queue` D-10); each unit takes the first row of the click's table it
    // can carry out (plan `2026-12-01-rallies-and-smart-command` D-1), one command per distinct
    // order. A selection of structures alone submits only the rally, and the click is accepted
    // when either submission is, so a mixed selection reports no refusal its other half was
    // spared.
    let rally_at = rally_pointer_target(world, owner, selection.ids(), aim).unwrap_or(target);
    let rally = UnitOrder::SetRally {
        target: rally_target(world, owner, rally_at),
        slot: None,
    };
    let rallies = any_recipient(world, owner, selection.ids(), &rally);
    let orders = !rallies || !plan.orders.is_empty();
    let ordered = orders.then(|| queue.submit_smart(world, owner, &plan, shift));
    let rallied =
        rallies.then(|| queue.submit_selection(world, owner, selection.ids(), rally, shift));
    match (ordered, rallied) {
        (Some(Ok(_)), _) => {
            let (kind, position) = plan.marker();
            markers.show(kind, position);
        }
        (_, Some(Ok(_))) => markers.show(OrderMarkerKind::Rally, rally_at.ground()),
        (Some(Err(error)), _) | (None, Some(Err(error))) => queue.reject(&error),
        (None, None) => {}
    }
}

/// Longest time between two presses of a control group's key, or of the army key, that centres the
/// camera on the units, in seconds.
const DOUBLE_PRESS_SECS: f32 = 0.4;

/// The group or army key pressed last and when, in seconds, while a second press may follow it.
type LastPress = Option<(KeyCode, f32)>;

/// Notes a press of the group or army `key` at `now` seconds, which selected `ids`. A second press
/// of the same key within [`DOUBLE_PRESS_SECS`] centres the cameras on them.
fn show_on_second_press(
    last: &mut LastPress,
    (key, now): (KeyCode, f32),
    ids: &[EntityId],
    bubbles: &[BubbleRenderInstance],
    cameras: &mut Query<'_, '_, &mut RtsCamera>,
) {
    let again = last.is_some_and(|(before, at)| before == key && now - at <= DOUBLE_PRESS_SECS);
    *last = (!again).then_some((key, now));
    if let Some(focus) = group_focus(ids, bubbles).filter(|_| again) {
        for mut camera in cameras.iter_mut() {
            camera.target = focus;
        }
    }
}

/// Ground position of the member of `ids` nearest to their middle, in world units: a group spread
/// over the map is shown where one of its units stands, not at an empty spot between them.
fn group_focus(ids: &[EntityId], bubbles: &[BubbleRenderInstance]) -> Option<Vec2> {
    let places = || {
        ids.iter().filter_map(|id| {
            let index = bubbles.binary_search_by_key(id, |bubble| bubble.entity_id);
            let place = bubbles.get(index.ok()?)?.world_pos;
            Some(Vec2::new(place[0], place[1]))
        })
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a group holds a few hundred units"
    )]
    let middle = places().sum::<Vec2>() / places().count().max(1) as f32;
    places().min_by(|a, b| {
        a.distance_squared(middle)
            .total_cmp(&b.distance_squared(middle))
    })
}

/// Reads the keyboard: control groups, the army key, Hold, Stop and leaving a command mode. A
/// second press of a group's key or of the army key within [`DOUBLE_PRESS_SECS`] centres the camera
/// on those units.
///
/// Keys are read as ordered events, not from [`ButtonInput`]. At a low frame rate a whole Ctrl+1
/// chord can arrive within one frame, and by then `ButtonInput` shows Ctrl as already released,
/// which would turn the assignment into a recall.
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes each system parameter by value"
)]
pub fn collect_key_intent(
    mut events: EventReader<'_, '_, KeyboardInput>,
    keyboard: Res<'_, ButtonInput<KeyCode>>,
    (mut control_held, mut shift_held): (Local<'_, bool>, Local<'_, bool>),
    mut last_press: Local<'_, LastPress>,
    time: Res<'_, Time>,
    mut cameras: Query<'_, '_, &mut RtsCamera>,
    view: BattleView<'_, '_>,
    mut selection: ResMut<'_, BattleSelection>,
    mut session: ResMut<'_, BattleSession>,
    mut mode: ResMut<'_, CommandMode>,
) {
    let owned = view.ownership.keyboard && view.is_open(&session);
    let open = session.world().is_some_and(orders_open);
    for event in events.read() {
        let pressed = event.state.is_pressed();
        if CONTROL_MODIFIERS.contains(&event.key_code) {
            *control_held = pressed;
        } else if SHIFT_MODIFIERS.contains(&event.key_code) {
            *shift_held = pressed;
        } else if owned && pressed && !event.repeat {
            let group = CONTROL_GROUP_KEYS
                .iter()
                .position(|key| *key == event.key_code);
            if let Some(index) = group {
                if *control_held {
                    selection.assign_group(index);
                } else if *shift_held {
                    selection.join_group(index);
                } else {
                    selection.recall_group(index);
                    let owner = view.presentation.controlled;
                    selection.join_conjoined(owner.and_then(|owner| view.larva_view(owner)));
                    show_on_second_press(
                        &mut last_press,
                        (event.key_code, time.elapsed_secs()),
                        selection.group(index),
                        &session.frames.presented().bubbles,
                        &mut cameras,
                    );
                }
            } else if event.key_code == CANCEL_KEY {
                *mode = CommandMode::Normal;
            } else if event.key_code == ARMY_KEY {
                let world = session.world();
                let found = world.is_some_and(|world| view.select_army(world, &mut selection));
                show_on_second_press(
                    &mut last_press,
                    (event.key_code, time.elapsed_secs()),
                    if found { selection.ids() } else { &[] },
                    &session.frames.presented().bubbles,
                    &mut cameras,
                );
            } else if open && event.key_code == HOLD_POSITION_KEY {
                order_selection(&view, &selection, &mut session, UnitOrder::HoldPosition);
            } else if open && event.key_code == STOP_KEY {
                order_selection(&view, &selection, &mut session, UnitOrder::Stop);
            }
        }
    }
    // The held state is authoritative again once this frame's events are consumed, which also
    // recovers from a release that went to another window.
    *control_held = any_pressed(&keyboard, &CONTROL_MODIFIERS);
    *shift_held = any_pressed(&keyboard, &SHIFT_MODIFIERS);
}

/// Sends an order that needs no destination to the selection, if there is one.
fn order_selection(
    view: &BattleView<'_, '_>,
    selection: &BattleSelection,
    session: &mut BattleSession,
    order: UnitOrder,
) {
    let Some(owner) = view.presentation.controlled else {
        return;
    };
    if selection.ids().is_empty() {
        return;
    }
    let (world, queue) = session.world_and_commands();
    let result = world
        .ok_or(SubmissionError::NotReady)
        .and_then(|world| queue.submit_selection(world, owner, selection.ids(), order, false));
    if let Err(error) = result {
        queue.reject(&error);
    }
}

/// Draws the box of a drag in progress over the world.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn draw_selection_box(
    gesture: Res<'_, SelectionGesture>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    mut contexts: EguiContexts<'_, '_>,
) {
    let (Some(area), Ok(window), Some(context)) = (
        gesture.drag_rect(),
        windows.get_single(),
        contexts.try_ctx_mut(),
    ) else {
        return;
    };
    let points_per_pixel = window.scale_factor() / context.pixels_per_point();
    let corner = |point: Vec2| egui::pos2(point.x, point.y) * points_per_pixel;
    let rect = egui::Rect::from_min_max(corner(area.min), corner(area.max));
    context
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("battle_selection_box"),
        ))
        .rect(
            rect,
            0.0,
            BOX_FILL,
            egui::Stroke::new(1.5_f32, BOX_STROKE),
            egui::StrokeKind::Middle,
        );
}

/// Plan `2026-11-20-resource-footprints` D-12: a mineral field's billboard and pick sphere sit
/// on the centre of its 2×1 footprint, and the pick radius covers both of its cells.
#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    reason = "a broken pick law must fail the test loudly; test cells are below 2^10"
)]
mod footprint_pick_tests {
    use super::NODE_PICK_RADIUS;
    use crate::selection::ray_sphere_intersect;
    use bevy::prelude::Vec3;
    use sim_map::{
        CliffLevel, GameMap, MapCell, ResourceFootprint, ResourceFootprints, ResourceKind,
        ResourceNode,
    };
    use sim_types::{FootprintShape, SimScalar, SimVec2};

    #[test]
    fn a_mineral_field_is_picked_anywhere_on_its_footprint() {
        let anchor = (3_u32, 14_u32);
        let mut map = GameMap::from_cells(
            24,
            24,
            vec![MapCell::default_ground(CliffLevel(0)); 24 * 24],
            vec![ResourceNode {
                pos: SimVec2::new(SimScalar::from_num(3.5), SimScalar::from_num(14.5)),
                kind: ResourceKind::Mineral,
                remaining: 1_500,
                cell: anchor,
                placed: None,
            }],
            Vec::new(),
        )
        .expect("invariant: 24 × 24 cells");
        let table = ResourceFootprints::new(vec![(
            ResourceKind::Mineral,
            ResourceFootprint {
                cells: (0, 0, 2, 1),
                shape: FootprintShape::full(2, 1),
                remove_when_empty: true,
            },
        )]);
        map.place_resource_footprints(&table)
            .expect("invariant: open ground");
        // The billboard is centred on the node's position, which placement moved to the 2×1's
        // centre; its height does not matter to a ray straight down.
        let pos = map.resources()[0].pos;
        let centre = Vec3::new(pos.x.to_f32(), 0.7, pos.y.to_f32());
        assert_eq!((centre.x, centre.z), (4.0, 14.5));
        for cell_x in [anchor.0, anchor.0 + 1] {
            let above = Vec3::new(cell_x as f32 + 0.5, 30.0, anchor.1 as f32 + 0.5);
            assert!(
                ray_sphere_intersect(above, Vec3::NEG_Y, centre, NODE_PICK_RADIUS).is_some(),
                "cell ({cell_x}, {})",
                anchor.1
            );
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a broken pick rule must fail the test loudly"
)]
mod hangar_pick_tests {
    //! H-17 (plan `2026-11-28-carrier-interceptors` D-11 item 2): a unit whose archetype is not
    //! selectable or not order-targetable is never picked, by its owner (click, box) or by an
    //! enemy (an order's target), while every other unit is.
    use super::BattleView;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerId, SimScalar, SimVec2};

    #[test]
    fn an_unselectable_untargetable_unit_is_never_picked() {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world = sim_fixtures::world(map, 7);
        let kind = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.default_locomotion.mover_type == MoverType::Air
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|arch| arch.unit_type_id)
            .expect("a shipped air unit");
        let (me, foe) = (PlayerId(0), PlayerId(1));
        let unit = world
            .spawn_unit(kind, me, SimVec2::from_i32(10, 10))
            .expect("open ground");
        world.update_vision();
        assert!(BattleView::can_pick(&world, me, unit, me));
        for (selectable, targetable) in [(false, true), (true, false), (false, false)] {
            let arch = world.catalog.get_mut(kind).expect("the kind");
            arch.selectable = selectable;
            arch.order_targetable = targetable;
            assert!(!BattleView::can_pick(&world, me, unit, me));
            assert!(!BattleView::can_pick(&world, foe, unit, me));
        }
    }

    /// B-18 (plan `2026-11-28-broodlings` D-12 item 2): the unit a shipped missile creates is an
    /// ordinary unit, picked by its owner and, seen, by an enemy.
    #[test]
    fn a_spawned_unit_is_picked_as_any_unit() {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world = sim_fixtures::world(map, 7);
        let spawned = world
            .catalog
            .archetypes()
            .find_map(|arch| arch.ground_weapon.as_ref().and_then(|w| w.impact_spawn))
            .map(|spawn| spawn.unit)
            .expect("a shipped impact spawn");
        let (me, foe) = (PlayerId(0), PlayerId(1));
        let unit = world
            .spawn_unit(spawned, me, SimVec2::from_i32(10, 10))
            .expect("open ground");
        let watcher_kind = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|arch| arch.unit_type_id)
            .expect("a shipped ground unit");
        world
            .spawn_unit(watcher_kind, foe, SimVec2::from_i32(12, 10))
            .expect("open ground");
        world.update_vision();
        assert!(
            BattleView::can_pick(&world, me, unit, me),
            "its owner picks it"
        );
        assert!(
            BattleView::can_pick(&world, foe, unit, me),
            "a seeing enemy targets it"
        );
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "broken pick rules must fail loudly")]
mod raised_pick_tests {
    //! U-9 (plan `2026-11-28-raised-bubble-mist-pillar` §6.1): picking a raised bubble,
    //! picking its lower-priority pillar capsule, preferring a small unit standing inside the
    //! pillar, and box selection by projected foot.

    use super::*;
    use crate::raised::RaisedLook;
    use bevy::render::camera::CameraProjection;
    use sim_core::catalog::{MuzzleLook, PillarLook, RaisedBody};
    use sim_types::enums::{AnimState, SilhouetteClass, WeaponVisualKind};
    use sim_types::{SimScalar, UnitTypeId};

    const RAISED_TYPE: UnitTypeId = UnitTypeId(28);
    const SMALL_TYPE: UnitTypeId = UnitTypeId(1);

    fn test_looks() -> RaisedLooks {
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
        RaisedLooks::from_entries([(RAISED_TYPE, RaisedLook::from_body(body, 1.0))])
    }

    fn bubble(
        entity_id: u32,
        unit_type: UnitTypeId,
        x: f32,
        y: f32,
        altitude: f32,
        ground_z: f32,
        radius: f32,
    ) -> (Vec3, BubbleRenderInstance) {
        let instance = BubbleRenderInstance {
            entity_id: EntityId(entity_id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type,
            owner: PlayerId(0),
            world_pos: [x, y, altitude],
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
        };
        let center = Vec3::new(x, altitude + radius, y);
        (center, instance)
    }

    #[test]
    fn u9_picking_bubble_pillar_and_small_unit_inside_pillar() {
        let looks = test_looks();
        // Raised unit: ground_z = 0, hover = 3.0, radius = 1.0 -> altitude = 2.0, centre y = 3.0.
        let raised = bubble(10, RAISED_TYPE, 10.0, 10.0, 2.0, 0.0, 1.0);
        // Small unit standing inside the pillar footprint: ground_z = 0, radius = 0.35 -> centre y = 0.35.
        let small = bubble(11, SMALL_TYPE, 10.0, 10.2, 0.0, 0.0, 0.35);

        // 1. Horizontal ray through the raised bubble centre (y = 3.0) picks the raised unit.
        let bubble_ray = Ray3d::new(Vec3::new(10.0, 3.0, 0.0), Dir3::Z);
        let hit = BattleView::pick_bubble_candidates(
            bubble_ray,
            Some(&looks),
            [(raised.0, &raised.1), (small.0, &small.1)],
            |_| true,
        )
        .expect("bubble ray hits");
        assert_eq!(hit.0.id, EntityId(10));

        // 2. Ray through only the pillar (y = 1.2, below bubble bottom 2.0 and above small unit) picks raised unit.
        let pillar_ray = Ray3d::new(Vec3::new(10.0, 1.2, 0.0), Dir3::Z);
        let hit = BattleView::pick_bubble_candidates(
            pillar_ray,
            Some(&looks),
            [(raised.0, &raised.1), (small.0, &small.1)],
            |_| true,
        )
        .expect("pillar ray hits");
        assert_eq!(hit.0.id, EntityId(10));

        // 3. Ray through the small unit standing inside the pillar picks the small unit, regardless of order.
        let small_ray = Ray3d::new(Vec3::new(10.0, 0.35, 0.0), Dir3::Z);
        for order in [
            [(raised.0, &raised.1), (small.0, &small.1)],
            [(small.0, &small.1), (raised.0, &raised.1)],
        ] {
            let hit = BattleView::pick_bubble_candidates(small_ray, Some(&looks), order, |_| true)
                .expect("small unit ray hits");
            assert_eq!(hit.0.id, EntityId(11));
        }

        // 4. Ray outside foot_radius (x = 10.9 > 0.85) misses the pillar.
        let miss_ray = Ray3d::new(Vec3::new(10.95, 1.2, 0.0), Dir3::Z);
        assert!(BattleView::pick_bubble_candidates(
            miss_ray,
            Some(&looks),
            [(raised.0, &raised.1)],
            |_| true,
        )
        .is_none());
    }

    #[test]
    fn u9_box_selection_matches_projected_foot_even_when_centre_is_outside_box() {
        let looks = test_looks();
        let raised = bubble(10, RAISED_TYPE, 10.0, 10.0, 2.0, 0.0, 1.0);
        let normal = bubble(11, SMALL_TYPE, 10.0, 10.0, 2.0, 0.0, 1.0);

        let size = Vec2::new(1280.0, 720.0);
        let projection = PerspectiveProjection {
            aspect_ratio: size.x / size.y,
            ..PerspectiveProjection::default()
        };
        let cam_tf =
            Transform::from_xyz(10.0, 12.0, 22.0).looking_at(Vec3::new(10.0, 0.0, 10.0), Vec3::Y);
        let view_proj = projection.get_clip_from_view() * cam_tf.compute_matrix().inverse();
        let project = |point: Vec3| -> Option<Vec2> {
            let clip = view_proj * point.extend(1.0);
            if clip.w <= 0.0 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            Some(Vec2::new(
                (ndc.x * 0.5 + 0.5) * size.x,
                (0.5 - ndc.y * 0.5) * size.y,
            ))
        };
        let right = *cam_tf.right();

        let centre_px = project(raised.0).expect("centre projects on screen");
        let foot = Vec3::new(10.0, 0.0, 10.0);
        let foot_px = project(foot).expect("foot projects on screen");
        assert!(
            centre_px.distance(foot_px) > 40.0,
            "camera pitch must separate centre and foot on screen"
        );

        // Tight box around only the foot excludes a non-raised unit at the same height,
        // while including the raised unit via its projected foot.
        let foot_box = Rect::from_center_size(foot_px, Vec2::splat(6.0));
        assert!(BattleView::bubble_in_box(
            project,
            right,
            raised.0,
            &raised.1,
            Some(&looks),
            foot_box,
        ));
        assert!(!BattleView::bubble_in_box(
            project,
            right,
            normal.0,
            &normal.1,
            Some(&looks),
            foot_box,
        ));

        // Box away from both centre and foot excludes the raised unit.
        let miss_box = Rect::from_center_size(foot_px + Vec2::new(200.0, 0.0), Vec2::splat(6.0));
        assert!(!BattleView::bubble_in_box(
            project,
            right,
            raised.0,
            &raised.1,
            Some(&looks),
            miss_box,
        ));
    }
}
