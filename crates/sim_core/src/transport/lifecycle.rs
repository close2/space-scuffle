//! Atomic death groups for carriers and their direct passengers.
//!
//! A dead exit of a shared hold first re-links its cargo to a surviving exit of the hold (plan
//! `2026-12-09-nydus-network` D-6). A dead carrier whose transport has no `CargoDeath` then
//! sets its living passengers down around it (plan `2026-12-07-transport-unload-cadence`
//! Amendment 1, D-A10); only those with no ground join its death group.
//!
//! Topology and captured supply validate before any group. A group stages every
//! member's release through the production ledger formula, removes its sole possible
//! foundation, then commits membership/economy without another fallible operation.
//! Local preparation failure leaves that group unchanged and permits unrelated roots.
//! Each committed member's death spawn is queued just before it leaves the entity map (plan
//! `2026-12-01-death-spawns-and-hangar-commands` D-3), so a retried group queues nothing twice.

use crate::production::ProductionInvariant;
use crate::{PlayerResources, SimWorld};
use sim_types::{
    CombatEventVisual, EntityId, PlayerId, PlayerSlot, SimScalar, SimVec2, UnitTypeId,
};

struct PreparedDeathGroup {
    economy: PlayerResources,
    owner: PlayerId,
    /// `owner`'s slot, proven while preparing, so the commit writes without a lookup.
    slot: PlayerSlot,
    foundation: bool,
    shatter: Option<(SimVec2, SimScalar, UnitTypeId)>,
}

impl SimWorld {
    pub(crate) fn reap_transport_groups(&mut self) {
        if let Err(source) = self.validate_transport_links() {
            self.report_transport_invariant(source);
            return;
        }
        if let Err(source) = self.validate_supply_ledger() {
            self.report_production_failure(source);
            return;
        }
        // A dead exit of a shared hold first passes its cargo to a surviving exit (plan
        // `2026-12-09-nydus-network` D-6); what is left belongs to carriers that died last.
        self.relink_hold_cargo();
        // A carrier without `CargoDeath` sets its cargo down before its death group forms
        // (plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A10).
        self.release_cargo_of_dead_carriers();

        // PERFORMANCE RATIONALE:
        // Why: An inverse scan for each dead carrier makes a crowded reap quadratic.
        // What: Retain one (root, member) buffer, fill with BTreeMap lookups and sort
        //       once so each death group occupies a contiguous ID-ordered slice.
        // Trade-off: O(N log N) preparation and high-water capacity growth; no clone
        //            of entities or duplicated authoritative passenger collection.
        let mut members = std::mem::take(&mut self.transport.death_members);
        members.clear();
        for (&id, actor) in &self.entities {
            let dying_carrier = actor.transport_carrier().filter(|carrier| {
                self.entities
                    .get(carrier)
                    .is_some_and(|source| !source.is_alive())
            });
            if let Some(root) = dying_carrier {
                members.push((root, id));
            } else if !actor.is_alive() {
                members.push((id, id));
            }
        }
        members.sort_unstable();
        let mut start = 0;
        while start < members.len() {
            let root = members[start].0;
            let mut end = start + 1;
            while end < members.len() && members[end].0 == root {
                end += 1;
            }
            match self.prepare_death_group(root, &members[start..end]) {
                Ok(prepared) => {
                    // Only a root can be a foundation: graph validation forbids
                    // foundation passengers. The complete footprint was prepared.
                    // No domain operation after this removal can return an error.
                    if prepared.foundation && self.map.remove_structure(root).is_err() {
                        self.report_production_failure(ProductionInvariant::EntityState {
                            entity: root,
                            reason: "prepared death-group foundation disappeared",
                        });
                        start = end;
                        continue;
                    }
                    if prepared.foundation && self.falls_to_damage(root) {
                        self.match_state.note_progress(self.current_tick);
                    }
                    for &(_, id) in &members[start..end] {
                        // Every member removed here dies, so its death spawn is queued first
                        // (plan `2026-12-01-death-spawns-and-hangar-commands` D-3).
                        self.queue_death_spawn(id);
                        // Its owner hears of the buildings it will now not raise.
                        self.report_lost_builder(id);
                        // A member killed by this tick's damage is gone before the snapshot
                        // lists the tick's struck entities, so it is noted here (plan
                        // `2026-12-02-small-fixes-round` N-3).
                        if self
                            .entities
                            .get(&id)
                            .is_some_and(|member| member.ticks_since_last_damage == 0)
                        {
                            self.presentation.record_struck_reaped(id);
                        }
                        // Exclusive access preserves every prepared member until commit.
                        self.entities.remove(&id);
                    }
                    self.player_resources[prepared.slot] = prepared.economy;
                    if prepared.foundation {
                        self.pathfinder.recompute_clearance(&self.map);
                    }
                    if let Some((position, radius, unit_type)) = prepared.shatter {
                        self.pending_events.push(CombatEventVisual::BubbleShatter {
                            pos: [
                                position.x.to_f32(),
                                position.y.to_f32(),
                                self.map.terrain_altitude_at(position),
                            ],
                            radius: radius.to_f32(),
                            is_dome: prepared.foundation,
                            owner: prepared.owner,
                            unit_type,
                        });
                    }
                }
                Err(source) => self.report_production_failure(source),
            }
            start = end;
        }
        members.clear();
        self.transport.death_members = members;
    }

