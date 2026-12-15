//! Research jobs: admission and completion over the shared production queue.
//!
//! An upgrade is one more job in a structure's FIFO queue. It is admitted by the same
//! recipient selection, payment and commit as training, and cancelled by the same refund.
//! What differs is only what it needs and delivers: no supply, and an upgrade instead of a
//! unit.
//!
//! # Invariants
//! - Research is idempotent: an upgrade a player owns, or has in any queue, is refused, so
//!   no effect can apply twice.
//! - A tiered upgrade needs the tier below it to have finished.
//! - A job whose research cannot be applied is removed and refunded with a diagnostic, so a
//!   malformed upgrade cannot hold a queue forever or swallow the payment.

use super::{
    AdmittedJob, ProductionAdmissionError, ProductionInvariant, ProductionItem, ProductionJob,
    ProductionReceipt,
};
use crate::upgrades::{UpgradeDef, UpgradeId};
use crate::SimWorld;
use sim_types::{
    EntityId, OptionLock, PlayerId, PlayerUpgradeState, Supply, UnitTypeId, UpgradeEffect,
};

/// Whether `def` is a tier whose preceding tier `state` has not finished.
fn tier_locked(def: &UpgradeDef, state: &PlayerUpgradeState) -> bool {
    def.effects.iter().any(|effect| {
        let (held, level) = match effect {
            UpgradeEffect::WeaponDamageLevel {
                weapon_class,
                level,
            } => (state.weapon_levels.get(weapon_class).copied(), *level),
            UpgradeEffect::ArmorLevel { armor_class, level } => {
                (state.armor_levels.get(armor_class).copied(), *level)
            }
            UpgradeEffect::ShieldLevel { level } => (Some(state.shield_level), *level),
            UpgradeEffect::ModifyUnitStat { .. }
            | UpgradeEffect::UnlockAbility { .. }
            | UpgradeEffect::WeaponHitEffect { .. }
            | UpgradeEffect::ModifyTransport { .. }
            | UpgradeEffect::ModifyModeTiming { .. }
            | UpgradeEffect::ModifyMorphTiming { .. }
            | UpgradeEffect::ModifyModeMotion { .. }
            | UpgradeEffect::ModifyWeapon { .. }
            | UpgradeEffect::ModifyAbilityRange { .. } => return false,
        };
        held.unwrap_or(0).saturating_add(1) < level
    })
}

impl SimWorld {
    /// Admits one research job to the first completed selected structure that researches it.
    ///
    /// All selections must exist, be alive and owned. Minerals and gas are taken now; research
    /// reserves no supply. The upgrade applies when the countdown ends.
    ///
    /// # Errors
    /// Rejections preserve authoritative state. Corruption additionally emits a fatal diagnostic.
    pub fn try_queue_research(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        upgrade: UpgradeId,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        if let Err(source) = self.validate_transport_links() {
            let error = ProductionInvariant::Transport(source);
            self.report_production_failure(error.clone());
            return Err(error.into());
        }
        self.queue_research_prevalidated(player, recipients, upgrade)
    }

    // Public wrapper or normal tick validated relations; admission forbids passenger work.
    pub(crate) fn queue_research_prevalidated(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        upgrade: UpgradeId,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        let admitted = self.prepare_research(player, recipients, upgrade);
        self.commit_job(admitted)
    }

    /// Whether `upgrade` waits in any queue of `player`, across all structures.
    fn upgrade_is_queued(&self, player: PlayerId, upgrade: UpgradeId) -> bool {
        self.entities
            .values()
            .filter(|entity| entity.owner == player)
            .flat_map(|entity| &entity.production_queue)
            .any(|job| job.item == ProductionItem::Research(upgrade))
    }

