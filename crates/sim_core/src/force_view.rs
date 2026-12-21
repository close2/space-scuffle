//! Writes what one player sees on the battlefield into a [`ForceView`].
//!
//! # Responsibility
//! The fixed-point, viewer-scoped list of units: the viewer's own with their orders, the shown
//! units of other players and the remembered enemy structures.
//!
//! # How it fits
//! The sibling of [`SimWorld::write_player_view`], for readers that decide rather than draw. It
//! judges sight by the same rule (`SimWorld::shown_to`) and remembered structures by the same
//! records, so the two views never disagree.
//!
//! # Invariants
//! - Takes `&self`: reading cannot change a checksum.
//! - Another player's unit is written only while it is shown to the viewer, and a remembered
//!   structure only at the pose the viewer last saw.

use crate::production::construction::Raising;
use crate::{Entity, SimWorld};
use sim_types::{ForceView, OwnUnitView, PlayerId, SeenUnitView, Tick};

impl SimWorld {
    /// Fills `out` with the units `viewer` may know of. Reads no hidden state and allocates only
    /// on growth.
    ///
    /// Everything in `out` is replaced. A viewer outside the player slots yields an empty view.
    pub fn write_force_view(&self, viewer: PlayerId, out: &mut ForceView) {
        out.clear();
        out.tick = Tick(self.current_tick);
        out.viewer = viewer;
        if viewer.slot().is_none() {
            return;
        }
        // Entity-ID order, so both lists are sorted.
        for entity in self.entities.values().filter(|entity| entity.is_alive()) {
            if entity.owner == viewer {
                if !entity.is_loaded_in_transport() {
                    out.own.push(self.own_unit_view(entity));
                }
            } else if entity.owner.slot().is_some()
                && !entity.is_hidden()
                && Self::shown_to(&self.map, &self.vision_maps, viewer, entity)
            {
                out.others.push(SeenUnitView {
                    entity: entity.id,
                    owner: entity.owner,
                    unit_type: entity.unit_type_id,
                    position: entity.position,
                });
            }
        }
        for record in self.presentation.remembered_structures_of(viewer) {
            let shown = out
                .others
                .binary_search_by_key(&record.structure, |unit| unit.entity)
                .is_ok();
            if !shown {
                out.remembered.push(SeenUnitView {
                    entity: record.structure,
                    owner: record.pose.owner,
                    unit_type: record.pose.unit_type,
                    position: record.pose.position,
                });
            }
        }
    }

    /// One of the viewer's own units as its [`OwnUnitView`].
    fn own_unit_view(&self, entity: &Entity) -> OwnUnitView {
        OwnUnitView {
            entity: entity.id,
            unit_type: entity.unit_type_id,
            position: entity.position,
            vitality: entity.hp + entity.shields,
            order: entity.order_queue.front().cloned(),
            completed: entity.is_completed,
            commandable: !entity.is_hidden()
                && entity.morph().is_none()
                && !entity.is_warping()
                && entity.merging_remaining().is_none(),
            needs_builder: entity
                .construction
                .is_some_and(|record| record.raising == Raising::Builders),
            unpowered: self.is_unpowered(entity.id),
        }
    }
}
