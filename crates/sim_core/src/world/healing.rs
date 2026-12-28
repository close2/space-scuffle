//! The healing pass: restoring a vital of a unit over time while the healer's order is the cast
//! (plan `2026-12-16-heal-and-repair` D-1 to D-5; 5.0.14 `CEffectCreateHealer`, the Medivac's
//! Heal, the SCV's Repair and the Shield Battery's Recharge; B-382, B-385).
//!
//! # Responsibility
//! A cast of an ability whose effect is a [`sim_types::HealerSpec`] commits through the targeted
//! cast pipeline (`world/casts.rs`, `world/abilities.rs`) and records a [`HealingState`] on its
//! caster; the caster's order stays the cast. Each tick [`SimWorld::run_healing`] visits every
//! healer in ascending `EntityId` and, in order:
//! 1. ends the healing when the caster's front order is no longer the cast
//!    ([`HealEnd::Ordered`]), the caster is dead, gone, loaded, stunned or
//!    unpowered ([`HealEnd::CasterLost`]), the target is dead, gone or loaded ([`HealEnd::TargetLost`]),
//!    or the target no longer passes the ability's filter or is not seen by the caster's owner
//!    ([`HealEnd::TargetRefused`]);
//! 2. restores nothing while the target's edge is beyond `cast_range + range_slop` of the
//!    caster's edge (the movement phase walks the caster back into reach, D-5), or, for a caster
//!    that holds position or cannot walk, ends with [`HealEnd::OutOfReach`];
//! 3. otherwise restores the least of the rate, the missing points and what the payer can
//!    afford, and pays for it (D-2, D-3);
//! 4. ends with [`HealEnd::Full`] when the target is full, [`HealEnd::OutOfEnergy`] when the
//!    caster's energy limited the restore, and [`HealEnd::Unaffordable`] when the owner's bank
//!    cannot pay the next whole mineral or gas (in which case nothing is restored that tick).
//!
//! A healer that cannot walk (a structure) is not run by the movement phase, so its cast, ordered
//! or started by itself, commits at once ([`SimWorld::heal_in_place`]) or is dropped.
//!
//! An ended healing completes its order, so the queue advances, and is published as a
//! [`HealEndRecord`] ([`SimWorld::heal_ends`]).
//!
//! # How it fits
//! The production phase (`world/upkeep.rs`) calls [`SimWorld::run_healing`] after the effect
//! sub-steps and the channel pass, before the unit tasks, acquisition and movement read the
//! caster. Admission reads [`SimWorld::healer_admits_target`] (a damaged target whose rate is
//! defined; Q0232 U-71 (a)); the movement phase reads [`Entity::heals_by_front_order`] to keep a
//! committed healer in reach instead of casting again. The autocast that starts a healing by
//! itself is `world/heal_autocast.rs`.
//!
//! # Invariants
//! - Healers are visited in ascending `EntityId`; each touches only its own state, its target's
//!   healed vital and its payer (its own energy, or its owner's bank), so the pass is deterministic and
//!   the bank is drawn in id order.
//! - Restoring never raises a vital above its maximum, never drives energy or a bank below
//!   zero, and is not damage: it touches neither `ticks_since_last_damage` nor any shield delay.
//! - A repair's running cost is held per healer in [`HealingState::owed`]; only whole units
//!   leave the bank, and the remainder under one is dropped when the healing ends (Q0232 U-69
//!   (a)).
//! - No code names a unit or an ability: every rule reads the ability's [`sim_types::HealerSpec`]
//!   (charter §3.3).

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::SimWorld;
use sim_types::{
    AbilitySpec, EntityId, HealDrain, HealedVital, HealerSpec, SimScalar, Tick, UnitOrder,
};

/// A healing in progress on its caster (plan D-4): which ability, at which unit, and the repair
/// cost accrued and not yet taken from the bank. Hashed (schema 95).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HealingState {
    /// The ability's index on the caster's archetype.
    pub ability: u8,
    /// The unit restored.
    pub target: EntityId,
    /// The running cost not yet paid, minerals then gas, each below one after a tick's
    /// payment (D-3; zero for an energy drain).
    pub owed: [SimScalar; 2],
}

