//! Queue countdown, completion, cancellation and death transaction preparation.
//!
//! A ready front remains registered until a legal child is committed. Dead entities
//! retain ledger contributions until validated reap; no refund or resurrection occurs.
//! Cancelling is the one voluntary exit from a queue: it returns the job's exact payment.
//! Only the front job is ever in production, and only it holds supply: a front job that has
//! not started takes its supply on the update it first counts down, and waits there, publishing
//! `ProductionBlock::SupplyWait`, while it does not fit (plan `2026-11-23-production-queue` D-1,
//! D-2). A job that has not started has not counted down and holds no supply; a queue that
//! breaks any of this is an invariant failure. A tick counts a job down by the producer's rate
//! (`StatusModifiers::production_rate_factor`), exactly over the queue ([`count_down`]).
//! Producers start in `EntityId` order, which decides who takes the last supply.

use super::{
    CancelledJob, ProductionBlock, ProductionInvariant, ProductionItem, ProductionJob,
    STANDARD_SUPPLY_CAP,
};
use crate::{PlayerResources, SimWorld, SimulationDiagnostic};
use sim_types::{EntityId, ShapeKind, SimScalar, Supply, Tick, UnitTypeId};

impl SimWorld {
    pub(crate) fn advance_production(&mut self) {
        self.production.blocks.clear();
        self.production.ready.clear();
        if let Err(error) = self.validate_supply_ledger() {
            self.report_production_failure(error);
            return;
        }
        for entity in self.entities.values_mut() {
            if !entity.is_alive() || !entity.is_completed {
                continue;
            }
            if entity.production_queue.is_empty() {
                // An idle producer keeps no fraction for later.
                entity.production_credit = SimScalar::ZERO;
                continue;
            }
            // An unpowered producer's front job stands: it neither starts nor counts down, and
            // resumes where it stood once power returns (plan
            // `2026-12-02-morphs-larva-warpin-power` D-12; 5.0.14 `PowerUserQueue`
            // `DisableAbils`).
            if self.power.is_unpowered(entity.id) {
                continue;
            }
            if let Err(source) = entity
                .production_queue
                .front()
                .ok_or(ProductionInvariant::EntityState {
                    entity: entity.id,
                    reason: "production source has no front job",
                })
                .and_then(|job| {
                    validate_job_source(
                        &self.catalog,
                        &self.upgrade_catalog,
                        &self.map,
                        entity,
                        job,
                    )
                })
                .and_then(|()| validate_queue_states(entity))
            {
                self.tick_diagnostics
                    .push(SimulationDiagnostic::ProductionInvariant {
                        tick: Tick(self.current_tick),
                        source,
                    });
                continue;
            }
            let producer = entity.id;
            // The ledger was validated above, so every supply owner is a player slot; a
            // controlled unit's jobs stay its paying owner's (plan `2026-12-08-control-spells`
            // D-7).
            let Some(slot) = entity.supply_owner().slot() else {
                continue;
            };
            let rate = entity.status_modifiers().production_rate_factor;
            let mut credit = entity.production_credit;
            let job = match start_front_job(&self.catalog, &mut self.player_resources[slot], entity)
            {
                Ok(Some(job)) => job,
                Ok(None) => {
                    self.production
                        .blocks
                        .push(ProductionBlock::SupplyWait { producer });
                    continue;
                }
                Err(source) => {
                    self.tick_diagnostics
                        .push(SimulationDiagnostic::ProductionInvariant {
                            tick: Tick(self.current_tick),
                            source,
                        });
                    continue;
                }
            };
            count_down(job, &mut credit, rate);
            let ready = job.remaining_ticks == 0;
            entity.production_credit = credit;
            self.match_state.note_progress(self.current_tick);
            if ready {
                self.production.ready.push(producer);
            }
        }
    }

