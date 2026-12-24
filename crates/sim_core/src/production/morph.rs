//! Unit and structure morphs: admission, countdown, completion and cancel (plan
//! `2026-12-02-morphs-larva-warpin-power` D-4 to D-7 and Amendment 1; `StarCraft` II 5.0.14
//! `CAbilMorph`).
//!
//! # Responsibility
//! A morph turns an entity into another archetype in place, keeping its [`EntityId`], owner,
//! position, heading, rallies, statuses and upgrades (D-4). The source's archetype authors each
//! morph as a [`sim_types::MorphSpec`]; the price is the increment of the rows' totals
//! ([`crate::catalog::MorphIncrement`], D-2). Two kinds run here:
//! - **Unit morphs** (D-5): `UnitOrder::Morph { into }` morphs **one** selected unit (Amendment 1,
//!   V4: 5.0.14's `BestUnit`), the first in selection order that is free to morph, or every
//!   selected unit that can when the spec is selection-wide (`MorphSpec::to_selection`, 5.0.14
//!   `ToSelection`; plan `2026-12-15-hellbat-archon-battlecruiser` D-1). It pays the
//!   increment and takes the supply increment at once, becomes the spec's cocoon (vitals by
//!   fraction), and records a [`MorphProgress`] on the entity, whose countdown is the duration
//!   re-timed by the owner's research plus the spec's random extra drawn from the world's
//!   generator (`MorphSpec::random_delay_max_ticks`; none drawn when it is 0). Each production phase counts the
//!   exact remaining ticks down; at zero or below the unit becomes the target (vitals by fraction,
//!   filled when `heal_on_finish`; the target's start energy when the source had no energy).
//!   `UnitOrder::CancelMorph` returns `refund_percent` of the payment and the supply and reverts
//!   the unit to the source, or kills it after the refund when the spec has `cancel_kills`
//!   (Amendment 1, D-9). Death returns nothing.
//! - **Structure morphs** (D-6): the same command queues a [`ProductionItem::Morph`] job at the
//!   back of the structure's queue, paid at admission like a training job. Nothing is admitted
//!   behind it, so while it runs the structure trains and researches nothing; it keeps its
//!   rallies, supply provided and drop-off. At its end the structure becomes the target (life by
//!   fraction, no heal, the target's start energy when the source had none). Cancelling it
//!   returns `refund_percent` of the payment while it runs and all of it before.
//!
//! # How it fits
//! Admission and cancel are instant game commands: `route_command` sends both orders to the
//! economy's `admit_game_command`, which calls [`SimWorld::admit_morph`] and
//! [`SimWorld::cancel_morphs`]; refusals are [`MorphAdmissionError`]s wrapped in
//! `GameCommandError::Morph`. The unit countdown runs in [`SimWorld::advance_morphs`], right
//! after the production queues advance, in `EntityId` order (plan §5). Structure jobs count down
//! with the queue in `lifecycle`, which calls [`SimWorld::complete_structure_morph`]. The supply
//! ledger counts a unit morph's increment as its own term until the morph ends
//! (`SimWorld::validate_supply_ledger`, D-7), and the reap releases it with the entity.
//!
//! # Invariants
//! - Admission writes nothing until every check has passed, so a refusal leaves the world
//!   byte-equal (checksum-equal).
//! - A morphing unit's [`MorphProgress::supply_delta`] is counted in its owner's `supply_used`
//!   exactly once, until finish (moved into `captured_supply_used`), cancel (returned) or reap.
//! - Archetype changes go through `Entity::rebind_archetype` alone (R-1), and each releases the
//!   entity's entry in the turret tracking table, which belongs to the old archetype's weapon.
//! - No code names a unit: every rule reads the spec on the source archetype (charter §3.3).

use super::{ProductionInvariant, ProductionItem, ProductionJob, STANDARD_SUPPLY_CAP};
use crate::catalog::{MorphIncrement, UnitArchetype, UnitCatalog};
use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::upgrades::MorphTimingUnlock;
use crate::{PlayerResources, SimWorld};
use rand::Rng;
use sim_types::Supply;
use sim_types::{EntityId, MorphSpec, PlayerId, ShapeKind, SimScalar, UnitTypeId};
use std::collections::BTreeSet;
use thiserror::Error;

/// A unit morph in progress, recorded on the morphing entity (plan
/// `2026-12-02-morphs-larva-warpin-power` D-5). Hashed with the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MorphProgress {
    /// The archetype the unit was, to which a cancel reverts it.
    pub source: UnitTypeId,
    /// The archetype the unit becomes at the finish.
    pub target: UnitTypeId,
    /// Exact ticks left; the morph finishes on the update that brings it to zero or below.
    pub remaining: SimScalar,
    /// The spec's exact duration, the denominator of published progress.
    pub total: SimScalar,
    /// Minerals paid at admission, of which a cancel returns the spec's share.
    pub paid_minerals: u32,
    /// Gas paid at admission, of which a cancel returns the spec's share.
    pub paid_gas: u32,
    /// Supply taken at admission (target less source), held here until the morph ends (D-7).
    pub supply_delta: Supply,
}

