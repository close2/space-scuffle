//! Selecting many units at once.
//!
//! # Responsibility
//! Owns what tells a double click from two clicks ([`Clicks`]), the units of one type a double or
//! Ctrl click takes, the units the army key takes, and the order in which a box prefers what it
//! holds. What a unit is (a worker, a larva, army) is read from its archetype's capabilities,
//! never from its name.
//!
//! # Invariants
//! - The double-click time is real time, so it does not change with the game's speed or a pause.
//! - Nothing here runs without a click, a released box or the army key.

use std::time::Duration;

use bevy::prelude::*;
use sim_core::{SimWorld, UnitArchetype};
use sim_types::{BubbleRenderInstance, EntityId, PlayerId, Supply, UnitTypeId};

use super::BattleView;
use crate::battle_pipeline::commands::is_armed;
use crate::battle_selection::BattleSelection;
use crate::input_policy::{world_to_window, ViewportCoordinates};

/// Longest real time between the two clicks of a double click.
pub const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);

/// Farthest the second click of a double click may be from the first, in logical window pixels.
pub const DOUBLE_CLICK_PIXELS: f32 = 8.0;

/// A click on an own unit that a second one may follow.
#[derive(Debug, Clone, Copy)]
struct Click {
    at: Duration,
    position: Vec2,
    unit_type: UnitTypeId,
}

/// What this frame's clicks mean beyond the one unit they hit.
#[derive(Debug, Default)]
pub struct Clicks {
    last: Option<Click>,
    now: Duration,
    control: bool,
}

impl Clicks {
    /// Notes the frame's time, since start-up in real time, and whether Ctrl is held.
    pub(super) fn frame(&mut self, now: Duration, control: bool) {
        self.now = now;
        self.control = control;
    }

    /// Records a click at `position` on an own unit of type `unit_type`, or on anything else
    /// (`None`), and returns the type whose units the click selects together: with Ctrl held, or
    /// as the second click of a double click. The second unit need not be the first: a moving
    /// group can put a neighbour of the same type under the pointer.
    pub(super) fn all_of_type(
        &mut self,
        position: Vec2,
        unit_type: Option<UnitTypeId>,
    ) -> Option<UnitTypeId> {
        let now = self.now;
        let double = self.last.take().is_some_and(|before| {
            Some(before.unit_type) == unit_type
                && now.saturating_sub(before.at) <= DOUBLE_CLICK_TIME
                && before.position.distance(position) <= DOUBLE_CLICK_PIXELS
        });
        if double || self.control {
            return unit_type;
        }
        self.last = unit_type.map(|unit_type| Click {
            at: now,
            position,
            unit_type,
        });
        None
    }

    /// Forgets the last click, as after a box drag.
    pub(super) fn forget(&mut self) {
        self.last = None;
    }
}

/// The archetype of unit `id`.
pub(super) fn archetype_of(world: &SimWorld, id: EntityId) -> Option<&UnitArchetype> {
    let entity = world.entities.get(&id)?;
    world.catalog.get(entity.unit_type_id).ok()
}

/// Whether `id` is a larva, which a box takes only when it holds no other unit.
pub(super) fn is_larva(world: &SimWorld, id: EntityId) -> bool {
    archetype_of(world, id).is_some_and(|archetype| archetype.capabilities.larva_body.is_some())
}

/// Whether the army key takes a unit of `archetype`: it can move, gathers nothing, is no larva,
/// and, when it provides supply, carries a weapon. Structures, eggs and cocoons cannot move.
fn is_army(archetype: &UnitArchetype) -> bool {
    !archetype.is_immobile_by_default()
        && archetype.capabilities.harvester.is_none()
        && archetype.capabilities.larva_body.is_none()
        && (archetype.supply_provided == Supply::ZERO || is_armed(archetype))
}

impl BattleView<'_, '_> {
    /// `owner`'s shown units, wherever on the map they are.
    fn shown(&self, owner: PlayerId) -> impl Iterator<Item = (Vec3, &BubbleRenderInstance)> + '_ {
        self.bubbles
            .iter()
            .filter(move |(_, bubble, visibility)| visibility.get() && bubble.0.owner == owner)
            .map(|(transform, bubble, _)| (transform.translation(), &bubble.0))
    }

    /// `owner`'s units of type `unit_type` that the camera's view shows.
    pub(super) fn units_of_type_in_view(
        &self,
        world: &SimWorld,
        owner: PlayerId,
        unit_type: UnitTypeId,
    ) -> Vec<EntityId> {
        let Ok((camera, camera_transform)) = self.cameras.get_single() else {
            return Vec::new();
        };
        let Some(view) = ViewportCoordinates::from_camera(camera) else {
            return Vec::new();
        };
        let right = *camera_transform.right();
        let looks = self.raised_looks.as_deref();
        self.shown(owner)
            .filter(|(center, bubble)| {
                bubble.unit_type == unit_type
                    && Self::bubble_in_box(
                        |point| world_to_window(camera, camera_transform, point),
                        right,
                        *center,
                        bubble,
                        looks,
                        view.logical_rect,
                    )
                    && Self::can_pick(world, owner, bubble.entity_id, owner)
            })
            .map(|(_, bubble)| bubble.entity_id)
            .collect()
    }

    /// Replaces the selection with the local player's army, the whole map over, and returns `true`.
    /// Without one the selection stays.
    pub(super) fn select_army(&self, world: &SimWorld, selection: &mut BattleSelection) -> bool {
        let Some(owner) = self.owner() else {
            return false;
        };
        let mut army = self
            .shown(owner)
            .map(|(_, bubble)| bubble.entity_id)
            .filter(|&id| {
                archetype_of(world, id).is_some_and(is_army)
                    && Self::can_pick(world, owner, id, owner)
            })
            .peekable();
        let found = army.peek().is_some();
        if found {
            selection.clear();
            selection.extend(army);
        }
        found
    }
}