    pub(crate) fn complete_production(&mut self) {
        if self.production.ready.is_empty() {
            return;
        }
        if let Err(error) = self.rebuild_production_occupancy() {
            self.report_production_failure(error);
            return;
        }
        for index in 0..self.production.ready.len() {
            let producer = self.production.ready[index];
            let Some(entity) = self
                .entities
                .get(&producer)
                .filter(|e| e.is_alive() && e.is_completed)
            else {
                continue;
            };
            let Some(job) = entity.production_queue.front().copied() else {
                continue;
            };
            // The job's reservation is its paying owner's, so is what it makes (plan
            // `2026-12-08-control-spells` D-7; equal to the owner for every uncontrolled unit).
            let owner = entity.supply_owner();
            let product = match job.item {
                ProductionItem::Unit(product) => product,
                ProductionItem::Research(upgrade) => {
                    self.complete_research(producer, owner, upgrade, &job);
                    continue;
                }
                ProductionItem::Morph(_) => {
                    self.complete_structure_morph(producer, &job);
                    continue;
                }
            };
            let result = self
                .production_exit(producer, product)
                .and_then(|position| {
                    position
                        .map(|pos| self.prepare_spawn(product, owner, pos, job.reserved_supply))
                        .transpose()
                });
            match result {
                Ok(Some(prepared)) => {
                    let position = prepared.entity.position;
                    let radius = prepared.radius;
                    let Some(source) = self.entities.get_mut(&producer) else {
                        self.report_production_failure(ProductionInvariant::EntityState {
                            entity: producer,
                            reason: "validated producer disappeared before completion commit",
                        });
                        continue;
                    };
                    if source.production_queue.front() != Some(&job) {
                        self.report_production_failure(ProductionInvariant::EntityState {
                            entity: producer,
                            reason: "validated front changed before completion commit",
                        });
                        continue;
                    }
                    // All fallible preparation is complete. Pop and insertion are one
                    // exclusive commit; no domain error can occur between these writes.
                    source.production_queue.pop_front();
                    let child = self.commit_spawn(prepared);
                    self.production.occupancy.insert(child, position);
                    self.production.max_radius = self.production.max_radius.max(radius);
                    // The new unit takes its rally's order in this tick, so it moves in this
                    // tick's movement phase (plan `2026-11-23-production-queue` D-4).
                    self.give_rally_order(producer, child);
                }
                Ok(None) => self
                    .production
                    .blocks
                    .push(ProductionBlock::ExitObstructed { producer }),
                Err(error) => self.report_production_failure(error),
            }
        }
    }

    /// Removes the queued job at `job_index` and returns its payment and the supply it holds
    /// (none for a job that has not started); a running morph returns its spec's share of the
    /// payment instead (plan `2026-12-02-morphs-larva-warpin-power` D-6).
    ///
    /// The job's progress is lost. A job already ready and waiting for an exit can still be
    /// cancelled. Rejection leaves queue and economy unchanged; `Ok(None)` means no such job.
    ///
    /// # Errors
    /// Returns [`ProductionInvariant`] if the refund or release cannot be represented, or a
    /// running morph's spec is gone.
    pub(crate) fn cancel_production_job(
        &mut self,
        producer: EntityId,
        job_index: u32,
    ) -> Result<Option<CancelledJob>, ProductionInvariant> {
        let Some(entity) = self.entities.get(&producer) else {
            return Ok(None);
        };
        let Some(job) = usize::try_from(job_index)
            .ok()
            .and_then(|index| entity.production_queue.get(index).copied())
        else {
            return Ok(None);
        };
        let slot = entity
            .supply_owner()
            .slot()
            .ok_or(ProductionInvariant::InvalidPlayer {
                player: entity.supply_owner(),
            })?;
        let (refund_minerals, refund_gas) = match job.item {
            ProductionItem::Morph(target) if job.in_production => {
                let source = self.catalog.get(entity.unit_type_id).map_err(|_| {
                    ProductionInvariant::MissingArchetype {
                        entity: producer,
                        unit_type: entity.unit_type_id,
                    }
                })?;
                let spec = self.catalog.morph_spec(source, target).ok_or(
                    ProductionInvariant::InvalidDefinition {
                        unit_type: source.unit_type_id,
                        field: "morphs",
                    },
                )?;
                (
                    spec.refund_of(job.paid_minerals),
                    spec.refund_of(job.paid_gas),
                )
            }
            _ => (job.paid_minerals, job.paid_gas),
        };
        let resources = &self.player_resources[slot];
        let overflow = ProductionInvariant::Arithmetic {
            operation: "cancelled job refund",
        };
        let mut economy = *resources;
        economy.minerals = economy
            .minerals
            .checked_add(refund_minerals)
            .ok_or_else(|| overflow.clone())?;
        economy.gas = economy
            .gas
            .checked_add(refund_gas)
            .ok_or_else(|| overflow.clone())?;
        economy.supply_used = economy
            .supply_used
            .checked_sub(job.reserved_supply)
            .ok_or(overflow)?;
        if let Some(entity) = self.entities.get_mut(&producer) {
            entity.production_queue.remove(job_index as usize);
        }
        self.player_resources[slot] = economy;
        Ok(Some(CancelledJob {
            job,
            refund_minerals,
            refund_gas,
        }))
    }

