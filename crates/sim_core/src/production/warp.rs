//! Warp-in: admission, the warp countdown, a lost field's refund, and gate charges (plan
//! `2026-12-02-morphs-larva-warpin-power` D-13 and Amendment 1; `StarCraft` II 5.0.14
//! `CAbilWarpTrain`, `CAbilWarpable`, `PowerUserWarpable`).
//!
//! # Responsibility
//! - **Admission** ([`SimWorld::admit_warp_in`]): `UnitOrder::WarpIn { product, point }` picks
//!   the lowest-id selected gate whose warp ability ([`sim_types::WarpTrainSpec`]) lists the
//!   product and that is free: powered, not morphing, its charge ready. Then the product's
//!   required structures; the point: the owner's level on the gate's network at least 1, the
//!   point seen by the owner, and free for the unit's body (ramps allowed, 5.0.14
//!   `IgnoreRampTest`); then minerals, gas and supply (no waiting). It pays, spends the gate's
//!   charge for the product's charge time, and spawns the unit at the point, not completed,
//!   immobile and unpushable, its life and shields at the spec's start fraction, with a
//!   [`WarpProgress`].
//! - **Countdown** (`step_warp`, run for each entity in `SimWorld::advance_morphs`, in
//!   `EntityId` order): a warping unit reads its owner's level at its centre on the gate's
//!   network. Level 0 loses the warp: the unit dies, its cost is refunded in full and the gate's
//!   charge made ready (Amendment 1, D-13; 5.0.14 `KillIfUnpowered`, `RefundFraction -1`). Level
//!   1 adds 1 to its progress, the fast level and up the spec's fast rate (3.2). Life and
//!   shields rise by the share of the remaining nine tenths that the progress covers; damage
//!   taken stays taken. At the spec's ticks the unit completes and is an ordinary unit.
//! - **Charges**: each tick a gate's charge falls by one tick towards ready.
//!
//! # How it fits
//! The economy's `admit_game_command` routes the order here; refusals are
//! [`WarpInAdmissionError`]s wrapped in `GameCommandError::WarpIn`. The power phase (run first in
//! the tick) supplies every level. The reap removes a unit killed by a lost field with an ordinary
//! death and releases its supply. Commands drop a warping unit from every order
//! (`GameCommandError::WarpingRecipient`), and the weapon, acquisition, cast and dash phases skip
//! it as they skip every entity that is not completed.
//!
//! # Invariants
//! - Admission writes nothing until every check has passed, so a refusal leaves the world
//!   byte-equal (checksum-equal).
//! - A warping unit's life and shields, undamaged, equal the start fraction of their maxima plus
//!   the rest in proportion to `progress ÷ total`, exactly: each tick adds the difference of two
//!   such values, so the sum telescopes and an undamaged unit completes at its maxima.
//! - No code names a unit: every rule reads the gate's spec (charter §3.3).

use super::ProductionInvariant;
use crate::catalog::UnitArchetype;
use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::entity::Entity;
use crate::power::PowerWorkspace;
use crate::{SimWorld, UnitCatalog};
use sim_map::SimMap;
use sim_types::Supply;
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, UnitTypeId, WarpTrainSpec};
use thiserror::Error;

/// A warp-in in progress, recorded on the warping unit (plan D-13). Hashed with the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarpProgress {
    /// The gate that warped the unit in, whose charge a lost field makes ready.
    pub gate: EntityId,
    /// The gate's archetype when it warped, whose warp ability rules the countdown.
    pub gate_type: UnitTypeId,
    /// Progress gained so far, exact.
    pub progress: SimScalar,
    /// Progress needed to complete: the spec's ticks, exact.
    pub total: SimScalar,
    /// Minerals paid, refunded in full if the field is lost.
    pub paid_minerals: u32,
    /// Gas paid, refunded in full if the field is lost.
    pub paid_gas: u32,
}

