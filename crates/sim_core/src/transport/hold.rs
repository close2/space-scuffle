//! Shared holds: several structures of one owner opening on one cargo (plan
//! `2026-12-09-nydus-network` D-2, D-6; 5.0.14 `Flags PlayerHold`).
//!
//! # Responsibility
//! A carrier whose catalog spec names a hold ([`sim_types::TransportSpec::hold`]) is an *exit*
//! of that hold for its owner. This module answers, from the catalog and ownership alone, which
//! exits share a hold ([`SimWorld::same_hold`]) and which passengers a carrier's hold holds
//! ([`SimWorld::hold_passengers`]), and moves a dead exit's cargo to a surviving exit before
//! the reap ([`SimWorld::relink_hold_cargo`]); only a completed exit can receive it (Q0205 U-15).
//!
//! # How it fits
//! A passenger's `transport_carrier` stays the one authoritative fact that it is aboard: it
//! names the exit it entered by, or the exit it was re-linked to. The hold is a relation between
//! carriers derived from data, so no second authority exists. Every inverse transport query
//! (counts, room, load order, "carries anyone") reads through [`SimWorld::hold_passengers`];
//! for a carrier without a hold it is exactly the per-carrier filter it replaced.
//!
//! # Invariants
//! - The exits of hold `h` for player `p` are the **live** entities owned by `p` whose spec
//!   names `h`, completed or not. A dead exit is no longer one, so its passengers belong to no
//!   live exit until the re-link moves them.
//! - The re-link keeps each passenger's `boarding_seq`, so the hold's load order is unchanged.
//! - Validation lets a passenger link to an incomplete carrier only when that carrier is a hold
//!   exit; the re-link never creates such a link (Q0205 U-15 (b)), and admission refuses loading
//!   into or unloading from an incomplete exit.

use crate::{Entity, SimWorld, UnitCatalog};
use sim_types::{EntityId, HoldId, PlayerId};
use std::collections::BTreeMap;

/// The hold `entity` opens on and its owner, from its archetype's spec, alive or not; `None`
/// for an entity that is no exit of a shared hold. The catalog spec is the effective one for a
/// hold: validation forbids `ModifyTransport` on a hold carrier (D-1).
pub(crate) fn exit_hold(catalog: &UnitCatalog, entity: &Entity) -> Option<(PlayerId, HoldId)> {
    let hold = catalog
        .get(entity.unit_type_id)
        .ok()?
        .capabilities
        .transport
        .as_ref()?
        .hold?;
    Some((entity.owner, hold))
}

/// The hold the live entity `carrier` is an exit of, with its owner; `None` for a missing or
/// dead entity and for a carrier without a hold.
pub(crate) fn live_exit_hold(
    entities: &BTreeMap<EntityId, Entity>,
    catalog: &UnitCatalog,
    carrier: EntityId,
) -> Option<(PlayerId, HoldId)> {
    entities
        .get(&carrier)
        .filter(|entity| entity.is_alive())
        .and_then(|entity| exit_hold(catalog, entity))
}

/// The entities aboard `carrier`'s hold, dead ones awaiting reap included, in id order: those
/// linked to `carrier` itself, and, when `carrier` is a live hold exit, those linked to any live
/// exit of the same hold and owner (D-2).
// PERFORMANCE RATIONALE:
// Why: A carrier keeps no list of its passengers; the passenger's link is the sole authority,
//      so every inverse query scans, as the per-carrier filter it replaces did.
// What: One pass over the entity map; the hold key of a passenger's carrier is looked up only
//       for linked entities and only when `carrier` is a hold exit.
// Trade-off: O(N) per query with two map lookups per linked entity of a hold, instead of a
//            per-hold passenger list every load, unload, death and re-link would keep in step.
pub(crate) fn hold_passengers_in<'a>(
    entities: &'a BTreeMap<EntityId, Entity>,
    catalog: &'a UnitCatalog,
    carrier: EntityId,
) -> impl Iterator<Item = &'a Entity> + 'a {
    let key = live_exit_hold(entities, catalog, carrier);
    entities.values().filter(move |entity| {
        entity.transport_carrier().is_some_and(|link| {
            link == carrier
                || key.is_some_and(|key| live_exit_hold(entities, catalog, link) == Some(key))
        })
    })
}

impl SimWorld {
    /// Whether carriers `a` and `b` open on one cargo: they are the same entity, or both are
    /// live exits of one hold of one owner (plan `2026-12-09-nydus-network` D-2).
    pub(crate) fn same_hold(&self, a: EntityId, b: EntityId) -> bool {
        a == b
            || live_exit_hold(&self.entities, &self.catalog, a)
                .is_some_and(|key| live_exit_hold(&self.entities, &self.catalog, b) == Some(key))
    }

    /// The live exit of hold `key` that the hold's cargo passes to: the **completed** exit with the
    /// lowest id (D-6). An emerging exit never keeps the hold alive (Q0205 U-15 (b), plan
    /// Amendment 4), so with only emerging exits left the result is `None` and the cargo dies
    /// with the dead exit.
    pub(crate) fn hold_successor(&self, key: (PlayerId, HoldId)) -> Option<EntityId> {
        self.entities
            .values()
            .filter(|entity| {
                entity.is_alive()
                    && entity.is_completed
                    && !entity.is_loaded_in_transport()
                    && exit_hold(&self.catalog, entity) == Some(key)
            })
            .map(|entity| entity.id)
            .min()
    }

    /// The entities aboard `carrier`'s hold, dead ones awaiting reap included (see
    /// [`hold_passengers_in`]). For a carrier without a hold, its own passengers.
    pub(crate) fn hold_passengers(&self, carrier: EntityId) -> impl Iterator<Item = &Entity> {
        hold_passengers_in(&self.entities, &self.catalog, carrier)
    }

