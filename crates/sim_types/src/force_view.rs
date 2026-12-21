//! What one player sees on the battlefield, in the simulation's own numbers.
//!
//! # Responsibility
//! Defines [`ForceView`]: the viewer's own units with their orders, the units of other players the
//! viewer is shown, and the enemy structures it remembers.
//!
//! # How it fits
//! The battlefield half of what a player may know; [`PlayerView`](crate::PlayerView) is the
//! interface half (bank, queues, options, fog). `sim_core` fills it through
//! `SimWorld::write_force_view`. A reader that must decide in fixed point, such as a computer
//! opponent, reads it instead of the global [`RenderSnapshot`](crate::RenderSnapshot), whose
//! numbers are presentation floats and whose units are not filtered by viewer.
//!
//! # Invariants
//! - Everything hidden from the viewer is absent by construction, as in `PlayerView`.
//! - No floats. Positions are world units on the map plane.
//! - Every list is sorted by entity ID, so equal worlds give equal views.
//! - Derived output: never hashed and never read back by the simulation.

use crate::commands::UnitOrder;
use crate::ids::{EntityId, PlayerId, Tick, UnitTypeId};
use crate::math::{SimScalar, SimVec2};
use serde::{Deserialize, Serialize};

/// One player's view of the units on the map at one executed tick.
///
/// Meant to be reused: the writer clears and refills it in place. A viewer outside the supported
/// player slots gets an empty record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForceView {
    /// Executed tick this view describes.
    pub tick: Tick,
    /// The player this view was written for.
    pub viewer: PlayerId,
    /// The viewer's living units and structures outside any carrier, by entity ID.
    pub own: Vec<OwnUnitView>,
    /// Living units and structures of other players the viewer is shown now, by entity ID.
    pub others: Vec<SeenUnitView>,
    /// Structures of other players the viewer was shown and does not see now, each as it last saw
    /// it, by entity ID. The structure may since have died or changed.
    pub remembered: Vec<SeenUnitView>,
}

/// One of the viewer's units or structures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts of a unit, read one at a time"
)]
pub struct OwnUnitView {
    /// The unit.
    pub entity: EntityId,
    /// Its catalog type.
    pub unit_type: UnitTypeId,
    /// Its centre, world units.
    pub position: SimVec2,
    /// Hit points and shields left, together.
    pub vitality: SimScalar,
    /// The order it is carrying out, `None` when it stands idle.
    pub order: Option<UnitOrder>,
    /// Whether it is finished: false for a foundation.
    pub completed: bool,
    /// Whether orders reach it: false while it is inside a structure or a foundation, morphing,
    /// warping in or forming.
    pub commandable: bool,
    /// Whether it is an unfinished structure that advances only while a builder works on it.
    pub needs_builder: bool,
    /// Whether it is a power user standing without power.
    pub unpowered: bool,
}

/// A unit or structure of another player, as the viewer sees or last saw it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenUnitView {
    /// The unit.
    pub entity: EntityId,
    /// Its owner.
    pub owner: PlayerId,
    /// Its catalog type.
    pub unit_type: UnitTypeId,
    /// Its centre, world units.
    pub position: SimVec2,
}

impl ForceView {
    /// Empties the record, keeping the capacity of every buffer.
    pub fn clear(&mut self) {
        self.tick = Tick::default();
        self.viewer = PlayerId::default();
        self.own.clear();
        self.others.clear();
        self.remembered.clear();
    }

    /// The viewer's unit `entity`, if the view lists it.
    #[must_use]
    pub fn own_unit(&self, entity: EntityId) -> Option<&OwnUnitView> {
        self.own
            .binary_search_by_key(&entity, |unit| unit.entity)
            .ok()
            .and_then(|index| self.own.get(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(id: u32) -> OwnUnitView {
        OwnUnitView {
            entity: EntityId(id),
            unit_type: UnitTypeId(1),
            position: SimVec2::default(),
            vitality: SimScalar::ONE,
            order: None,
            completed: true,
            commandable: true,
            needs_builder: false,
            unpowered: false,
        }
    }

    #[test]
    fn own_units_are_found_by_id_and_clearing_forgets_them() {
        let mut view = ForceView {
            own: vec![unit(2), unit(5), unit(9)],
            ..ForceView::default()
        };
        assert_eq!(
            view.own_unit(EntityId(5)).map(|unit| unit.entity),
            Some(EntityId(5))
        );
        assert_eq!(view.own_unit(EntityId(4)), None);
        view.clear();
        assert_eq!(view, ForceView::default());
    }
}