/// Why a morph command changed nothing (plan `2026-12-02-morphs-larva-warpin-power` D-5, D-6),
/// wrapped by `GameCommandError::Morph`. Selection refusals (missing, foreign, dead or carried
/// recipients) are the game command's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MorphAdmissionError {
    /// The requested target is not in the catalog.
    #[error("unknown morph target {0:?}")]
    UnknownTarget(UnitTypeId),
    /// No selected completed entity has a morph into the target.
    #[error("no selected completed unit or structure morphs into this")]
    NoEligibleSource,
    /// The first eligible source is already morphing, or its queue already ends in a morph.
    #[error("{0:?} is already morphing")]
    AlreadyMorphing(EntityId),
    /// The first eligible source carries passengers that the target's transport would not hold
    /// (5.0.14 `HasNoCargo` on morphs into a non-carrier; a carrier into a carrier that holds
    /// them keeps them: plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A10, Q0195
    /// U-7).
    #[error("{0:?} carries passengers")]
    CarriesPassengers(EntityId),
    /// The first eligible source is in a mode (sieged, burrowed) or changing into one.
    #[error("{0:?} is not in its default stance")]
    InMode(EntityId),
    /// The first eligible source is stunned, locked after a cast or displaced.
    #[error("{0:?} cannot act now")]
    ActionLocked(EntityId),
    /// A structure the morph requires is missing: the first of them.
    #[error("missing prerequisite structure {0:?}")]
    MissingPrerequisite(UnitTypeId),
    /// An upgrade the morph requires is not researched: the first of them (5.0.14
    /// `UpgradeToWarpGate` `Requirements UseWarpGate`; plan WP6).
    #[error("missing upgrade {0}")]
    MissingUpgrade(crate::upgrades::UpgradeId),
    /// The first eligible source is a power user standing unpowered (5.0.14 `PowerUserQueue`
    /// `DisableAbils`; plan D-12, WP5's AB5-4).
    #[error("{0:?} is unpowered")]
    Unpowered(EntityId),
    /// The first eligible source is a gate whose warp charge is not ready (5.0.14
    /// `MorphBackToGateway` `Cost Cooldown Link WarpGateTrain`; plan D-13).
    #[error("{0:?} is recharging")]
    Recharging(EntityId),
    /// Minerals are insufficient; nothing is charged.
    #[error("insufficient minerals: need {required}, have {available}")]
    Minerals {
        /// The increment's minerals.
        required: u32,
        /// Current minerals.
        available: u32,
    },
    /// Gas is insufficient; nothing is charged.
    #[error("insufficient gas: need {required}, have {available}")]
    Gas {
        /// The increment's gas.
        required: u32,
        /// Current gas.
        available: u32,
    },
    /// The supply increment does not fit; nothing is charged (no waiting, `WaitForFood 0`).
    #[error("insufficient supply: used {used}, requested {required}, capacity {capacity}")]
    Supply {
        /// Supply in use.
        used: Supply,
        /// The increment.
        required: Supply,
        /// Effective capacity.
        capacity: Supply,
    },
    /// No selected entity has a morph to cancel.
    #[error("no selected unit or structure is morphing")]
    NothingToCancel,
}

/// A source chosen for a morph: its id, archetype and spec, and the target.
struct ChosenSource<'a> {
    id: EntityId,
    source: &'a UnitArchetype,
    target: &'a UnitArchetype,
    spec: &'a MorphSpec,
}