    /// Whether the dead structure `id` was destroyed, for the match's progress
    /// ([`crate::match_state`]): damage struck it this tick, and its row counts. One that its owner
    /// cancelled or salvaged died without damage.
    fn falls_to_damage(&self, id: EntityId) -> bool {
        self.entities.get(&id).is_some_and(|structure| {
            structure.ticks_since_last_damage == 0
                && self
                    .catalog
                    .get(structure.unit_type_id)
                    .is_ok_and(|arch| !arch.capabilities.ignored_for_defeat)
        })
    }

    fn prepare_death_group(
        &self,
        root: EntityId,
        members: &[(EntityId, EntityId)],
    ) -> Result<PreparedDeathGroup, ProductionInvariant> {
        let source = self
            .entities
            .get(&root)
            .ok_or(ProductionInvariant::EntityState {
                entity: root,
                reason: "death-group root is missing",
            })?;
        // The release goes to the ledger that counts the unit (plan `2026-12-08-control-spells`
        // D-7: a controlled unit refunds its own owner).
        let owner = source.supply_owner();
        let slot = owner
            .slot()
            .ok_or(ProductionInvariant::InvalidPlayer { player: owner })?;
        let mut economy = self.player_resources[slot];
        let mut foundation = false;
        let mut root_radius = SimScalar::ZERO;
        for &(_, id) in members {
            let actor = self
                .entities
                .get(&id)
                .ok_or(ProductionInvariant::EntityState {
                    entity: id,
                    reason: "death-group member is missing",
                })?;
            if actor.supply_owner() != owner {
                return Err(ProductionInvariant::EntityState {
                    entity: id,
                    reason: "death-group owners differ",
                });
            }
            let (released, is_foundation, radius) =
                self.prepare_reap_with_resources(id, economy)?;
            economy = released;
            if id == root {
                foundation = is_foundation;
                root_radius = radius;
            }
        }
        Ok(PreparedDeathGroup {
            economy,
            owner,
            slot,
            foundation,
            // A unit hidden inside its foundation dies with no look of its own (plan
            // `2026-12-10-faction-construction` D-4, Q0207 U-26): the foundation's shatters.
            shatter: (!source.is_loaded_in_transport() && !source.is_inside_foundation())
                .then_some((source.position, root_radius, source.unit_type_id)),
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use crate::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{CombatEventVisual, PlayerId, ShapeKind, SimScalar};

    /// R-15 (plan `2026-11-18-structure-radius` D-6): a dying 3×3 dome whose radius is 1.8125
    /// shatters at its drawn radius 1.5, half its footprint, not at its radius.
    #[test]
    fn a_dying_structure_shatters_at_its_drawn_radius() {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world: SimWorld = crate::test_support::world(map, 0x0B_135);
        let dome = world
            .catalog
            .archetypes()
            .find(|arch| {
                matches!(
                    arch.shape,
                    ShapeKind::BuildingDome {
                        footprint_w: 3,
                        footprint_h: 3,
                        ..
                    }
                )
            })
            .map(|arch| arch.unit_type_id)
            .expect("the shipped catalog has a 3x3 structure");
        world
            .catalog
            .get_mut(dome)
            .expect("the dome's archetype")
            .collision_radius = SimScalar::from_num(1.8125);
        let structure = world
            .spawn_structure(dome, PlayerId(0), 8, 8)
            .expect("open ground");
        world.pending_events.clear();
        world.entities.get_mut(&structure).expect("spawned").hp = SimScalar::ZERO;
        world.reap_dead_and_emit_shatter();
        let shatters: Vec<_> = world
            .pending_events
            .iter()
            .filter_map(|event| match event {
                CombatEventVisual::BubbleShatter {
                    radius, is_dome, ..
                } => Some((*radius, *is_dome)),
                _ => None,
            })
            .collect();
        assert_eq!(shatters, [(1.5, true)]);
    }
}