    /// What would make `prepare_research` refuse `def` whichever structure was chosen, if
    /// anything. Money is not a lock.
    ///
    /// `completed` holds `player`'s completed types, sorted. `prepare_research` keeps its own
    /// typed errors, and an agreement test over real commands keeps the two in step.
    pub(crate) fn upgrade_lock(
        &self,
        player: PlayerId,
        def: &UpgradeDef,
        completed: &[UnitTypeId],
    ) -> Option<OptionLock> {
        let state = self.player_upgrades.get(player)?;
        if state.completed_upgrade_slugs.contains(&def.slug) {
            return Some(OptionLock::Researched);
        }
        if self.upgrade_is_queued(player, def.upgrade_id) {
            return Some(OptionLock::Researching);
        }
        if tier_locked(def, state) {
            return Some(OptionLock::TierLocked);
        }
        self.prerequisite_lock(&def.requires_structures, completed)
    }

    fn prepare_research(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
        upgrade: UpgradeId,
    ) -> Result<AdmittedJob, ProductionAdmissionError> {
        let Some(slot) = player.slot() else {
            return Err(ProductionAdmissionError::InvalidPlayer(player));
        };
        let resources = &self.player_resources[slot];
        let def = self
            .upgrade_catalog
            .get_by_id(upgrade)
            .ok_or(ProductionAdmissionError::UnknownUpgrade(upgrade))?;
        let producer = self
            .select_producer(player, recipients, |source| {
                Ok(source.researches_upgrades.contains(&def.slug))
            })?
            .ok_or(ProductionAdmissionError::NoEligibleResearcher(upgrade))?;
        let state = &self.player_upgrades[slot];
        if state.completed_upgrade_slugs.contains(&def.slug) {
            return Err(ProductionAdmissionError::UpgradeAlreadyResearched(upgrade));
        }
        if self.upgrade_is_queued(player, upgrade) {
            return Err(ProductionAdmissionError::UpgradeAlreadyQueued(upgrade));
        }
        if tier_locked(def, state) {
            return Err(ProductionAdmissionError::UpgradeTierLocked(upgrade));
        }
        self.validate_supply_ledger()?;
        let source = self
            .entities
            .get(&producer)
            .ok_or(ProductionInvariant::EntityState {
                entity: producer,
                reason: "selected researcher disappeared during preparation",
            })?;
        let job = ProductionJob {
            item: ProductionItem::Research(upgrade),
            remaining_ticks: def.research_ticks,
            total_ticks: def.research_ticks,
            reserved_supply: Supply::ZERO,
            in_production: source.production_queue.is_empty(),
            paid_minerals: def.mineral_cost,
            paid_gas: def.gas_cost,
        };
        super::lifecycle::validate_job_source(
            &self.catalog,
            &self.upgrade_catalog,
            &self.map,
            source,
            &job,
        )?;
        if let Some(missing) =
            self.missing_prerequisite(player, source.unit_type_id, &def.requires_structures)?
        {
            return Err(ProductionAdmissionError::MissingPrerequisite(missing));
        }
        let economy = Self::charge_job(resources, &job)?;
        Ok((ProductionReceipt { producer, job }, slot, economy))
    }

    /// Applies a finished research job, or refunds it with a diagnostic if it cannot apply.
    pub(super) fn complete_research(
        &mut self,
        producer: EntityId,
        owner: PlayerId,
        upgrade: UpgradeId,
        job: &ProductionJob,
    ) {
        let slug = self
            .upgrade_catalog
            .get_by_id(upgrade)
            .map(|def| def.slug.clone());
        let applied = slug.is_some_and(|slug| self.research_upgrade(owner, &slug).is_ok());
        if applied {
            if let Some(entity) = self.entities.get_mut(&producer) {
                if entity.production_queue.front() == Some(job) {
                    entity.production_queue.pop_front();
                }
            }
            return;
        }
        self.report_production_failure(ProductionInvariant::EntityState {
            entity: producer,
            reason: "finished research could not be applied and was refunded",
        });
        if let Err(source) = self.cancel_production_job(producer, 0) {
            self.report_production_failure(source);
        }
    }
}