/// Why a healing ended (plan §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealEnd {
    /// The target reached its maximum.
    Full,
    /// The owner's bank could not pay the next whole mineral or gas.
    Unaffordable,
    /// The caster's energy limited the restore.
    OutOfEnergy,
    /// The target died, vanished or was loaded.
    TargetLost,
    /// The target no longer passes the ability's filter or is not seen by the caster's owner.
    TargetRefused,
    /// The caster died, vanished, was loaded or stunned, or lost its power.
    CasterLost,
    /// The caster's front order is no longer the cast: another order replaced it.
    Ordered,
    /// The caster holds position or cannot walk, and its target left reach: a holding unit never
    /// walks after it (plan `2026-12-16-heal-and-repair` As built; owner rule: Hold Position never moves).
    OutOfReach,
}

/// One healing that ended in the current tick (plan §5): published for tests and the feed,
/// unhashed, cleared at the tick's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HealEndRecord {
    /// The tick it ended.
    pub tick: Tick,
    /// The healer.
    pub caster: EntityId,
    /// The unit it restored.
    pub target: EntityId,
    /// The ability's index on the caster's archetype.
    pub ability: u8,
    /// Why it ended.
    pub end: HealEnd,
}

/// What one healer does on one tick, read without mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HealStep {
    /// The healing ends without restoring anything.
    End(HealEnd),
    /// The target is out of reach: nothing is restored this tick.
    Pause,
    /// `points` are restored to `target` and paid; the healing ends afterwards with `then` if
    /// set.
    Restore {
        /// The unit restored.
        target: EntityId,
        /// Points restored.
        points: SimScalar,
        /// The payment.
        payment: Payment,
        /// The end that follows the restore, if any.
        then: Option<HealEnd>,
    },
}

/// How one tick's restore is paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Payment {
    /// The caster's energy falls by this much.
    Energy(SimScalar),
    /// The owner's bank loses these whole minerals and gas, and the healer's running cost
    /// becomes `owed`.
    Bank {
        /// Whole minerals and gas taken.
        whole: [u32; 2],
        /// The running cost left, each below one.
        owed: [SimScalar; 2],
    },
}

impl Entity {
    /// Whether this unit's front order is the cast its healing state records: a
    /// `CastAbility` of the same ability at the same unit (plan D-4, D-5). The movement phase
    /// keeps such a caster in reach instead of casting again.
    #[must_use]
    pub fn heals_by_front_order(&self) -> bool {
        self.healing.is_some_and(|state| {
            matches!(
                self.order_queue.front(),
                Some(&UnitOrder::CastAbility {
                    ability_index,
                    target_entity: Some(target),
                    ..
                }) if ability_index == state.ability && target == state.target
            )
        })
    }

    /// Completes a cast order that has just run: pops the front order, unless the cast
    /// committed a healing, whose order stays until the healing ends (plan D-4).
    pub(crate) fn complete_cast_order(&mut self) {
        if !self.heals_by_front_order() {
            self.order_queue.pop_front();
        }
    }

    /// Records the healing a committed cast of the healer ability at `ability_index` on
    /// `target` starts (plan D-4): the order stays the cast, nothing is owed yet, and the
    /// healing pass restores and pays from this tick's upkeep on. A cast without a target
    /// records nothing.
    pub(crate) fn begin_healing(&mut self, ability_index: u8, target: Option<EntityId>) {
        self.healing = target.map(|target| HealingState {
            ability: ability_index,
            target,
            owed: [SimScalar::ZERO; 2],
        });
    }

    /// The healing this unit performs, if any (plan D-4).
    #[must_use]
    pub const fn healing(&self) -> Option<HealingState> {
        self.healing
    }
}

impl SimWorld {
    /// The healings that ended in the current tick, in the order they ended (plan §5).
    #[must_use]
    pub fn heal_ends(&self) -> &[HealEndRecord] {
        &self.effect_scratch.heal_ends
    }

    /// Whether a healer ability `ability` may be cast at `target` beyond its filter (plan D-2,
    /// V-3, Q0232 U-71 (a)): the target misses some of the healed vital and, for a build-time
    /// rate, its archetype was built in more than 0 ticks. `true` for every other ability.
    pub(crate) fn healer_admits_target(&self, ability: &AbilitySpec, target: &Entity) -> bool {
        let Some(spec) = ability.effect.healer() else {
            return true;
        };
        let Ok(arch) = self.catalog.get(target.unit_type_id) else {
            return false;
        };
        let (current, max) = healed_vital(spec, target, arch);
        current < max && spec.rate_per_tick(max, arch.build_time_ticks).is_some()
    }

