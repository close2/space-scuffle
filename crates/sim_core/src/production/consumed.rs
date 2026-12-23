//! The consumed builder (plan `2026-12-10-faction-construction` D-4): a worker whose
//! `BuilderSpec` says `PeonRule::Consumed` (the Drone analogue's, 5.0.14 `PeonHide 1`,
//! `PeonKillFinish 1`) becomes the foundation it lays.
//!
//! # Responsibility
//! Owns the three moments of a consumed builder's life after its walk:
//! - **Laying** ([`SimWorld::lay_consumed_foundation`]): the foundation is laid raising itself,
//!   its record names the builder, and the builder is hidden at the site's centre with an empty
//!   queue and no supply. Its owner is told of the buildings queued behind, which go with it.
//! - **Completion** ([`SimWorld::remove_consumed_builder`]): the hidden builder leaves the world
//!   as a docking interceptor does, with no death, shatter or kill credit.
//! - **The reap** ([`SimWorld::release_consumed_builders`]): when its foundation is dead or
//!   gone, a builder whose record says `release` (a cancel) comes back out at the site's
//!   centre with its supply returned, even above the cap (Q0207 U-24); any other dies with it,
//!   credited to no one and with no look of its own (U-26).
//!
//! # How it fits
//! `construction`'s `step_build` walks a `Centre` builder onto its site and calls the laying
//! here; `finish_structure` calls the completion; `SimWorld::reap_dead_and_emit_shatter` runs
//! the reap hook beside `release_housed_harvesters`, before the dead are removed and the
//! footprint released (evidence V-3). While inside, the unit is hidden
//! (`Entity::is_hidden`): nothing acquires, targets, finds or commands it, it takes no part in
//! movement, and its upkeep runs as any living unit's, so it regenerates (U-25).
//!
//! # Invariants
//! - The supply ledger stays exact with no new term: the hidden unit's `captured_supply_used`
//!   is zero, and the owner's `supply_used` fell by what it held when it went in. A release
//!   restores both by the archetype's `supply_cost`.
//! - A unit is inside at most one foundation, and that foundation's record names it.
//! - Every pass walks entities in id order, so the outcome is independent of the movement
//!   order.

use super::construction::{BuildRejection, ConsumedBuilder, Raising};
use super::ProductionInvariant;
use crate::economy::{Footprint, TaskEventKind};
use crate::SimWorld;
use sim_types::{AnimState, EntityId, PlayerId, SimScalar, SimVec2, Supply, UnitTypeId};

impl SimWorld {
    /// Lays `structure_type` on `site` for `owner` with builder `id`, which becomes the
    /// foundation (D-4 steps 1 to 4). The site and the payment were checked by the caller with
    /// `Knowledge::Full`. On a failure nothing changes and the order ends with
    /// `BuildAbandoned`.
    pub(crate) fn lay_consumed_foundation(
        &mut self,
        id: EntityId,
        structure_type: UnitTypeId,
        owner: PlayerId,
        site: Footprint,
    ) {
        let held = self.entities.get(&id).and_then(|actor| {
            let slot = actor.supply_owner().slot()?;
            let held = actor.captured_supply_used;
            self.player_resources[slot]
                .supply_used
                .checked_sub(held)
                .map(|_| (slot, held))
        });
        let Some((slot, held)) = held else {
            let source = ProductionInvariant::EntityState {
                entity: id,
                reason: "consumed builder's supply is not in its owner's ledger",
            };
            self.report_production_failure(source.clone());
            self.give_up_site(id, site, TaskEventKind::BuildAbandoned(source.into()));
            return;
        };
        let foundation = match self.place_foundation(structure_type, owner, site, Raising::Itself) {
            Ok(foundation) => foundation,
            Err(reason) => {
                if let BuildRejection::Invariant(source) = &reason {
                    self.report_production_failure(source.clone());
                }
                self.give_up_site(id, site, TaskEventKind::BuildAbandoned(reason));
                return;
            }
        };
        if let Some(record) = self
            .entities
            .get_mut(&foundation)
            .and_then(|entity| entity.construction.as_mut())
        {
            record.consumed_builder = Some(ConsumedBuilder {
                unit: id,
                release: false,
            });
        }
        self.report_consumed_builder(id);
        if let Some(actor) = self.entities.get_mut(&id) {
            // 5.0.14's Drone stops existing as a commandable unit: its queue goes, and with it
            // any order queued behind the `Build` (P-8). Its work is cleared as a passenger's.
            actor.inside_foundation = Some(foundation);
            actor.position = site.centre();
            actor.velocity = SimVec2::ZERO;
            actor.order_queue.clear();
            actor.abandon_task_leg();
            actor.is_holding_position = false;
            actor.current_target = None;
            actor.weapon_target = None;
            actor.movement.restart();
            actor.current_anim = AnimState::Idle;
            actor.captured_supply_used = Supply::ZERO;
        }
        self.tracked_targets.release(id);
        // Checked above against the same ledger; laying a foundation takes no supply.
        match self.player_resources[slot].supply_used.checked_sub(held) {
            Some(used) => self.player_resources[slot].supply_used = used,
            None => self.report_production_failure(ProductionInvariant::Arithmetic {
                operation: "consumed builder supply",
            }),
        }
    }