/// A gate's warp charge (plan D-13; 5.0.14 `WarpGateTrain` `Charge`, `CountMax 1`): the exact
/// ticks until it may warp again. Hashed with the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarpCharge {
    /// Exact ticks left until the charge is ready; ready at zero or below.
    pub remaining: SimScalar,
}

impl WarpCharge {
    /// A ready charge (5.0.14 `CountStart 1`: a new Warp Gate may warp at once).
    pub const READY: Self = Self {
        remaining: SimScalar::ZERO,
    };

    /// Whether the gate may warp now.
    #[must_use]
    pub fn is_ready(self) -> bool {
        self.remaining <= SimScalar::ZERO
    }
}

/// Why a warp-in changed nothing (plan D-13), wrapped by `GameCommandError::WarpIn`. Selection
/// refusals (missing, foreign, dead or carried recipients) are the game command's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum WarpInAdmissionError {
    /// The product is not in the catalog.
    #[error("unknown warp-in product {0:?}")]
    UnknownProduct(UnitTypeId),
    /// No selected completed gate warps this product in.
    #[error("no selected completed gate warps this in")]
    NoEligibleGate,
    /// The lowest-id eligible gate is a power user standing unpowered.
    #[error("gate {0:?} is unpowered")]
    Unpowered(EntityId),
    /// The lowest-id eligible gate is running a morph job.
    #[error("gate {0:?} is morphing")]
    Morphing(EntityId),
    /// The lowest-id eligible gate's charge is not ready.
    #[error("gate {0:?} is recharging")]
    Recharging(EntityId),
    /// A structure the product requires is missing: the first of them.
    #[error("missing prerequisite structure {0:?}")]
    MissingPrerequisite(UnitTypeId),
    /// The point is not in the owner's power field on the gate's network.
    #[error("the point is not in a power field")]
    NoPower,
    /// The owner does not see the point.
    #[error("the point is not visible")]
    NotVisible,
    /// The point does not take the unit: off its walkable ground or on another unit's body.
    #[error("the point is occupied or cannot be stood on")]
    Occupied,
    /// Minerals are insufficient; nothing is charged.
    #[error("insufficient minerals: need {required}, have {available}")]
    Minerals {
        /// The product's minerals.
        required: u32,
        /// Current minerals.
        available: u32,
    },
    /// Gas is insufficient; nothing is charged.
    #[error("insufficient gas: need {required}, have {available}")]
    Gas {
        /// The product's gas.
        required: u32,
        /// Current gas.
        available: u32,
    },
    /// The product's supply does not fit; nothing is charged (no waiting).
    #[error("insufficient supply: used {used}, requested {required}, capacity {capacity}")]
    Supply {
        /// Supply in use.
        used: Supply,
        /// The product's supply.
        required: Supply,
        /// Effective capacity.
        capacity: Supply,
    },
}

/// The gate a warp-in uses: its id and warp ability.
struct ChosenGate<'a> {
    id: EntityId,
    gate_type: UnitTypeId,
    spec: &'a WarpTrainSpec,
    charge_ticks: SimScalar,
}