    /// Prepares one lifecycle release against the caller's cumulative group balance.
    /// The caller validates owner consistency and commits only after every member succeeds.
    /// Returns the released balance, whether the entity is a foundation, and its drawn radius
    /// (world units) for the death shatter.
    pub(crate) fn prepare_reap_with_resources(
        &self,
        id: EntityId,
        resources: PlayerResources,
    ) -> Result<(PlayerResources, bool, SimScalar), ProductionInvariant> {
        let entity = self
            .entities
            .get(&id)
            .ok_or(ProductionInvariant::EntityState {
                entity: id,
                reason: "reap victim disappeared",
            })?;
        let arch = self.catalog.get(entity.unit_type_id).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: id,
                unit_type: entity.unit_type_id,
            }
        })?;
        // A unit morph's supply increment is released with the unit; death refunds nothing else
        // (plan `2026-12-02-morphs-larva-warpin-power` D-5, D-7).
        let mut released = entity
            .captured_supply_used
            .checked_add(
                entity
                    .morph
                    .map_or(Supply::ZERO, |morph| morph.supply_delta),
            )
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "destroyed morph supply",
            })?;
        for job in &entity.production_queue {
            released = released.checked_add(job.reserved_supply).ok_or(
                ProductionInvariant::Arithmetic {
                    operation: "destroyed queue reservation sum",
                },
            )?;
        }
        let mut economy = resources;
        economy.supply_used =
            economy
                .supply_used
                .checked_sub(released)
                .ok_or(ProductionInvariant::Arithmetic {
                    operation: "reap supply release",
                })?;
        economy.supply_provided_total = economy
            .supply_provided_total
            .checked_sub(entity.captured_supply_provided)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "reap provider release",
            })?;
        economy.supply_max = economy.supply_provided_total.min(STANDARD_SUPPLY_CAP);
        let dome = matches!(arch.shape, ShapeKind::BuildingDome { .. });
        if dome {
            let placed =
                self.map
                    .structures()
                    .get(&id)
                    .ok_or(ProductionInvariant::EntityState {
                        entity: id,
                        reason: "destroyed structure foundation missing",
                    })?;
            if placed.width == 0
                || placed.height == 0
                || u64::from(placed.top_left.0) + u64::from(placed.width)
                    > u64::from(self.map.width())
                || u64::from(placed.top_left.1) + u64::from(placed.height)
                    > u64::from(self.map.height())
            {
                return Err(ProductionInvariant::EntityState {
                    entity: id,
                    reason: "destroyed foundation bounds invalid",
                });
            }
            for dy in 0..u32::from(placed.height) {
                for dx in 0..u32::from(placed.width) {
                    if !self
                        .map
                        .cell(placed.top_left.0 + dx, placed.top_left.1 + dy)
                        .is_ok_and(|cell| {
                            cell.occupying_structure == Some(id)
                                && cell
                                    .flags
                                    .contains(sim_map::CellFlags::OCCUPIED_BY_STRUCTURE)
                        })
                    {
                        return Err(ProductionInvariant::EntityState {
                            entity: id,
                            reason: "destroyed foundation occupancy mismatch",
                        });
                    }
                }
            }
        } else if self.map.structures().contains_key(&id) {
            return Err(ProductionInvariant::EntityState {
                entity: id,
                reason: "mobile entity owns a foundation",
            });
        }
        // The shatter is drawn where the bubble was drawn (plan `2026-11-18-structure-radius`
        // D-6).
        Ok((economy, dome, arch.drawn_radius()))
    }
}

/// Counts `job` down by one tick worth `rate` ticks. A job counts whole ticks; what the rate
/// leaves over, a fraction or the ticks beyond the job's end, stays in `credit` for the next tick
/// and the next job, so a queue loses nothing to rounding. A job that is done and waits for its
/// exit earns nothing.
fn count_down(job: &mut ProductionJob, credit: &mut SimScalar, rate: SimScalar) {
    if job.remaining_ticks == 0 {
        return;
    }
    let earned = credit.saturating_add(rate);
    let counted = earned.saturating_to_u32().min(job.remaining_ticks);
    job.remaining_ticks -= counted;
    *credit = earned - SimScalar::from_num(counted);
}

