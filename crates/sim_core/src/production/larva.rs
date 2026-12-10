//! Eggs: training a unit from a spawner's larva, and hatching it (plan
//! `2026-12-02-morphs-larva-warpin-power` D-9 and Amendment 1; 5.0.14 `LarvaTrain`, a
//! `CAbilTrain` with `MorphUnit Egg`, `KillOnCancel`, `KillOnFinish` and `WaitForFood 0`).
//!
//! # Responsibility
//! A larva's products are its archetype's morphs that hatch (a [`sim_types::MorphSpec`] with a
//! `hatch_range`, through the egg as cocoon). Two parts of the egg's life live here; the rest is
//! the unit morph's (`super::morph`):
//! - **Admission from the spawner** ([`SimWorld::admit_larva_product`]): `UnitOrder::Produce`
//!   given to a selection holding a spawner whose larva hatch into the product consumes the
//!   lowest-id standing larva of the first such spawner, in selection order, that has one; the
//!   larva is admitted to the morph exactly as `UnitOrder::Morph` given to that larva alone would
//!   be (a larva may also be given `UnitOrder::Morph` directly). The cost and supply are charged
//!   at once and refused, never waited for.
//! - **Hatching** ([`SimWorld::hatch_eggs`]): when an egg's morph ends, the egg leaves the world
//!   without a death and its spec's `count` products (two Zergling analogues from one egg, plan
//!   `2026-12-05-half-unit-supply` D-6) are created as new units, with consecutive ids, at the
//!   first free places within the spec's hatch range of the egg, each avoiding those before it
//!   (the production spawn transaction, which moves the egg's supply into the units), and take
//!   the rally of the egg's spawner when that still stands. An egg short of a free place for any
//!   of them stays, creates none, and tries again on the next update.
//!
//! Cancelling an egg is the unit morph's cancel: the spec's 100 % refund and `cancel_kills`
//! (Amendment 1, D-9).
//!
//! # How it fits
//! `SimWorld::queue_production_prevalidated` asks [`SimWorld::admit_larva_product`] first, so a
//! larva product never reaches the structure queues; [`SimWorld::advance_morphs`] notes every
//! egg whose countdown ended and calls [`SimWorld::hatch_eggs`] after its walk. The larva phase
//! (`crate::larva`) owns the spawner's list of standing larva. No code names a unit (charter
//! §3.3).
//!
//! # Invariants
//! - A refusal changes nothing (the morph's admission writes nothing until every check has
//!   passed).
//! - A hatch keeps the supply ledger: the first product releases exactly what the egg held (its
//!   own captured supply plus the morph's increment), every product captures its row's supply
//!   cost, and the egg's provider contribution leaves with it.

use super::{
    PreparedSpawn, ProductionAdmissionError, ProductionInvariant, ProductionItem, ProductionJob,
    ProductionReceipt, STANDARD_SUPPLY_CAP,
};
use crate::economy::GameCommandError;
use crate::world::spawns::SpawnOccupancy;
use crate::SimWorld;
use sim_types::{EntityId, PlayerId, Supply, UnitTypeId};

impl SimWorld {
    /// Admits `UnitOrder::Produce { unit_type: product }` through larva when a recipient is a
    /// spawner whose larva hatch into `product` (D-9); `None` when none is, so the structure
    /// queues admit the command instead.
    pub(super) fn admit_larva_product(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
    ) -> Option<Result<ProductionReceipt, ProductionAdmissionError>> {
        let first = recipients
            .iter()
            .copied()
            .find(|&id| self.spawner_hatches(id, product))?;
        let result = self.admit_from_larva(player, recipients, product, first);
        if let Err(ProductionAdmissionError::Invariant(source)) = &result {
            self.report_production_failure(source.clone());
        }
        Some(result)
    }

    /// Whether `id`'s archetype spawns larva whose archetype hatches into `product`.
    fn spawner_hatches(&self, id: EntityId, product: UnitTypeId) -> bool {
        let Some(spec) = self
            .entities
            .get(&id)
            .and_then(|e| self.catalog.get(e.unit_type_id).ok())
            .and_then(|arch| arch.capabilities.larva.as_ref())
        else {
            return false;
        };
        self.catalog.get(spec.larva).is_ok_and(|larva| {
            self.catalog
                .morph_spec(larva, product)
                .is_some_and(|morph| morph.hatch_range.is_some())
        })
    }

    /// The admission behind [`Self::admit_larva_product`]: the selection is checked as for any
    /// production command; the larva is the lowest-id standing larva of the first completed,
    /// living spawner in selection order that has one; its morph is admitted alone.
    fn admit_from_larva(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
        first: EntityId,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        // The selection's own refusals (missing, carried, foreign, dead), as for any producer.
        self.select_producer(player, recipients, |_| Ok(false))?;
        let larva = recipients
            .iter()
            .copied()
            .filter(|&id| {
                self.spawner_hatches(id, product)
                    && self
                        .entities
                        .get(&id)
                        .is_some_and(|e| e.is_completed && e.is_alive())
            })
            .find_map(|id| self.lowest_standing_larva(id))
            .ok_or(ProductionAdmissionError::NoLarva(first))?;
        match self.admit_morph(player, &[larva], product) {
            Ok(_) => {}
            Err(GameCommandError::Morph(refusal)) => {
                return Err(ProductionAdmissionError::Larva(refusal));
            }
            Err(GameCommandError::Invariant(source)) => return Err(source.into()),
            Err(_) => {
                return Err(ProductionInvariant::EntityState {
                    entity: larva,
                    reason: "a standing larva was refused as its own owner's recipient",
                }
                .into())
            }
        }
        let progress = self.entities.get(&larva).and_then(|egg| egg.morph).ok_or(
            ProductionInvariant::EntityState {
                entity: larva,
                reason: "an admitted larva holds no morph",
            },
        )?;
        let ticks = self
            .catalog
            .get(progress.source)
            .ok()
            .and_then(|source| self.catalog.morph_spec(source, product))
            .map_or(1, sim_types::MorphSpec::whole_ticks);
        Ok(ProductionReceipt {
            producer: larva,
            job: ProductionJob {
                item: ProductionItem::Unit(product),
                remaining_ticks: ticks,
                total_ticks: ticks,
                reserved_supply: progress.supply_delta,
                in_production: true,
                paid_minerals: progress.paid_minerals,
                paid_gas: progress.paid_gas,
            },
        })
    }