    /// Commits the healer cast at the front of `caster`'s orders at once, for a caster that cannot
    /// walk (module docs): the healing starts and keeps the order, or, when the cast is refused,
    /// the order is dropped. `caster`'s front order is the cast of the ability at `ability_index`
    /// on `target`.
    pub(crate) fn heal_in_place(&mut self, caster: EntityId, ability_index: u8, target: EntityId) {
        if self.execute_ability_prevalidated(caster, ability_index, None, Some(target)) {
            return;
        }
        if let Some(entity) = self.entities.get_mut(&caster) {
            entity.order_queue.pop_front();
        }
    }

    /// Steps every healer by one tick in ascending id (see the module docs).
    pub(crate) fn run_healing(&mut self) {
        self.effect_scratch.heal_ends.clear();
        // PERFORMANCE RATIONALE:
        // Why: Healers are few (a support aircraft, a handful of workers), and the tick must not
        //      allocate in the steady state.
        // What: One pass finds whether any healer exists; only then are their ids copied into a
        //      retained scratch list, in ascending id, and stepped.
        // Trade-off: A world with a healer walks the entities twice that tick; the list grows to
        //      its high-water mark once.
        if self
            .entities
            .values()
            .all(|entity| entity.healing.is_none())
        {
            return;
        }
        let mut healers = std::mem::take(&mut self.effect_scratch.healers);
        healers.clear();
        healers.extend(
            self.entities
                .values()
                .filter(|entity| entity.healing.is_some())
                .map(|entity| entity.id),
        );
        for &caster in &healers {
            let Some(state) = self.entities.get(&caster).and_then(|entity| entity.healing) else {
                continue;
            };
            let step = self.heal_step_of(caster, state);
            self.apply_heal_step(caster, state, step);
        }
        self.effect_scratch.healers = healers;
    }

    /// What `caster`'s healing `state` does this tick (steps 1 to 4 of the module docs), read
    /// without mutation.
    fn heal_step_of(&self, caster: EntityId, state: HealingState) -> HealStep {
        let Some(entity) = self.entities.get(&caster) else {
            return HealStep::End(HealEnd::CasterLost);
        };
        if !entity.is_alive()
            || entity.is_hidden()
            || entity.status_modifiers().stun
            || self.is_unpowered(caster)
        {
            return HealStep::End(HealEnd::CasterLost);
        }
        if !entity.heals_by_front_order() {
            return HealStep::End(HealEnd::Ordered);
        }
        let Some(ability) = self.cast_ability(entity, state.ability) else {
            return HealStep::End(HealEnd::CasterLost);
        };
        let Some(spec) = ability.effect.healer() else {
            return HealStep::End(HealEnd::CasterLost);
        };
        let Some(target) = crate::effects::filter::unit_target(&self.entities, state.target) else {
            return HealStep::End(HealEnd::TargetLost);
        };
        if !self.unit_target_admitted(entity, ability, state.ability, target.id) {
            return HealStep::End(HealEnd::TargetRefused);
        }
        if !self.heal_target_in_reach(entity, ability, spec, target) {
            // A holding healer does not follow (Hold Position never moves); a structure cannot.
            return if entity.is_on_hold() || self.is_immobile_caster(caster) {
                HealStep::End(HealEnd::OutOfReach)
            } else {
                HealStep::Pause
            };
        }
        self.heal_restore(entity, spec, target, state)
    }

    /// Whether `target`'s edge lies within `cast_range + range_slop` of `caster`'s edge (plan
    /// D-4 step 2, D-5).
    fn heal_target_in_reach(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        spec: &HealerSpec,
        target: &Entity,
    ) -> bool {
        let radius = self
            .catalog
            .get(target.unit_type_id)
            .map_or(SimScalar::ZERO, |arch| arch.collision_radius);
        let reach = self
            .cast_reach(caster, ability, radius)
            .saturating_add(spec.range_slop);
        crate::movement::math::within_distance(
            caster.position,
            target.position,
            i128::from(reach.raw()),
        )
    }