impl SimWorld {
    /// Admits `UnitOrder::Morph { into }` from `player` for `recipients` (D-5, D-6, Amendment 1):
    /// one source, the first in selection order whose archetype morphs into `into` and that is
    /// completed and free; then the morph's requirements, the increment's minerals and gas, and
    /// the supply it takes now. A unit morphs at once; a structure queues the morph last. The
    /// requirements and the payment are `player`'s; the supply is charged to the source's supply
    /// owner, its original owner while `player` controls it (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-7, Q0216 U-41).
    ///
    /// # Errors
    /// The selection's own refusals; [`MorphAdmissionError`] for a morph refusal, the first
    /// eligible source's reason when none is free; `Invariant` for corrupt state. A refusal
    /// changes nothing.
    pub(crate) fn admit_morph(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        into: UnitTypeId,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let slot = self.validate_selection(player, recipients)?;
        if recipients.len() > 1
            && self
                .choose_morph_source(recipients, into)?
                .spec
                .to_selection
        {
            return self.admit_morph_to_selection(player, recipients, into);
        }
        let chosen = self.choose_morph_source(recipients, into)?;
        if let Some(missing) =
            self.missing_prerequisite(player, into, &chosen.spec.requires_structures)?
        {
            return Err(MorphAdmissionError::MissingPrerequisite(missing).into());
        }
        if let Some(missing) = self.missing_upgrade(player, into, &chosen.spec.requires_upgrades)? {
            return Err(MorphAdmissionError::MissingUpgrade(missing).into());
        }
        let increment =
            UnitCatalog::morph_increment(chosen.source, chosen.target, chosen.spec.count).ok_or(
                ProductionInvariant::InvalidDefinition {
                    unit_type: chosen.source.unit_type_id,
                    field: "morphs.into increment",
                },
            )?;
        self.validate_supply_ledger()?;
        let id = chosen.id;
        let queue = chosen.spec.queue;
        let starts_now = !queue
            || self
                .entities
                .get(&id)
                .is_some_and(|entity| entity.production_queue.is_empty());
        let supply_now = if starts_now {
            increment.supply
        } else {
            Supply::ZERO
        };
        // The commanding player pays; the supply goes to the ledger that counts the unit, its
        // original owner's while another player controls it (plan
        // `2026-12-12-sc2-mechanic-gaps` D-7, Q0216 U-41; `validate_supply_ledger`).
        let supply_slot = self
            .entities
            .get(&id)
            .and_then(|entity| entity.supply_owner().slot())
            .unwrap_or(slot);
        let (economy, supply_economy) = if supply_slot == slot {
            (
                charge_morph(&self.player_resources[slot], increment, supply_now)?,
                None,
            )
        } else {
            let paid = charge_morph(&self.player_resources[slot], increment, Supply::ZERO)?;
            let resources_free = MorphIncrement {
                minerals: 0,
                gas: 0,
                supply: increment.supply,
            };
            let counted = charge_morph(
                &self.player_resources[supply_slot],
                resources_free,
                supply_now,
            )?;
            (paid, Some(counted))
        };
        if queue {
            let ticks = chosen.spec.whole_ticks();
            let job = ProductionJob {
                item: ProductionItem::Morph(into),
                remaining_ticks: ticks,
                total_ticks: ticks,
                reserved_supply: supply_now,
                in_production: starts_now,
                paid_minerals: increment.minerals,
                paid_gas: increment.gas,
            };
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.production_queue.push_back(job);
            }
        } else {
            self.begin_unit_morph(id, into, increment)?;
        }
        self.player_resources[slot] = economy;
        if let Some(counted) = supply_economy {
            self.player_resources[supply_slot] = counted;
        }
        // A morph ends an unload here (plan `2026-12-07-transport-unload-cadence` Amendment 1,
        // D-A10).
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.unload_here = None;
        }
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    }

    /// Admits a morph whose spec is selection-wide ([`MorphSpec::to_selection`], 5.0.14
    /// `ToSelection`; plan `2026-12-15-hellbat-archon-battlecruiser` D-1 rule 4) for each of
    /// `recipients` in selection order, exactly as a command naming that unit alone; a unit
    /// without the morph, or refused, is skipped. Each admission pays and starts its own morph,
    /// so a later one may be refused for resources an earlier one spent.
    ///
    /// # Errors
    /// The first refusal when no unit is admitted (so nothing changed); `Invariant` for corrupt
    /// state at once.
    fn admit_morph_to_selection(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        into: UnitTypeId,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let mut admitted = 0;
        let mut first_refusal = None;
        for &id in recipients {
            match self.admit_morph(player, &[id], into) {
                Ok(GameCommandReceipt::Accepted { recipients }) => admitted += recipients,
                Ok(GameCommandReceipt::Refunded { .. } | GameCommandReceipt::Surrendered) => {}
                Err(GameCommandError::Invariant(error)) => {
                    return Err(GameCommandError::Invariant(error))
                }
                Err(refusal) => {
                    first_refusal.get_or_insert(refusal);
                }
            }
        }
        match (admitted, first_refusal) {
            (0, Some(refusal)) => Err(refusal),
            (0, None) => Err(MorphAdmissionError::NoEligibleSource.into()),
            (recipients, _) => Ok(GameCommandReceipt::Accepted { recipients }),
        }
    }

    /// The first recipient, in selection order, that morphs into `into` and is free to; when an
    /// eligible one (completed, with a morph into `into`) is not free, the first such reason.
    fn choose_morph_source(
        &self,
        recipients: &[EntityId],
        into: UnitTypeId,
    ) -> Result<ChosenSource<'_>, GameCommandError> {
        let target = self
            .catalog
            .get(into)
            .map_err(|_| MorphAdmissionError::UnknownTarget(into))?;
        let mut first_refusal = None;
        for &id in recipients {
            let Some(entity) = self.entities.get(&id) else {
                continue;
            };
            let source = self.catalog.get(entity.unit_type_id).map_err(|_| {
                ProductionInvariant::MissingArchetype {
                    entity: id,
                    unit_type: entity.unit_type_id,
                }
            })?;
            let Some(spec) = self.catalog.morph_spec(source, into) else {
                continue;
            };
            if !entity.is_completed {
                continue;
            }
            match self.morph_busy(entity, target) {
                Some(refusal) => {
                    first_refusal.get_or_insert(refusal);
                }
                None => {
                    return Ok(ChosenSource {
                        id,
                        source,
                        target,
                        spec,
                    })
                }
            }
        }
        Err(first_refusal
            .unwrap_or(MorphAdmissionError::NoEligibleSource)
            .into())
    }

    /// Why the completed, eligible `entity` cannot start a morph into `target` now, if it
    /// cannot.
    fn morph_busy(
        &self,
        entity: &crate::Entity,
        target: &UnitArchetype,
    ) -> Option<MorphAdmissionError> {
        let id = entity.id;
        let queue_closed = matches!(
            entity.production_queue.back(),
            Some(ProductionJob {
                item: ProductionItem::Morph(_),
                ..
            })
        );
        if entity.is_morphing() || queue_closed {
            Some(MorphAdmissionError::AlreadyMorphing(id))
        } else if self.has_transport_passengers_prevalidated(id)
            && !self.target_holds_cargo(id, target)
        {
            Some(MorphAdmissionError::CarriesPassengers(id))
        } else if entity.active_mode.is_some()
            || entity.is_sieged
            || entity.channeling_remaining_ticks > 0
        {
            Some(MorphAdmissionError::InMode(id))
        } else if entity.is_action_locked() {
            Some(MorphAdmissionError::ActionLocked(id))
        } else if self.is_unpowered(id) {
            Some(MorphAdmissionError::Unpowered(id))
        } else if !entity.warp_charge().is_ready() {
            Some(MorphAdmissionError::Recharging(id))
        } else {
            None
        }
    }

    /// The first of `slugs` (the requirements of a morph into `subject`) that `player` has not
    /// researched, as its upgrade id, if any.
    ///
    /// # Errors
    /// [`ProductionInvariant::InvalidDefinition`] for a slug the upgrade catalog lacks (the
    /// catalog's load refuses one, so this is corrupt state).
    pub(crate) fn missing_upgrade(
        &self,
        player: PlayerId,
        subject: UnitTypeId,
        slugs: &[String],
    ) -> Result<Option<crate::upgrades::UpgradeId>, ProductionInvariant> {
        let researched = &Self::upgrades_of(&self.player_upgrades, player).completed_upgrade_slugs;
        for slug in slugs {
            let upgrade = self.upgrade_catalog.get_by_slug(slug).ok_or(
                ProductionInvariant::InvalidDefinition {
                    unit_type: subject,
                    field: "morphs.requires_upgrades reference",
                },
            )?;
            if !researched.contains(slug) {
                return Ok(Some(upgrade.upgrade_id));
            }
        }
        Ok(None)
    }

    /// Starts the unit morph of `id` into `into` after admission (D-5): the unit becomes the
    /// spec's cocoon, if any, its orders and weapon state cleared; it stands unless the spec lets
    /// it walk; and the progress records the payment and the supply increment.
    fn begin_unit_morph(
        &mut self,
        id: EntityId,
        into: UnitTypeId,
        increment: MorphIncrement,
    ) -> Result<(), ProductionInvariant> {
        let entity = self
            .entities
            .get(&id)
            .ok_or(ProductionInvariant::EntityState {
                entity: id,
                reason: "admitted morph source disappeared",
            })?;
        let owner = entity.owner;
        let source = self.catalog.get(entity.unit_type_id).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: id,
                unit_type: entity.unit_type_id,
            }
        })?;
        let spec = self.catalog.morph_spec(source, into).ok_or(
            ProductionInvariant::InvalidDefinition {
                unit_type: source.unit_type_id,
                field: "morphs",
            },
        )?;
        let stage = match &spec.via {
            Some(via) => {
                self.catalog
                    .get_by_slug(via)
                    .ok_or(ProductionInvariant::InvalidDefinition {
                        unit_type: source.unit_type_id,
                        field: "morphs.via",
                    })?
            }
            None => source,
        };
        let max_hp = self.effective_max_hp(stage, owner);
        let mobile = spec.mobile_while_morphing && !stage.is_immobile_by_default();
        let completed = &Self::upgrades_of(&self.player_upgrades, owner).completed_upgrade_slugs;
        let timing = researched_morph_timing(
            spec,
            self.upgrade_catalog.morph_timings(&source.slug),
            completed,
        );
        let ticks = morph_ticks(timing, &mut self.rng);
        let progress = MorphProgress {
            source: source.unit_type_id,
            target: into,
            remaining: ticks,
            total: ticks,
            paid_minerals: increment.minerals,
            paid_gas: increment.gas,
            supply_delta: increment.supply,
        };
        let Some(entity) = self.entities.get_mut(&id) else {
            return Ok(());
        };
        entity.rebind_archetype(source, stage, max_hp);
        entity.is_immobile = !mobile;
        entity.unpushable = !mobile;
        entity.velocity = sim_types::SimVec2::ZERO;
        entity.morph = Some(progress);
        // The turret's tracked enemy belongs to the old archetype's weapon (R-1).
        self.tracked_targets.release(id);
        Ok(())
    }

    /// Starts each automatic morph of `candidates` (structure and target, in entity order; plan
    /// D-11), admitted exactly as the owner's `UnitOrder::Morph` for that structure alone would
    /// be. A morph admission refuses (requirements, resources, a busy source) is not started:
    /// the autocast tries again on a later tick, as 5.0.14's autocast fires only when its
    /// ability can be used. Corrupt state is reported.
    pub(crate) fn start_auto_morphs(&mut self, candidates: &[(EntityId, UnitTypeId)]) {
        for &(id, into) in candidates {
            let Some(owner) = self.entities.get(&id).map(|entity| entity.owner) else {
                continue;
            };
            if let Err(GameCommandError::Invariant(error)) = self.admit_morph(owner, &[id], into) {
                self.report_production_failure(error);
            }
        }
    }

    /// Counts every unit morph down by one tick, in `EntityId` order, and finishes each that
    /// reaches zero or below (D-5). Dead entities keep their morph for the reap; carried ones do
    /// not exist (a morphing unit never boards). The same walk counts every gate charge down
    /// and steps every warp-in, and then settles the warps whose field was lost (D-13).
    // PERFORMANCE RATIONALE:
    // Why: Unit morphs, warps and gate charges each need a pass over every entity per tick, and a
    //      pass per mechanic would walk the entity map three times for a handful of entities.
    // What: One walk steps all three, in `EntityId` order; the lost warps it finds go into a
    //       retained scratch list and are settled after the walk, which needs the whole world.
    // Trade-off: The walk mixes three mechanics, each kept in its own function; the scratch list
    //            grows to its high-water mark and then allocates nothing.
    pub(crate) fn advance_morphs(&mut self) {
        let catalog = &self.catalog;
        let upgrades = &self.player_upgrades;
        let tracked = &mut self.tracked_targets;
        let (power, map) = (&*self.power, &self.map);
        let mut lost = std::mem::take(&mut self.production.self_driven.lost_warps);
        lost.clear();
        let mut hatching = std::mem::take(&mut self.production.self_driven.hatching);
        hatching.clear();
        let mut failure = None;
        for entity in self.entities.values_mut() {
            if !entity.is_alive() {
                continue;
            }
            if entity.morph.is_some() || entity.warp.is_some() {
                self.match_state.note_progress(self.current_tick);
            }
            // Gate charges and warps count in the same walk (plan D-13).
            match super::step_warp(entity, catalog, power, map) {
                Ok(super::WarpStep::Lost) => lost.push(entity.id),
                Ok(super::WarpStep::Continues) => {}
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
            let Some(progress) = entity.morph.as_mut() else {
                continue;
            };
            progress.remaining -= SimScalar::ONE;
            if progress.remaining > SimScalar::ZERO {
                continue;
            }
            let progress = *progress;
            // An egg hatches after the walk, which needs the whole world (plan D-9).
            if Self::hatches(catalog, &progress) {
                hatching.push(entity.id);
                continue;
            }
            match finish_unit_morph(catalog, upgrades, entity, progress) {
                // A morphing unit acquires nothing, so it tracks no enemy; released all the same,
                // as every archetype switch does (R-1).
                Ok(()) => tracked.release(entity.id),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        if let Some(error) = failure {
            self.report_production_failure(error);
        }
        self.lose_warps(&lost);
        self.production.self_driven.lost_warps = lost;
        self.hatch_eggs(&hatching);
        self.production.self_driven.hatching = hatching;
    }

    /// Completes the structure morph job at the front of `producer`'s queue (D-6): the job
    /// leaves the queue, its supply moves into the structure, the structure's supply provision
    /// becomes the target's, and the structure becomes the target (life by fraction, no heal;
    /// the target's start energy when the source had no energy).
    pub(crate) fn complete_structure_morph(&mut self, producer: EntityId, job: &ProductionJob) {
        if let Err(error) = self.try_complete_structure_morph(producer, job) {
            self.report_production_failure(error);
        }
    }

    fn try_complete_structure_morph(
        &mut self,
        producer: EntityId,
        job: &ProductionJob,
    ) -> Result<(), ProductionInvariant> {
        let ProductionItem::Morph(into) = job.item else {
            return Err(ProductionInvariant::EntityState {
                entity: producer,
                reason: "a structure morph completion was given another job",
            });
        };
        let entity = self
            .entities
            .get(&producer)
            .ok_or(ProductionInvariant::EntityState {
                entity: producer,
                reason: "morphing structure disappeared before completion",
            })?;
        // The ledger that counts it (plan `2026-12-08-control-spells` D-7).
        let owner = entity.supply_owner();
        let slot = owner
            .slot()
            .ok_or(ProductionInvariant::InvalidPlayer { player: owner })?;
        let missing = |unit_type| ProductionInvariant::MissingArchetype {
            entity: producer,
            unit_type,
        };
        let source = self
            .catalog
            .get(entity.unit_type_id)
            .map_err(|_| missing(entity.unit_type_id))?;
        let target = self.catalog.get(into).map_err(|_| missing(into))?;
        let max_hp = self.effective_max_hp(target, owner);
        let overflow = |operation| ProductionInvariant::Arithmetic { operation };
        let captured_used = entity
            .captured_supply_used
            .checked_add(job.reserved_supply)
            .ok_or_else(|| overflow("morph supply capture"))?;
        let mut economy = self.player_resources[slot];
        economy.supply_provided_total = economy
            .supply_provided_total
            .checked_sub(entity.captured_supply_provided)
            .and_then(|total| total.checked_add(target.supply_provided))
            .ok_or_else(|| overflow("morph provider total"))?;
        economy.supply_max = economy.supply_provided_total.min(STANDARD_SUPPLY_CAP);
        let energy = morph_energy(entity.energy, source, target);
        // A finished declared reverse switches off, on the target, the automatic morph it
        // reverses (plan `2026-12-07-autocast-toggle` D-3; 5.0.14 `MorphBackToGateway` `Finish`
        // `UpgradeToWarpGateAutoCastDisabler`): the target's autocast whose source is the morph
        // into the source.
        let spec = self.catalog.morph_spec(source, into);
        // The disabler the morph's finish applies (plan
        // `2026-12-13-sc2-ability-mode-and-slop-gaps` D-7): its ticks, 0 for none.
        let autocast_block = spec
            .and_then(|spec| spec.disables_autocast_ticks)
            .unwrap_or(0);
        let reversed_autocast = spec.filter(|spec| spec.back_morph).and_then(|_| {
            target
                .capabilities
                .autocasts
                .iter()
                .position(|autocast| autocast.source.is_morph_into(&source.slug))
        });
        let Some(entity) = self.entities.get_mut(&producer) else {
            return Ok(());
        };
        if entity.production_queue.front() != Some(job) {
            return Err(ProductionInvariant::EntityState {
                entity: producer,
                reason: "validated front changed before morph completion",
            });
        }
        // Every fallible step is done: the commit below cannot fail.
        entity.production_queue.pop_front();
        entity.rebind_archetype(source, target, max_hp);
        entity.energy = energy;
        entity.captured_supply_used = captured_used;
        entity.captured_supply_provided = target.supply_provided;
        if let Some(index) = reversed_autocast {
            entity.autocast = entity.autocast.with(index, false);
        }
        entity.autocast_block_ticks = autocast_block;
        self.player_resources[slot] = economy;
        // The turret's tracked enemy belongs to the old archetype's weapon (R-1).
        self.tracked_targets.release(producer);
        Ok(())
    }

    /// Cancels the morph of every selected morphing unit and the queued morph of every selected
    /// structure, in ascending id (D-5, D-6; Amendment 1 D-9).
    ///
    /// # Errors
    /// The selection's own refusals; [`MorphAdmissionError::NothingToCancel`] when no recipient
    /// has a morph; `Invariant` for corrupt state.
    // PERFORMANCE RATIONALE:
    // Why: Recipients must act in entity id order, each once, but the selection is borrowed from
    //      the tick bundle in the order the player listed it.
    // What: The ids are copied into one sorted, deduplicated list per command.
    // Trade-off: One small allocation per cancel command, a player action and never a per-tick
    //            path, instead of a quadratic scan of the selection for each next id.
    pub(crate) fn cancel_morphs(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut ids = recipients.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let (mut minerals, mut gas, mut cancelled) = (0_u32, 0_u32, 0_usize);
        for id in ids {
            let refund = if self
                .entities
                .get(&id)
                .is_some_and(crate::Entity::is_morphing)
            {
                Some(self.cancel_unit_morph(id)?)
            } else {
                self.cancel_queued_morph(id)?
            };
            if let Some((m, g)) = refund {
                minerals = minerals.saturating_add(m);
                gas = gas.saturating_add(g);
                cancelled += 1;
            }
        }
        if cancelled == 0 {
            return Err(MorphAdmissionError::NothingToCancel.into());
        }
        Ok(GameCommandReceipt::Refunded { minerals, gas })
    }

    /// Cancels the queued morph job of the structure `id`, its last job, if it has one: the
    /// queue's cancel returns its share. Returns the refund.
    fn cancel_queued_morph(
        &mut self,
        id: EntityId,
    ) -> Result<Option<(u32, u32)>, ProductionInvariant> {
        let Some(index) = self.entities.get(&id).and_then(|entity| {
            let last = entity.production_queue.len().checked_sub(1)?;
            matches!(entity.production_queue[last].item, ProductionItem::Morph(_))
                .then(|| u32::try_from(last).ok())
                .flatten()
        }) else {
            return Ok(None);
        };
        Ok(self
            .cancel_production_job(id, index)?
            .map(|cancelled| (cancelled.refund_minerals, cancelled.refund_gas)))
    }

    /// Cancels the unit morph of `id` (D-5): returns the spec's share of the payment and the
    /// supply increment, and reverts the unit to its source, or, for a spec with `cancel_kills`,
    /// leaves it to die this tick with its life and shields at zero. Returns the refund.
    fn cancel_unit_morph(&mut self, id: EntityId) -> Result<(u32, u32), ProductionInvariant> {
        let state = |reason| ProductionInvariant::EntityState { entity: id, reason };
        let entity = self
            .entities
            .get(&id)
            .ok_or_else(|| state("cancelled morph disappeared"))?;
        let progress = entity
            .morph
            .ok_or_else(|| state("cancelled unit is not morphing"))?;
        // The refund and the release go to the player who paid (plan
        // `2026-12-08-control-spells` D-7: a unit controlled mid-morph refunds its own owner).
        let owner = entity.supply_owner();
        let slot = owner
            .slot()
            .ok_or(ProductionInvariant::InvalidPlayer { player: owner })?;
        let missing = |unit_type| ProductionInvariant::MissingArchetype {
            entity: id,
            unit_type,
        };
        let stage = self
            .catalog
            .get(entity.unit_type_id)
            .map_err(|_| missing(entity.unit_type_id))?;
        let source = self
            .catalog
            .get(progress.source)
            .map_err(|_| missing(progress.source))?;
        let spec = self.catalog.morph_spec(source, progress.target).ok_or(
            ProductionInvariant::InvalidDefinition {
                unit_type: progress.source,
                field: "morphs",
            },
        )?;
        let refund = (
            spec.refund_of(progress.paid_minerals),
            spec.refund_of(progress.paid_gas),
        );
        let kills = spec.cancel_kills;
        let overflow = || ProductionInvariant::Arithmetic {
            operation: "morph cancel refund",
        };
        let mut economy = self.player_resources[slot];
        economy.minerals = economy
            .minerals
            .checked_add(refund.0)
            .ok_or_else(overflow)?;
        economy.gas = economy.gas.checked_add(refund.1).ok_or_else(overflow)?;
        economy.supply_used = economy
            .supply_used
            .checked_sub(progress.supply_delta)
            .ok_or_else(overflow)?;
        let max_hp = self.effective_max_hp(source, owner);
        let Some(entity) = self.entities.get_mut(&id) else {
            return Err(state("cancelled morph disappeared"));
        };
        entity.morph = None;
        if kills {
            // The egg dies (5.0.14 `KillOnCancel`; Amendment 1 D-9): the reap of this tick
            // removes it with an ordinary death and releases its captured supply.
            entity.hp = SimScalar::ZERO;
            entity.shields = SimScalar::ZERO;
        } else {
            entity.rebind_archetype(stage, source, max_hp);
        }
        self.player_resources[slot] = economy;
        self.tracked_targets.release(id);
        Ok(refund)
    }
}

/// A unit morph's timing for an owner: the authored duration and random maximum, and the
/// random maximum after research ([`MorphTiming`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MorphTiming {
    /// The duration after research, exact ticks.
    ticks: SimScalar,
    /// The authored greatest random extra, exact ticks: the range drawn from.
    authored_max: SimScalar,
    /// The greatest random extra after research, exact ticks: the range the draw is scaled to.
    max: SimScalar,
}

/// The timing of `spec` for an owner who has completed `completed`: its authored duration and
/// random maximum plus the deltas of every re-timing in `unlocks` (the source archetype's
/// [`crate::upgrades::UpgradeCatalog::morph_timings`]) that names the spec's target and whose
/// upgrade is completed (plan `2026-12-15-hellbat-archon-battlecruiser` D-2). Catalog validation
/// keeps the duration positive and the maximum at least 0; the clamps only keep a catalog
/// mutated after validation runnable.
fn researched_morph_timing(
    spec: &MorphSpec,
    unlocks: &[MorphTimingUnlock],
    completed: &BTreeSet<String>,
) -> MorphTiming {
    let (ticks, max) = unlocks
        .iter()
        .filter(|unlock| unlock.into_slug == spec.into)
        .filter(|unlock| completed.contains(&unlock.upgrade_slug))
        .fold(
            (spec.ticks, spec.random_delay_max_ticks),
            |(ticks, max), unlock| {
                (
                    ticks.saturating_add(unlock.ticks_delta),
                    max.saturating_add(unlock.random_delay_max_delta),
                )
            },
        );
    MorphTiming {
        ticks: ticks.max(SimScalar::from_raw(1)),
        authored_max: spec.random_delay_max_ticks,
        max: max.max(SimScalar::ZERO),
    }
}

/// A starting unit morph's countdown, exact ticks: the researched duration plus a random extra
/// uniform over `0..=timing.max` ticks, drawn with `rng`, the world's seeded generator (5.0.14
/// `CAbilMorph` `RandomDelayMax`; plan `2026-12-15-hellbat-archon-battlecruiser` D-1).
///
/// A researched maximum of 0 draws nothing (plan P-3: Smart Servos takes the Hellion's extra to
/// 0), and neither does a morph authored without an extra, so every such morph keeps the
/// generator untouched. A positive researched maximum is drawn, as a mode channel's extra
/// (`world::abilities`, plan `2026-11-05-sc2-deviation-fixes` Amendment 31), over the authored
/// range and scaled to the researched one, so a research that changes the maximum without
/// removing it leaves the generator's stream as it was. The extra stays exact: a morph's
/// countdown is not rounded (plan `2026-12-02-morphs-larva-warpin-power` D-5).
fn morph_ticks(timing: MorphTiming, rng: &mut impl Rng) -> SimScalar {
    if timing.max <= SimScalar::ZERO {
        return timing.ticks;
    }
    let range = if timing.authored_max > SimScalar::ZERO {
        timing.authored_max
    } else {
        timing.max
    };
    let drawn = rng.gen_range::<i64, _>(0..=range.raw());
    // The scale `max ÷ range` in exact integer arithmetic; both are non-negative raws and the
    // quotient lies in 0..=max.
    let scaled = i128::from(drawn) * i128::from(timing.max.raw()) / i128::from(range.raw());
    let extra = SimScalar::from_raw(i64::try_from(scaled).unwrap_or(i64::MAX));
    timing.ticks.saturating_add(extra)
}

/// Finishes one unit morph whose countdown ended (D-5): the unit becomes the target, its life
/// and shields by fraction (filled when the spec heals), its energy the target's start energy
/// when the source had none, and the supply increment moves into the unit's captured supply.
fn finish_unit_morph(
    catalog: &UnitCatalog,
    upgrades: &sim_types::PerPlayer<sim_types::PlayerUpgradeState>,
    entity: &mut crate::Entity,
    progress: MorphProgress,
) -> Result<(), ProductionInvariant> {
    let missing = |unit_type| ProductionInvariant::MissingArchetype {
        entity: entity.id,
        unit_type,
    };
    let stage = catalog
        .get(entity.unit_type_id)
        .map_err(|_| missing(entity.unit_type_id))?;
    let source = catalog
        .get(progress.source)
        .map_err(|_| missing(progress.source))?;
    let target = catalog
        .get(progress.target)
        .map_err(|_| missing(progress.target))?;
    let spec = catalog.morph_spec(source, progress.target).ok_or(
        ProductionInvariant::InvalidDefinition {
            unit_type: progress.source,
            field: "morphs",
        },
    )?;
    let captured = entity
        .captured_supply_used
        .checked_add(progress.supply_delta)
        .ok_or(ProductionInvariant::Arithmetic {
            operation: "morph supply capture",
        })?;
    let hp_delta = SimWorld::upgrades_of(upgrades, entity.owner)
        .unit_stat_modifiers
        .get(&target.slug)
        .map_or(SimScalar::ZERO, |m| m.max_hp_delta);
    let max_hp = target.max_hp + hp_delta;
    let energy = morph_energy(entity.energy, source, target);
    entity.rebind_archetype(stage, target, max_hp);
    if spec.heal_on_finish {
        entity.hp = entity.max_hp;
        entity.shields = target.max_shields;
    }
    entity.energy = energy;
    entity.captured_supply_used = captured;
    entity.morph = None;
    Ok(())
}

/// The energy an entity has after morphing from `source` into `target` with `energy` (D-5,
/// D-6): the target's start energy when the source had no energy pool, else the energy kept,
/// capped at the target's maximum.
fn morph_energy(energy: SimScalar, source: &UnitArchetype, target: &UnitArchetype) -> SimScalar {
    if source.max_energy <= SimScalar::ZERO {
        target.start_energy
    } else {
        energy.min(target.max_energy)
    }
}

/// The player's economy after paying `increment` and taking `supply` now, or the shortage that
/// refuses the morph. Supply is checked only when the morph takes some now.
fn charge_morph(
    resources: &PlayerResources,
    increment: MorphIncrement,
    supply: Supply,
) -> Result<PlayerResources, GameCommandError> {
    if resources.minerals < increment.minerals {
        return Err(MorphAdmissionError::Minerals {
            required: increment.minerals,
            available: resources.minerals,
        }
        .into());
    }
    if resources.gas < increment.gas {
        return Err(MorphAdmissionError::Gas {
            required: increment.gas,
            available: resources.gas,
        }
        .into());
    }
    let used =
        resources
            .supply_used
            .checked_add(supply)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "morph supply",
            })?;
    if !supply.is_zero() && used > resources.supply_max {
        return Err(MorphAdmissionError::Supply {
            used: resources.supply_used,
            required: supply,
            capacity: resources.supply_max,
        }
        .into());
    }
    let mut economy = *resources;
    economy.minerals -= increment.minerals;
    economy.gas -= increment.gas;
    economy.supply_used = used;
    Ok(economy)
}