    /// Whether the morph `progress` of an egg ends by hatching (its spec has a hatch range).
    pub(super) fn hatches(catalog: &crate::UnitCatalog, progress: &super::MorphProgress) -> bool {
        catalog
            .get(progress.source)
            .ok()
            .and_then(|source| catalog.morph_spec(source, progress.target))
            .is_some_and(|spec| spec.hatch_range.is_some())
    }

    /// Hatches every egg of `eggs` (in entity order) whose morph has ended (D-9); an egg with no
    /// free place waits for the next update. Corrupt state is reported and leaves the egg.
    pub(super) fn hatch_eggs(&mut self, eggs: &[EntityId]) {
        for &egg in eggs {
            if let Err(error) = self.hatch_egg(egg) {
                self.report_production_failure(error);
            }
        }
    }

    /// Hatches `id`: creates its spec's `count` products at the first free places within the
    /// hatch range, each avoiding the ones before it, removes the egg without a death, and gives
    /// every product its spawner's rally. Atomic (plan `2026-12-05-half-unit-supply` D-6): when a
    /// place is missing nothing changes and the egg waits. Returns whether it hatched.
    fn hatch_egg(&mut self, id: EntityId) -> Result<bool, ProductionInvariant> {
        let state = |reason| ProductionInvariant::EntityState { entity: id, reason };
        let egg = self
            .entities
            .get(&id)
            .ok_or_else(|| state("a hatching egg disappeared"))?;
        let progress = egg
            .morph
            .ok_or_else(|| state("a hatching egg holds no morph"))?;
        // The egg's reservation is its paying owner's, so are its products (plan
        // `2026-12-08-control-spells` D-7; the owner for every uncontrolled egg).
        let (owner, position, heading) = (egg.supply_owner(), egg.position, egg.heading);
        let spawner = egg.larva_of.map(|link| link.spawner);
        let provided = egg.captured_supply_provided;
        // The first product releases the egg's whole reservation; each captures its own cost.
        let reserved = egg
            .captured_supply_used
            .checked_add(progress.supply_delta)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "hatch supply",
            })?;
        let (range, count) = self
            .catalog
            .get(progress.source)
            .ok()
            .and_then(|source| self.catalog.morph_spec(source, progress.target))
            .and_then(|spec| spec.hatch_range.map(|range| (range, spec.count)))
            .ok_or(ProductionInvariant::InvalidDefinition {
                unit_type: progress.source,
                field: "morphs.hatch_range",
            })?;
        let mut occupancy = SpawnOccupancy::default();
        let mut products: Vec<PreparedSpawn> = Vec::with_capacity(usize::from(count));
        for index in 0..count {
            let mut prepared = if index == 0 {
                let mut first = self.prepare_spawn(progress.target, owner, position, reserved)?;
                // The egg's provider contribution leaves with it.
                first.economy.supply_provided_total = first
                    .economy
                    .supply_provided_total
                    .checked_sub(provided)
                    .ok_or(ProductionInvariant::Arithmetic {
                        operation: "hatch provider total",
                    })?;
                first.economy.supply_max =
                    first.economy.supply_provided_total.min(STANDARD_SUPPLY_CAP);
                first
            } else {
                self.prepare_spawn_after(
                    products.last(),
                    progress.target,
                    owner,
                    position,
                    Supply::ZERO,
                )?
            };
            let Some(place) =
                self.spawn_place(&mut occupancy, &prepared.entity, position, range)?
            else {
                return Ok(false);
            };
            prepared.entity.position = place;
            prepared.entity.pos_at_tick_start = place;
            prepared.entity.heading = heading;
            self.reserve_place(&mut occupancy, &prepared.entity, place)?;
            products.push(prepared);
        }
        // Every fallible step is done: the egg leaves without a death (D-4) and the products take
        // its place in one commit, in id order.
        self.entities.remove(&id);
        // As the reap does: no turret tracks a unit that has left the world.
        if !self.tracked_targets.is_empty() {
            let entities = &self.entities;
            self.tracked_targets
                .retain_units(|unit| entities.contains_key(&unit));
        }
        let rally_from = spawner.filter(|&spawner| {
            self.entities
                .get(&spawner)
                .is_some_and(|s| s.is_alive() && s.owner == owner)
        });
        for prepared in products {
            let child = self.commit_placed_spawn(&occupancy, prepared);
            if let Some(spawner) = rally_from {
                // The new unit takes its spawner's rally in this tick (D-9).
                self.give_rally_order(spawner, child);
            }
        }
        Ok(true)
    }
}