    /// The restore of a healer in reach (plan D-4 steps 3 and 4): the least of the rate, the
    /// missing points and what the payer affords, its payment, and the end that follows.
    fn heal_restore(
        &self,
        caster: &Entity,
        spec: &HealerSpec,
        target: &Entity,
        state: HealingState,
    ) -> HealStep {
        let Ok(arch) = self.catalog.get(target.unit_type_id) else {
            return HealStep::End(HealEnd::TargetLost);
        };
        let (current, max) = healed_vital(spec, target, arch);
        let missing = max.saturating_sub(current).max(SimScalar::ZERO);
        if missing == SimScalar::ZERO {
            return HealStep::End(HealEnd::Full);
        }
        let Some(rate) = spec.rate_per_tick(max, arch.build_time_ticks) else {
            return HealStep::End(HealEnd::TargetRefused);
        };
        let wanted = rate.min(missing);
        let full_after = |points: SimScalar| (points >= missing).then_some(HealEnd::Full);
        match spec.drain {
            HealDrain::CasterEnergy { per_point } => {
                let affordable = if per_point > SimScalar::ZERO {
                    caster
                        .energy
                        .max(SimScalar::ZERO)
                        .checked_div(per_point)
                        .unwrap_or(SimScalar::MAX)
                } else {
                    SimScalar::MAX
                };
                let points = sim_types::restored_this_tick(rate, missing, affordable);
                let cost = points.saturating_mul(per_point);
                let then = if affordable < wanted {
                    Some(HealEnd::OutOfEnergy)
                } else {
                    full_after(points)
                };
                HealStep::Restore {
                    target: target.id,
                    points,
                    payment: Payment::Energy(cost),
                    then,
                }
            }
            HealDrain::OwnerResources { cost_fraction } => {
                let costs = [arch.mineral_cost, arch.gas_cost];
                let bank = self
                    .player_resources
                    .get(caster.owner)
                    .map_or([0, 0], |resources| [resources.minerals, resources.gas]);
                let Some((whole, owed)) =
                    repair_payment(wanted, cost_fraction, costs, arch.max_hp, state.owed)
                else {
                    return HealStep::End(HealEnd::TargetRefused);
                };
                if whole[0] > bank[0] || whole[1] > bank[1] {
                    return HealStep::End(HealEnd::Unaffordable);
                }
                HealStep::Restore {
                    target: target.id,
                    points: wanted,
                    payment: Payment::Bank { whole, owed },
                    then: full_after(wanted),
                }
            }
        }
    }

    /// Applies `step` to `caster`'s healing `state`: restores and pays, then ends the healing
    /// when the step says so.
    fn apply_heal_step(&mut self, caster: EntityId, state: HealingState, step: HealStep) {
        let end = match step {
            HealStep::Pause => None,
            HealStep::End(end) => Some(end),
            HealStep::Restore {
                target,
                points,
                payment,
                then,
            } => {
                self.restore_and_pay(caster, state, (target, points), payment);
                then
            }
        };
        if let Some(end) = end {
            self.end_healing(caster, state, end);
        }
    }

    /// Restores `points` of the healed vital to `target` and pays `payment` for `caster`.
    fn restore_and_pay(
        &mut self,
        caster: EntityId,
        state: HealingState,
        (target, points): (EntityId, SimScalar),
        payment: Payment,
    ) {
        let vital = self
            .entities
            .get(&caster)
            .and_then(|entity| self.cast_ability(entity, state.ability))
            .and_then(|ability| ability.effect.healer())
            .map_or(HealedVital::Life, |spec| spec.vital);
        if let Some(unit) = self.entities.get_mut(&target) {
            match vital {
                HealedVital::Life => unit.hp = unit.hp.saturating_add(points).min(unit.max_hp),
                HealedVital::Shields => {
                    let max = self
                        .catalog
                        .get(unit.unit_type_id)
                        .map_or(SimScalar::ZERO, |arch| arch.max_shields);
                    unit.shields = unit.shields.saturating_add(points).min(max);
                }
            }
        }
        match payment {
            Payment::Energy(cost) => {
                if let Some(entity) = self.entities.get_mut(&caster) {
                    entity.energy = entity.energy.saturating_sub(cost).max(SimScalar::ZERO);
                }
            }
            Payment::Bank { whole, owed } => {
                let owner = self.entities.get(&caster).map(|entity| entity.owner);
                if let Some(resources) =
                    owner.and_then(|owner| self.player_resources.get_mut(owner))
                {
                    resources.minerals = resources.minerals.saturating_sub(whole[0]);
                    resources.gas = resources.gas.saturating_sub(whole[1]);
                }
                if let Some(state) = self
                    .entities
                    .get_mut(&caster)
                    .and_then(|entity| entity.healing.as_mut())
                {
                    state.owed = owed;
                }
            }
        }
    }