    /// Removes the builder hidden inside a foundation that has just completed (D-4, 5.0.14
    /// `PeonKillFinish`): a plain removal, as a docking interceptor leaves the world
    /// (`hangar::launch`, evidence V-3), with no death event, shatter or kill credit. Its
    /// captured supply is zero, so the ledger is unchanged.
    pub(crate) fn remove_consumed_builder(&mut self, builder: ConsumedBuilder) {
        if self.entities.remove(&builder.unit).is_none() {
            return;
        }
        // As the reap does: a turret tracks no unit that has left the world.
        if !self.tracked_targets.is_empty() {
            let entities = &self.entities;
            self.tracked_targets
                .retain_units(|unit| entities.contains_key(&unit));
        }
    }

    /// Reap phase: settles every unit hidden inside a foundation that is dead or gone, in
    /// entity-ID order, before the dead are removed and the footprint released (D-4, evidence
    /// V-3). A cancelled foundation's builder comes out idle at the site's centre with its
    /// supply returned, above the cap if need be (Q0207 U-24); a destroyed one's dies on this
    /// tick, hidden, so it is reaped with no shatter of its own and credited to no one (U-26).
    // PERFORMANCE RATIONALE:
    // Why: The settled units cannot be changed while the entities are iterated, and a fresh
    //      list each tick would allocate.
    // What: One pass over the entities fills a retained list, then each listed unit is
    //      settled; a tick with no hidden builder whose foundation fell writes nothing.
    // Trade-off: An O(N) scan of the entities each tick, the cost `release_housed_harvesters`
    //      already pays, and the list's high-water capacity.
    pub(crate) fn release_consumed_builders(&mut self) {
        let mut settled = std::mem::take(&mut self.economy.consumed);
        settled.clear();
        settled.extend(self.entities.values().filter_map(|actor| {
            let foundation = actor.inside_foundation?;
            let standing = self
                .entities
                .get(&foundation)
                .is_some_and(crate::entity::Entity::is_alive);
            (!standing).then_some(actor.id)
        }));
        for &id in &settled {
            self.settle_consumed_builder(id);
        }
        self.economy.consumed = settled;
    }

    /// Settles builder `id`, whose foundation is dead or gone: released when the foundation's
    /// record names it with `release` set, killed otherwise.
    fn settle_consumed_builder(&mut self, id: EntityId) {
        let Some(foundation) = self
            .entities
            .get(&id)
            .and_then(|actor| actor.inside_foundation)
        else {
            return;
        };
        let released_at = self.entities.get(&foundation).and_then(|entity| {
            let builder = entity.construction?.consumed_builder?;
            (builder.unit == id && builder.release).then_some(entity.position)
        });
        match released_at {
            Some(centre) => self.release_consumed_builder(id, centre),
            None => {
                if let Some(actor) = self.entities.get_mut(&id) {
                    actor.hp = SimScalar::ZERO;
                }
            }
        }
    }

    /// Brings builder `id` out of its cancelled foundation at `centre`, the site's centre, idle
    /// with an empty queue, and returns its supply to its owner's ledger even above the cap
    /// (Q0207 U-24, the extractor trick). The footprint is still held here and is released by
    /// this same reap, before the next movement phase.
    fn release_consumed_builder(&mut self, id: EntityId, centre: SimVec2) {
        let returned = self.entities.get(&id).and_then(|actor| {
            let cost = self.catalog.get(actor.unit_type_id).ok()?.supply_cost;
            let slot = actor.supply_owner().slot()?;
            let used = self.player_resources[slot].supply_used.checked_add(cost)?;
            Some((slot, cost, used))
        });
        let Some((slot, cost, used)) = returned else {
            self.report_production_failure(ProductionInvariant::EntityState {
                entity: id,
                reason: "a released builder's supply cannot return to its owner's ledger",
            });
            return;
        };
        self.player_resources[slot].supply_used = used;
        if let Some(actor) = self.entities.get_mut(&id) {
            actor.inside_foundation = None;
            actor.position = centre;
            actor.velocity = SimVec2::ZERO;
            actor.current_anim = AnimState::Idle;
            actor.captured_supply_used = cost;
        }
    }
}