/// The supply the queued morph of structure `entity`, of archetype `source_type`, into `product`
/// holds while it runs (D-6, D-7): the target's supply less the source's.
pub(super) fn structure_morph_supply(
    catalog: &UnitCatalog,
    entity: EntityId,
    source_type: UnitTypeId,
    product: UnitTypeId,
) -> Result<Supply, ProductionInvariant> {
    let missing = |unit_type| ProductionInvariant::MissingArchetype { entity, unit_type };
    let source = catalog.get(source_type).map_err(|_| missing(source_type))?;
    let target = catalog.get(product).map_err(|_| missing(product))?;
    let count = catalog
        .morph_spec(source, product)
        .map_or(1, |spec| spec.count);
    UnitCatalog::morph_increment(source, target, count)
        .map(|increment| increment.supply)
        .ok_or(ProductionInvariant::InvalidDefinition {
            unit_type: source.unit_type_id,
            field: "morphs.into increment",
        })
}

/// Checks a queued structure morph job against its producer (D-6): the producer is a structure
/// whose archetype has a queue morph into the product, the job is the queue's last, and it holds
/// the supply increment exactly while it runs.
pub(super) fn validate_morph_job(
    catalog: &UnitCatalog,
    entity: &crate::Entity,
    source: &UnitArchetype,
    job: &ProductionJob,
    product: UnitTypeId,
) -> Result<(), ProductionInvariant> {
    let state = |reason| ProductionInvariant::EntityState {
        entity: entity.id,
        reason,
    };
    let queued = catalog
        .morph_spec(source, product)
        .is_some_and(|spec| spec.queue)
        && matches!(source.shape, ShapeKind::BuildingDome { .. });
    if !queued {
        return Err(state("producer no longer has its queued morph"));
    }
    if entity.production_queue.back() != Some(job) {
        return Err(state("a queued morph is not the queue's last job"));
    }
    let held = if job.in_production {
        structure_morph_supply(catalog, entity.id, entity.unit_type_id, product)?
    } else {
        Supply::ZERO
    };
    if held != job.reserved_supply {
        return Err(state("queued morph differs from reserved supply"));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{morph_ticks, researched_morph_timing, MorphTiming, MorphTimingUnlock};
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;
    use sim_types::{MorphSpec, SimScalar};
    use std::collections::BTreeSet;

    fn spec(ticks: f64, max: f64) -> MorphSpec {
        let mut spec: MorphSpec =
            ron::from_str("(into: \"t\", ticks: 1.0)").expect("invariant: a valid spec");
        spec.ticks = SimScalar::from_num(ticks);
        spec.random_delay_max_ticks = SimScalar::from_num(max);
        spec
    }

    fn unlock(upgrade: &str, into: &str, ticks: f64, max: f64) -> MorphTimingUnlock {
        MorphTimingUnlock {
            upgrade_slug: upgrade.to_owned(),
            into_slug: into.to_owned(),
            ticks_delta: SimScalar::from_num(ticks),
            random_delay_max_delta: SimScalar::from_num(max),
        }
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` D-2: only completed re-timings of the
    /// spec's own target apply, summed; the authored maximum stays the draw's range.
    #[test]
    fn a_retiming_applies_to_its_target_once_completed() {
        let spec = spec(71.5, 4.5);
        let unlocks = [
            unlock("servos", "t", -35.5, -4.5),
            unlock("servos", "other", -10.0, 0.0),
            unlock("later", "t", -1.0, 0.0),
        ];
        let none = BTreeSet::new();
        let done: BTreeSet<String> = ["servos".to_owned()].into();
        assert_eq!(
            researched_morph_timing(&spec, &unlocks, &none),
            MorphTiming {
                ticks: SimScalar::from_num(71.5),
                authored_max: SimScalar::from_num(4.5),
                max: SimScalar::from_num(4.5),
            }
        );
        assert_eq!(
            researched_morph_timing(&spec, &unlocks, &done),
            MorphTiming {
                ticks: SimScalar::from_num(36),
                authored_max: SimScalar::from_num(4.5),
                max: SimScalar::ZERO,
            }
        );
    }

    /// D-1: no extra draws nothing; an extra lands in `0..=max`, exact, and a halved maximum
    /// scales the same draw, consuming the same words of the generator.
    #[test]
    fn the_extra_is_drawn_exactly_and_scaled() {
        let timing = |max: f64| MorphTiming {
            ticks: SimScalar::from_num(10),
            authored_max: SimScalar::from_num(4),
            max: SimScalar::from_num(max),
        };
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        assert_eq!(morph_ticks(timing(0.0), &mut rng), SimScalar::from_num(10));
        assert_eq!(rng.get_word_pos(), 0, "a maximum of 0 draws nothing");
        for seed in 0..32 {
            let mut full = ChaCha8Rng::seed_from_u64(seed);
            let mut half = ChaCha8Rng::seed_from_u64(seed);
            let drawn = morph_ticks(timing(4.0), &mut full);
            let scaled = morph_ticks(timing(2.0), &mut half);
            assert!(drawn >= SimScalar::from_num(10) && drawn <= SimScalar::from_num(14));
            let extra = drawn - SimScalar::from_num(10);
            let halved = scaled - SimScalar::from_num(10);
            assert!(
                (extra / SimScalar::from_num(2) - halved).abs() <= SimScalar::from_raw(1),
                "seed {seed}"
            );
            assert_eq!(full.get_word_pos(), half.get_word_pos());
        }
    }
}