impl SimWorld {
    /// Admits `UnitOrder::WarpIn { product, point }` from `player` for `recipients` (plan D-13;
    /// see the module).
    ///
    /// # Errors
    /// The selection's own refusals; [`WarpInAdmissionError`] for a warp-in refusal;
    /// `Invariant` for corrupt state. A refusal changes nothing.
    pub(crate) fn admit_warp_in(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
        point: SimVec2,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let slot = self.validate_selection(player, recipients)?;
        let arch = self
            .catalog
            .get(product)
            .map_err(|_| WarpInAdmissionError::UnknownProduct(product))?;
        let (cost_minerals, cost_gas, supply, max_shields) = (
            arch.mineral_cost,
            arch.gas_cost,
            arch.supply_cost,
            arch.max_shields,
        );
        let chosen = self.choose_gate(recipients, product)?;
        let (gate, gate_type, network) = (chosen.id, chosen.gate_type, chosen.spec.network);
        let (total, vital_start, recharge_ticks) = (
            chosen.spec.ticks,
            chosen.spec.vital_start,
            chosen.charge_ticks,
        );
        if let Some(missing) =
            self.missing_prerequisite(player, product, &arch.requires_structures)?
        {
            return Err(WarpInAdmissionError::MissingPrerequisite(missing).into());
        }
        if self.power_level_at(player, network, point) == 0 {
            return Err(WarpInAdmissionError::NoPower.into());
        }
        if !Self::sees_point(&self.map, &self.vision_maps, player, point, false) {
            return Err(WarpInAdmissionError::NotVisible.into());
        }
        self.validate_supply_ledger()?;
        let resources = self.player_resources[slot];
        if resources.minerals < cost_minerals {
            return Err(WarpInAdmissionError::Minerals {
                required: cost_minerals,
                available: resources.minerals,
            }
            .into());
        }
        if resources.gas < cost_gas {
            return Err(WarpInAdmissionError::Gas {
                required: cost_gas,
                available: resources.gas,
            }
            .into());
        }
        let used =
            resources
                .supply_used
                .checked_add(supply)
                .ok_or(ProductionInvariant::Arithmetic {
                    operation: "warp-in supply",
                })?;
        if !supply.is_zero() && used > resources.supply_max {
            return Err(WarpInAdmissionError::Supply {
                used: resources.supply_used,
                required: supply,
                capacity: resources.supply_max,
            }
            .into());
        }
        let mut prepared = self.prepare_spawn(product, player, point, Supply::ZERO)?;
        if !self.point_takes_unit(&prepared.entity, point)? {
            return Err(WarpInAdmissionError::Occupied.into());
        }
        // Every check has passed: pay, spend the charge and place the warping unit.
        prepared.economy.minerals -= cost_minerals;
        prepared.economy.gas -= cost_gas;
        let unit = &mut prepared.entity;
        unit.is_completed = false;
        unit.is_immobile = true;
        unit.unpushable = true;
        unit.hp = start_vital(unit.max_hp, vital_start);
        unit.shields = start_vital(max_shields, vital_start);
        unit.warp = Some(WarpProgress {
            gate,
            gate_type,
            progress: SimScalar::ZERO,
            total,
            paid_minerals: cost_minerals,
            paid_gas: cost_gas,
        });
        if let Some(entity) = self.entities.get_mut(&gate) {
            entity.warp_charge = WarpCharge {
                remaining: recharge_ticks,
            };
        }
        self.commit_spawn(prepared);
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    }

