//! The `Teleport` effect node: a unit moved at once to its cast's target point (plan
//! `2026-12-15-hellbat-archon-battlecruiser` D-8, V-9; 5.0.14 `CEffectTeleport`, the Hyperjump's
//! `HyperjumpTeleport` around its precursor).
//!
//! # Responsibility
//! Owns [`SimWorld::teleport_by_effect`]: the landing point of a teleport aimed at the context's
//! `cast_point`, and the move itself through `Entity::teleport_to`, the one path of every
//! instantaneous relocation.
//!
//! # How it fits
//! `effects::eval` enters a `Teleport` node and calls this with the unit the node names. The
//! placement search is the effect engine's own ([`SimWorld::first_valid_placement`], the rings a
//! teleport ability and an ability origin use), so the unit lands where its body fits for its
//! movement layer.
//!
//! # Invariants
//! - A point off the map is drawn onto the map only within `spawn_range`; beyond it, or when no
//!   place fits within `placement_range`, nothing moves.
//! - The unit's orders are left as they were (`ClearQueuedOrders 0`).

use crate::SimWorld;
use sim_types::{EffectContext, EntityId, SimScalar, SimVec2};

impl SimWorld {
    /// Moves `unit` to the `context`'s cast point (world units) as a teleport effect does (see the
    /// module docs): the point drawn onto the map within `spawn_range`, then the first place the
    /// unit's body fits within `placement_range` of it. A move publishes a teleport event of the
    /// context's ability, the cast whose tree ran the node (plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 32, N-32-1). Returns whether it moved; a
    /// context without a cast point moves nothing.
    pub(crate) fn teleport_by_effect(
        &mut self,
        unit: EntityId,
        context: &EffectContext,
        (placement_range, spawn_range): (SimScalar, SimScalar),
    ) -> bool {
        let Some(point) = context.cast_point else {
            return false;
        };
        let width = SimScalar::from_num(self.map.width());
        let height = SimScalar::from_num(self.map.height());
        let on_map = SimVec2::new(
            point.x.max(SimScalar::ZERO).min(width),
            point.y.max(SimScalar::ZERO).min(height),
        );
        if on_map.distance(point) > spawn_range {
            return false;
        }
        let Some(destination) = self.first_valid_placement(unit, on_map, placement_range) else {
            return false;
        };
        let Some(entity) = self.entities.get_mut(&unit) else {
            return false;
        };
        let from = entity.position;
        entity.teleport_to(destination);
        // Presentation only (plan `2026-11-05-sc2-deviation-fixes` Amendment 32, N-32-1).
        if let Ok(arch) = self.catalog.get(entity.unit_type_id) {
            self.pending_events
                .push(crate::world::presentation::teleport_event(
                    &self.map,
                    entity,
                    arch,
                    from,
                    context.ability,
                ));
        }
        true
    }
}