    /// Ends `caster`'s healing with `end`: clears the state (dropping any remainder under one,
    /// U-69 (a)), completes its order when the order is still the cast, and records the end.
    fn end_healing(&mut self, caster: EntityId, state: HealingState, end: HealEnd) {
        if let Some(entity) = self.entities.get_mut(&caster) {
            if entity.heals_by_front_order() {
                entity.order_queue.pop_front();
            }
            entity.healing = None;
        }
        self.effect_scratch.heal_ends.push(HealEndRecord {
            tick: Tick(self.current_tick),
            caster,
            target: state.target,
            ability: state.ability,
            end,
        });
    }
}

/// The healed vital's current and maximum points on `target` of archetype `arch` (life or
/// shields).
pub(super) fn healed_vital(
    spec: &HealerSpec,
    target: &Entity,
    arch: &UnitArchetype,
) -> (SimScalar, SimScalar) {
    match spec.vital {
        HealedVital::Life => (target.hp, target.max_hp),
        HealedVital::Shields => (target.shields, arch.max_shields),
    }
}

/// A repair's payment for `points` restored (plan D-3, Q0232 U-69 (a)): per resource, the price
/// per point is `cost_fraction × cost ÷ max_hp`; the running cost `owed` grows by `points ×
/// price`, and its whole part is taken from the bank. Returns the whole units to take and the
/// running cost left, or `None` for an unrepresentable price (a non-positive `max_hp`).
fn repair_payment(
    points: SimScalar,
    cost_fraction: SimScalar,
    costs: [u32; 2],
    max_hp: SimScalar,
    owed: [SimScalar; 2],
) -> Option<([u32; 2], [SimScalar; 2])> {
    if max_hp <= SimScalar::ZERO {
        return None;
    }
    let mut whole = [0_u32; 2];
    let mut left = [SimScalar::ZERO; 2];
    for index in 0..2 {
        let cost = SimScalar::from_i32(i32::try_from(costs[index]).ok()?);
        let price = cost_fraction.checked_mul(cost)?.checked_div(max_hp)?;
        let running = owed[index].checked_add(points.checked_mul(price)?)?;
        let taken = running.saturating_to_u32();
        whole[index] = taken;
        left[index] = running.checked_sub(SimScalar::from_i32(i32::try_from(taken).ok()?))?;
    }
    Some((whole, left))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// U-69 (a): the whole part of the running cost leaves the bank and the fraction stays
    /// owed; a cost exactly whole leaves nothing owed; zero points cost nothing.
    #[test]
    fn a_repair_pays_whole_units_and_keeps_the_fraction() -> Result<(), &'static str> {
        let quarter = SimScalar::from_num(0.25);
        // A 400-life, 300/200 target: 0.1875 minerals and 0.125 gas per point.
        let (whole, owed) = repair_payment(
            SimScalar::from_i32(4),
            quarter,
            [300, 200],
            SimScalar::from_i32(400),
            [SimScalar::ZERO; 2],
        )
        .ok_or("a price")?;
        assert_eq!(whole, [0, 0]);
        assert_eq!(owed, [SimScalar::from_num(0.75), SimScalar::from_num(0.5)]);
        let (whole, owed) = repair_payment(
            SimScalar::from_i32(4),
            quarter,
            [300, 200],
            SimScalar::from_i32(400),
            owed,
        )
        .ok_or("a price")?;
        assert_eq!(whole, [1, 1], "0.75 + 0.75 and 0.5 + 0.5");
        assert_eq!(owed, [SimScalar::from_num(0.5), SimScalar::ZERO]);
        let (whole, owed) = repair_payment(
            SimScalar::ZERO,
            quarter,
            [300, 200],
            SimScalar::from_i32(400),
            [SimScalar::ZERO; 2],
        )
        .ok_or("a price")?;
        assert_eq!((whole, owed), ([0, 0], [SimScalar::ZERO; 2]));
        assert_eq!(
            repair_payment(
                SimScalar::ONE,
                quarter,
                [1, 1],
                SimScalar::ZERO,
                [SimScalar::ZERO; 2]
            ),
            None
        );
        Ok(())
    }
}