    /// The lowest-id selected gate that warps `product` in and is free; when an eligible one
    /// (completed, with `product` in its warp ability) is not free, the lowest-id one's reason.
    fn choose_gate(
        &self,
        recipients: &[EntityId],
        product: UnitTypeId,
    ) -> Result<ChosenGate<'_>, GameCommandError> {
        let mut free: Option<ChosenGate<'_>> = None;
        let mut refused: Option<(EntityId, WarpInAdmissionError)> = None;
        for &id in recipients {
            let Some(entity) = self.entities.get(&id) else {
                continue;
            };
            let gate = self.catalog.get(entity.unit_type_id).map_err(|_| {
                ProductionInvariant::MissingArchetype {
                    entity: id,
                    unit_type: entity.unit_type_id,
                }
            })?;
            let Some((spec, warp)) = gate
                .capabilities
                .warp_train
                .as_ref()
                .and_then(|spec| spec.product(product).map(|warp| (spec, warp)))
            else {
                continue;
            };
            if !entity.is_completed {
                continue;
            }
            match self.gate_busy(entity) {
                Some(reason) => {
                    if refused.is_none_or(|(first, _)| id < first) {
                        refused = Some((id, reason));
                    }
                }
                None => {
                    if free.as_ref().is_none_or(|chosen| id < chosen.id) {
                        free = Some(ChosenGate {
                            id,
                            gate_type: gate.unit_type_id,
                            spec,
                            charge_ticks: warp.charge_ticks,
                        });
                    }
                }
            }
        }
        free.ok_or_else(|| {
            refused
                .map_or(WarpInAdmissionError::NoEligibleGate, |(_, reason)| reason)
                .into()
        })
    }

    /// Why the completed, eligible gate `entity` cannot warp now, if it cannot.
    fn gate_busy(&self, entity: &Entity) -> Option<WarpInAdmissionError> {
        let id = entity.id;
        if self.is_unpowered(id) {
            Some(WarpInAdmissionError::Unpowered(id))
        } else if matches!(
            entity.production_queue.back(),
            Some(super::ProductionJob {
                item: super::ProductionItem::Morph(_),
                ..
            })
        ) {
            Some(WarpInAdmissionError::Morphing(id))
        } else if !entity.warp_charge.is_ready() {
            Some(WarpInAdmissionError::Recharging(id))
        } else {
            None
        }
    }

    /// Refunds and kills every unit in `lost` (warps whose field was lost this tick, in
    /// `EntityId` order): the owner gets the payment back in full and the gate's charge is made
    /// ready (Amendment 1, D-13); the unit's life and shields go to zero, so the reap of this
    /// tick removes it with an ordinary death and releases its supply.
    pub(crate) fn lose_warps(&mut self, lost: &[EntityId]) {
        for &id in lost {
            if let Err(error) = self.lose_warp(id) {
                self.report_production_failure(error);
            }
        }
    }

    fn lose_warp(&mut self, id: EntityId) -> Result<(), ProductionInvariant> {
        let state = |reason| ProductionInvariant::EntityState { entity: id, reason };
        let entity = self
            .entities
            .get(&id)
            .ok_or_else(|| state("a lost warp's unit disappeared"))?;
        let warp = entity
            .warp
            .ok_or_else(|| state("a lost warp's unit is not warping"))?;
        // The ledger that counts it (plan `2026-12-08-control-spells` D-7).
        let owner = entity.supply_owner();
        let slot = owner
            .slot()
            .ok_or(ProductionInvariant::InvalidPlayer { player: owner })?;
        let overflow = || ProductionInvariant::Arithmetic {
            operation: "lost warp refund",
        };
        let mut economy = self.player_resources[slot];
        economy.minerals = economy
            .minerals
            .checked_add(warp.paid_minerals)
            .ok_or_else(overflow)?;
        economy.gas = economy
            .gas
            .checked_add(warp.paid_gas)
            .ok_or_else(overflow)?;
        self.player_resources[slot] = economy;
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.warp = None;
            entity.hp = SimScalar::ZERO;
            entity.shields = SimScalar::ZERO;
        }
        if let Some(gate) = self.entities.get_mut(&warp.gate) {
            gate.warp_charge = WarpCharge::READY;
        }
        Ok(())
    }
}

/// `max × fraction`, a warping unit's starting vital.
fn start_vital(max: SimScalar, fraction: SimScalar) -> SimScalar {
    max.saturating_mul(fraction)
}

/// What a warping unit's vital of maximum `max` stands at, undamaged, at progress `fraction`
/// (0 to 1) of a warp that starts it at `start` of `max`.
fn built_vital(max: SimScalar, start: SimScalar, fraction: SimScalar) -> SimScalar {
    let first = start_vital(max, start);
    first + (max - first).saturating_mul(fraction)
}

/// The share of a warp that `progress` of `total` covers, at most 1.
fn share(progress: SimScalar, total: SimScalar) -> SimScalar {
    if progress >= total {
        SimScalar::ONE
    } else {
        progress.saturating_div(total).min(SimScalar::ONE)
    }
}

/// What one tick of the warp countdown did to a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WarpStep {
    /// The unit was not warping, or is still warping.
    Continues,
    /// The field under the unit is lost: the caller refunds and kills it ([`SimWorld::lose_warps`]).
    Lost,
}