/// Starts `entity`'s front job if it has not started and its supply fits (plan
/// `2026-11-23-production-queue` D-2): it takes the product's supply from `resources` and is in
/// production from this update. Research needs no supply and always starts. Returns the front
/// job when it is in production; `None` means it waits for supply, its countdown not started.
fn start_front_job<'e>(
    catalog: &crate::UnitCatalog,
    resources: &mut PlayerResources,
    entity: &'e mut crate::Entity,
) -> Result<Option<&'e mut ProductionJob>, ProductionInvariant> {
    let id = entity.id;
    let source_type = entity.unit_type_id;
    let job = entity
        .production_queue
        .front_mut()
        .ok_or(ProductionInvariant::EntityState {
            entity: id,
            reason: "validated front disappeared before countdown",
        })?;
    if job.in_production {
        return Ok(Some(job));
    }
    let supply = match job.item {
        ProductionItem::Unit(product) => {
            catalog
                .get(product)
                .map_err(|_| ProductionInvariant::MissingArchetype {
                    entity: id,
                    unit_type: product,
                })?
                .supply_cost
        }
        ProductionItem::Research(_) => Supply::ZERO,
        ProductionItem::Morph(product) => {
            super::morph::structure_morph_supply(catalog, id, source_type, product)?
        }
    };
    let used =
        resources
            .supply_used
            .checked_add(supply)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "start supply",
            })?;
    if !supply.is_zero() && used > resources.supply_max {
        return Ok(None);
    }
    resources.supply_used = used;
    job.reserved_supply = supply;
    job.in_production = true;
    Ok(Some(job))
}

/// Checks the start state of every job in `entity`'s queue (plan `2026-11-23-production-queue`
/// D-1): only the front job may be in production, and a job that has not started has not
/// counted down and holds no supply.
pub(super) fn validate_queue_states(entity: &crate::Entity) -> Result<(), ProductionInvariant> {
    for (index, job) in entity.production_queue.iter().enumerate() {
        if index > 0 && job.in_production {
            return Err(ProductionInvariant::EntityState {
                entity: entity.id,
                reason: "a job behind the front is in production",
            });
        }
        if !job.in_production && job.remaining_ticks != job.total_ticks {
            return Err(ProductionInvariant::EntityState {
                entity: entity.id,
                reason: "a job that has not started has counted down",
            });
        }
        if !job.in_production && !job.reserved_supply.is_zero() {
            return Err(ProductionInvariant::EntityState {
                entity: entity.id,
                reason: "a job that has not started holds supply",
            });
        }
    }
    Ok(())
}