    /// Re-links the cargo of every dead hold exit to the hold's successor before the reap forms
    /// its death groups (D-6): dead exits in ascending id, each one's passengers, living and
    /// dead, moved to [`Self::hold_successor`] with their `boarding_seq` kept. A dead exit with
    /// no live exit left keeps its cargo, which then joins its death group (`cargo_death`) or is
    /// released around it (the release pass that runs next).
    // PERFORMANCE RATIONALE:
    // Why: Re-linking mutates entities, so neither the dead exits nor their passengers can be
    //      moved while scanning for them.
    // What: Collect the dead exits, then each one's passengers, into retained buffers.
    // Trade-off: An O(N) scan per reap plus one per dead exit, which is rare; no allocation once
    //            the buffers have grown.
    pub(super) fn relink_hold_cargo(&mut self) {
        let mut exits = std::mem::take(&mut self.transport.unloading);
        exits.clear();
        exits.extend(
            self.entities
                .values()
                .filter(|entity| !entity.is_alive() && exit_hold(&self.catalog, entity).is_some())
                .map(|entity| entity.id),
        );
        let mut passengers = std::mem::take(&mut self.economy.passengers);
        for &exit in &exits {
            let Some(key) = self
                .entities
                .get(&exit)
                .and_then(|entity| exit_hold(&self.catalog, entity))
            else {
                continue;
            };
            let Some(successor) = self.hold_successor(key) else {
                continue;
            };
            passengers.clear();
            passengers.extend(
                self.entities
                    .values()
                    .filter(|entity| entity.transport_carrier() == Some(exit))
                    .map(|entity| entity.id),
            );
            for passenger in &passengers {
                if let Some(entity) = self.entities.get_mut(passenger) {
                    entity.transport_carrier = Some(successor);
                }
            }
        }
        passengers.clear();
        self.economy.passengers = passengers;
        exits.clear();
        self.transport.unloading = exits;
    }
}

#[cfg(test)]
mod tests {
    use crate::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{EntityId, PlayerId, SimScalar, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A flat world with the shipped catalog and the two archetypes that open on one hold.
    fn world_with_exits() -> Result<(SimWorld, UnitTypeId, UnitTypeId), Box<dyn std::error::Error>>
    {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        let world = crate::test_support::world(map, 0x40_1D);
        let hold_of = |arch: &crate::UnitArchetype| {
            arch.capabilities
                .transport
                .as_ref()
                .and_then(|spec| spec.hold)
        };
        let mut exits = world
            .catalog
            .archetypes()
            .filter(|arch| hold_of(arch).is_some());
        let first = exits.next().ok_or("the shipped catalog has a hold exit")?;
        let second = exits
            .find(|arch| hold_of(arch) == hold_of(first))
            .ok_or("a second exit of the same hold")?;
        let (first, second) = (first.unit_type_id, second.unit_type_id);
        drop(exits);
        Ok((world, first, second))
    }

    fn kill(world: &mut SimWorld, id: EntityId) -> TestResult {
        world.entities.get_mut(&id).ok_or("spawned")?.hp = SimScalar::ZERO;
        Ok(())
    }

    /// D-2: two live exits of one owner share a hold; another owner's exit, a dead exit and a
    /// carrier compared with itself behave as the module docs say.
    #[test]
    fn same_hold_needs_one_owner_and_live_exits() -> TestResult {
        let (mut world, a_kind, b_kind) = world_with_exits()?;
        let a = world.spawn_structure(a_kind, PlayerId(0), 4, 4)?;
        let b = world.spawn_structure(b_kind, PlayerId(0), 20, 20)?;
        let foreign = world.spawn_structure(b_kind, PlayerId(1), 40, 40)?;
        assert!(world.same_hold(a, b));
        assert!(world.same_hold(a, a));
        assert!(!world.same_hold(a, foreign), "holds are per owner");
        kill(&mut world, b)?;
        assert!(!world.same_hold(a, b), "a dead exit is no longer one");
        assert!(
            world.same_hold(b, b),
            "a carrier always shares its own cargo"
        );
        Ok(())
    }

    /// D-6, Q0205 U-15 (b): the successor is the completed exit with the lowest id; an emerging
    /// exit and an exit of another owner never are.
    #[test]
    fn the_successor_is_completed_first_then_lowest_id() -> TestResult {
        let (mut world, a_kind, b_kind) = world_with_exits()?;
        let a = world.spawn_structure(a_kind, PlayerId(0), 4, 4)?;
        let emerging = world.spawn_structure(b_kind, PlayerId(0), 20, 20)?;
        let complete = world.spawn_structure(b_kind, PlayerId(0), 40, 40)?;
        world.spawn_structure(b_kind, PlayerId(1), 40, 4)?;
        world
            .entities
            .get_mut(&emerging)
            .ok_or("spawned")?
            .is_completed = false;
        let key = super::live_exit_hold(&world.entities, &world.catalog, a).ok_or("an exit")?;
        assert_eq!(world.hold_successor(key), Some(a));
        kill(&mut world, a)?;
        assert_eq!(
            world.hold_successor(key),
            Some(complete),
            "the completed exit, not the lower-id emerging one"
        );
        kill(&mut world, complete)?;
        assert_eq!(
            world.hold_successor(key),
            None,
            "an emerging exit is never a successor"
        );
        kill(&mut world, emerging)?;
        assert_eq!(world.hold_successor(key), None, "no exit is left");
        Ok(())
    }
}