/// Counts the gate charge of the living `entity` down by one tick at its production rate
/// (5.0.14 `RateMultiplierArray` `Charge`) and steps its warp, if it is
/// warping (see the module): the progress at its owner's level on the gate's network, the vitals
/// in proportion, completion at the total. A lost field is returned for the caller.
///
/// # Errors
/// [`ProductionInvariant`] when the gate's archetype or warp ability or the unit's archetype is
/// missing.
pub(crate) fn step_warp(
    entity: &mut Entity,
    catalog: &UnitCatalog,
    power: &PowerWorkspace,
    map: &SimMap,
) -> Result<WarpStep, ProductionInvariant> {
    if !entity.warp_charge.is_ready() {
        let rate = entity.status_modifiers().production_rate_factor;
        entity.warp_charge.remaining = (entity.warp_charge.remaining - rate).max(SimScalar::ZERO);
    }
    let Some(warp) = entity.warp else {
        return Ok(WarpStep::Continues);
    };
    let gate: &UnitArchetype =
        catalog
            .get(warp.gate_type)
            .map_err(|_| ProductionInvariant::MissingArchetype {
                entity: entity.id,
                unit_type: warp.gate_type,
            })?;
    let spec =
        gate.capabilities
            .warp_train
            .as_ref()
            .ok_or(ProductionInvariant::InvalidDefinition {
                unit_type: warp.gate_type,
                field: "warp_train",
            })?;
    let level = power.level_at(map, entity.owner, spec.network, entity.position);
    if level == 0 {
        return Ok(WarpStep::Lost);
    }
    let unit =
        catalog
            .get(entity.unit_type_id)
            .map_err(|_| ProductionInvariant::MissingArchetype {
                entity: entity.id,
                unit_type: entity.unit_type_id,
            })?;
    let progress = (warp.progress + spec.rate_at(level)).min(warp.total);
    let (before, after) = (
        share(warp.progress, warp.total),
        share(progress, warp.total),
    );
    let hp_gain = built_vital(entity.max_hp, spec.vital_start, after)
        - built_vital(entity.max_hp, spec.vital_start, before);
    let shield_gain = built_vital(unit.max_shields, spec.vital_start, after)
        - built_vital(unit.max_shields, spec.vital_start, before);
    entity.hp = (entity.hp + hp_gain).min(entity.max_hp);
    entity.shields = (entity.shields + shield_gain).min(unit.max_shields);
    if progress >= warp.total {
        entity.warp = None;
        entity.is_completed = true;
        let immobile = unit.is_immobile_by_default();
        entity.is_immobile = immobile;
        entity.unpushable = immobile;
    } else {
        entity.warp = Some(WarpProgress { progress, ..warp });
    }
    Ok(WarpStep::Continues)
}

#[cfg(test)]
mod tests {
    use super::{built_vital, share, start_vital, WarpCharge};
    use sim_types::SimScalar;

    #[test]
    fn vitals_start_at_the_fraction_and_telescope_to_the_maximum() {
        let max = SimScalar::from_i32(150);
        let start = SimScalar::from_num(0.1);
        let total = SimScalar::from_num(285.714);
        assert_eq!(
            start_vital(max, start),
            built_vital(max, start, SimScalar::ZERO)
        );
        let mut hp = start_vital(max, start);
        let mut progress = SimScalar::ZERO;
        while progress < total {
            let next = (progress + SimScalar::ONE).min(total);
            hp += built_vital(max, start, share(next, total))
                - built_vital(max, start, share(progress, total));
            progress = next;
        }
        assert_eq!(
            hp, max,
            "an undamaged warp completes at the maximum exactly"
        );
    }

    #[test]
    fn a_share_never_passes_one() {
        let total = SimScalar::from_i32(10);
        assert_eq!(share(SimScalar::from_i32(5), total), SimScalar::HALF);
        assert_eq!(share(SimScalar::from_i32(12), total), SimScalar::ONE);
    }

    #[test]
    fn a_charge_is_ready_at_zero_or_below() {
        assert!(WarpCharge::READY.is_ready());
        assert!(!WarpCharge {
            remaining: SimScalar::from_raw(1)
        }
        .is_ready());
    }
}