pub(super) fn validate_job_source(
    catalog: &crate::UnitCatalog,
    upgrades: &crate::UpgradeCatalog,
    map: &sim_map::GameMap,
    entity: &crate::Entity,
    job: &ProductionJob,
) -> Result<(), ProductionInvariant> {
    if entity.is_loaded_in_transport() {
        return Err(ProductionInvariant::EntityState {
            entity: entity.id,
            reason: "carried producer has a paid job",
        });
    }
    let source =
        catalog
            .get(entity.unit_type_id)
            .map_err(|_| ProductionInvariant::MissingArchetype {
                entity: entity.id,
                unit_type: entity.unit_type_id,
            })?;
    if source.collision_radius <= SimScalar::ZERO {
        return Err(ProductionInvariant::InvalidDefinition {
            unit_type: source.unit_type_id,
            field: "collision_radius",
        });
    }
    match job.item {
        ProductionItem::Unit(product) => validate_unit_job(catalog, entity, source, job, product)?,
        ProductionItem::Morph(product) => {
            super::morph::validate_morph_job(catalog, entity, source, job, product)?;
        }
        ProductionItem::Research(upgrade) => {
            let researched = upgrades.get_by_id(upgrade).is_some_and(|def| {
                source.researches_upgrades.contains(&def.slug) && job.reserved_supply.is_zero()
            });
            if !researched {
                return Err(ProductionInvariant::EntityState {
                    entity: entity.id,
                    reason: "queued upgrade is unknown or not researched at this structure",
                });
            }
        }
    }
    if let Some((footprint_w, footprint_h)) = source.shape.footprint() {
        let placed = map
            .structures()
            .get(&entity.id)
            .ok_or(ProductionInvariant::EntityState {
                entity: entity.id,
                reason: "producer foundation absent",
            })?;
        if placed.width == 0
            || placed.height == 0
            || placed.width != footprint_w
            || placed.height != footprint_h
            || u64::from(placed.top_left.0) + u64::from(placed.width) > u64::from(map.width())
            || u64::from(placed.top_left.1) + u64::from(placed.height) > u64::from(map.height())
        {
            return Err(ProductionInvariant::EntityState {
                entity: entity.id,
                reason: "producer foundation dimensions mismatch",
            });
        }
        let center_x = (i128::from(placed.top_left.0) << 32) + (i128::from(placed.width) << 31);
        let center_y = (i128::from(placed.top_left.1) << 32) + (i128::from(placed.height) << 31);
        if i128::from(entity.position.x.raw()) != center_x
            || i128::from(entity.position.y.raw()) != center_y
        {
            return Err(ProductionInvariant::EntityState {
                entity: entity.id,
                reason: "producer position differs from its foundation center",
            });
        }
        for dy in 0..u32::from(placed.height) {
            for dx in 0..u32::from(placed.width) {
                if !map
                    .cell(placed.top_left.0 + dx, placed.top_left.1 + dy)
                    .is_ok_and(|c| {
                        c.occupying_structure == Some(entity.id)
                            && c.flags.contains(sim_map::CellFlags::OCCUPIED_BY_STRUCTURE)
                    })
                {
                    return Err(ProductionInvariant::EntityState {
                        entity: entity.id,
                        reason: "producer foundation occupancy mismatch",
                    });
                }
            }
        }
    } else {
        // The map edge meets a body at its terrain radius, as the movement domain does (plan
        // `2026-11-18-inner-radius` T9).
        let r = i128::from(entity.locomotion(source).terrain_radius.raw());
        for (position, extent) in [
            (entity.position.x, map.width()),
            (entity.position.y, map.height()),
        ] {
            if i128::from(position.raw()) - r < 0
                || i128::from(position.raw()) + r > (i128::from(extent) << 32)
            {
                return Err(ProductionInvariant::EntityState {
                    entity: entity.id,
                    reason: "mobile producer footprint outside map",
                });
            }
        }
    }
    Ok(())
}

fn validate_unit_job(
    catalog: &crate::UnitCatalog,
    entity: &crate::Entity,
    source: &crate::UnitArchetype,
    job: &ProductionJob,
    product: UnitTypeId,
) -> Result<(), ProductionInvariant> {
    let target = catalog
        .get(product)
        .map_err(|_| ProductionInvariant::MissingArchetype {
            entity: entity.id,
            unit_type: product,
        })?;
    // Only the job in production holds the product's supply (D-1).
    let held = if job.in_production {
        target.supply_cost
    } else {
        Supply::ZERO
    };
    if held != job.reserved_supply || matches!(target.shape, ShapeKind::BuildingDome { .. }) {
        return Err(ProductionInvariant::EntityState {
            entity: entity.id,
            reason: "queued product is unsupported or differs from reserved supply",
        });
    }
    if target.collision_radius <= SimScalar::ZERO {
        return Err(ProductionInvariant::InvalidDefinition {
            unit_type: target.unit_type_id,
            field: "collision_radius",
        });
    }
    let mut permits = false;
    for (index, slug) in source.trains_units.iter().enumerate() {
        let candidate =
            catalog
                .get_by_slug(slug)
                .ok_or(ProductionInvariant::InvalidDefinition {
                    unit_type: source.unit_type_id,
                    field: "trains_units reference",
                })?;
        if source.trains_units[..index].iter().any(|prior| {
            catalog
                .get_by_slug(prior)
                .is_some_and(|a| a.unit_type_id == candidate.unit_type_id)
        }) {
            return Err(ProductionInvariant::InvalidDefinition {
                unit_type: source.unit_type_id,
                field: "duplicate trains_units reference",
            });
        }
        permits |= candidate.unit_type_id == product;
    }
    if permits {
        Ok(())
    } else {
        Err(ProductionInvariant::EntityState {
            entity: entity.id,
            reason: "producer no longer permits its accepted product",
        })
    }
}
