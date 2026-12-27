//! The healer capability: an ability that restores a vital, life or shields, of an admitted unit
//! at a rate while its caster pays per point restored (plan `2026-12-16-heal-and-repair` D-1 to
//! D-3, D-6; B-382, B-385).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 builds the Medivac's Heal, the SCV's Repair and the Shield Battery's
//! Recharge from one effect class, `CEffectCreateHealer` (`liberty` EffectData:2851–2878,
//! `voidmulti` EffectData:624–639): the effect restores a vital of its
//! target at a rate (`RechargeVitalRate`, optionally scaled by the target's build time with
//! `TimeFactor`), drains a cost per point restored from the caster's energy
//! (`DrainVitalCostFactor`) or from its owner's resources (`DrainResourceCostFactor`, a fraction
//! of the target's cost), and ends when the target is full, the payer cannot pay, or the
//! caster's order ends. This module names that capability as catalog data ([`HealerSpec`]) and
//! the rule by which a unit starts it by itself ([`HealerAutocast`]).
//!
//! # How it fits
//! An archetype's ability carries [`HealerSpec`] as its
//! [`crate::AbilityEffectSpec::Healer`] payload, only on a `TargetEntity` ability (catalog
//! validation in `sim_core`). `sim_core` admits and approaches the cast through its targeted cast
//! pipeline, records the healing on the caster when the cast commits, and restores and pays in
//! a pass of its own each tick (`sim_core/src/world/healing.rs`). An
//! [`crate::AutocastSource::Ability`] autocast names the ability whose [`HealerAutocast`] the
//! unit acquires targets with. Nothing here is hashed: it is catalog data. No code names a unit
//! (charter §3.3): a row heals or repairs because it carries this payload.
//!
//! # Units
//! Rates are vital points per 25 Hz tick; distances are world units; energy is the caster's
//! energy pool's points; a cost fraction is a share of the target archetype's mineral and gas
//! cost for a restore of its whole `max_hp`.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// One healer ability's restore, payment and reach (plan D-1; 5.0.14 `CEffectCreateHealer`).
/// Catalog data, not hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealerSpec {
    /// The vital restored (`RechargeVital`).
    pub vital: HealedVital,
    /// How fast the vital is restored (D-2).
    pub rate: HealRate,
    /// What each point restored costs, and who pays it (D-3).
    pub drain: HealDrain,
    /// How far, in world units beyond the ability's `cast_range` (both edge to edge), the target
    /// may be while restoring goes on (5.0.14 `RangeSlop`: 1 for Heal, the `core` AbilData:41
    /// default; 0.2 for Repair, `libertymulti` AbilData:198–200). Beyond it nothing is restored
    /// that tick and the healer walks back into reach (D-5). At least zero.
    pub range_slop: SimScalar,
    /// The rule by which a unit whose autocast switch names this ability starts it by itself
    /// (D-6); `None` for an ability no autocast may name.
    #[serde(default)]
    pub autocast: Option<HealerAutocast>,
}

/// The vital a healer restores (5.0.14 `RechargeVital`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HealedVital {
    /// Life (`Life`): Heal and Repair.
    Life,
    /// Shields (`Shields`): the Shield Battery's Recharge (B-385). Catalog validation admits it
    /// only at a fixed rate paid with the caster's energy: a build time and a price are those of
    /// a target's life.
    Shields,
}

/// How fast a healer restores its vital (plan D-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealRate {
    /// A fixed number of points per tick (5.0.14 `RechargeVitalRate` per Normal second × 1.4 ÷
    /// 25): Heal's 9 per Normal second is 0.504 per tick.
    PerTick(SimScalar),
    /// The target archetype's own build rate, `max_hp ÷ (build_time_ticks × time_factor)` per
    /// tick (5.0.14 `RechargeVitalRate 1` with `TimeFactor`: a full restore takes the target's
    /// build time scaled by `time_factor`). A target whose build time is 0 is not admitted.
    TargetBuildTime {
        /// The scale of the target's build time (`TimeFactor`; Repair's 1). Positive.
        time_factor: SimScalar,
    },
}

/// What each restored point costs, and who pays it (plan D-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealDrain {
    /// The caster pays `per_point` energy per point restored (5.0.14 `DrainVital Energy`,
    /// `DrainVitalCostFactor`; Heal's 0.33). Restoring stops when the energy runs out.
    CasterEnergy {
        /// Energy per point restored. Positive.
        per_point: SimScalar,
    },
    /// The caster's owner pays `cost_fraction × cost ÷ max_hp` of each resource of the target
    /// archetype's cost per point restored (5.0.14 `DrainResourceCostFactor`; Repair's 0.25).
    /// The cost accrues per healer and is taken from the bank a whole unit at a time (Q0232
    /// U-69 (a)); restoring stops when the bank cannot pay the next whole unit.
    OwnerResources {
        /// The share of the target's cost a restore of its whole life costs. Positive.
        cost_fraction: SimScalar,
    },
}

/// The rule by which a unit starts a healer ability by itself while its autocast switch is on
/// (plan D-6; 5.0.14 `AutoCastRange`, the autocast validators and `TargetSorts`). Catalog data,
/// not hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealerAutocast {
    /// How far, world units from the caster's edge to the target's edge, the unit looks for a
    /// target (`AutoCastRange`: Heal's 6, Repair's 7). Positive.
    pub range: SimScalar,
    /// The least energy the caster must hold to start by itself (Heal's `healCasterMinEnergy`,
    /// 5; 0 for none).
    #[serde(default)]
    pub min_caster_energy: SimScalar,
    /// The order in which candidates are ranked, first key first; ties go to the lowest
    /// `EntityId` (`TargetSorts`; Heal's `TSLifeFraction`, `TSDistance`).
    #[serde(default)]
    pub sorts: Vec<HealSort>,
    /// Whether a structure that can hold no weapon is passed over, so that only an order restores
    /// it (5.0.14 `UnitOrAttackingStructure` of the Shield Battery's Recharge, `voidmulti`
    /// ValidatorData:686-689); omitted, `false`.
    #[serde(default)]
    pub skips_unarmed_structures: bool,
}

/// One key of a healer autocast's ranking (5.0.14 `TargetSorts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HealSort {
    /// The lowest fraction of the healed vital first (`TSLifeFraction`, `TSShieldsFraction`).
    VitalFraction,
    /// The nearest, edge to edge, first (`TSDistance`).
    Distance,
}

impl HealerSpec {
    /// The points this healer restores per tick on a target whose archetype has `max_hp` and
    /// `build_time_ticks` (plan D-2), or `None` when the rate is undefined: a build-time rate on
    /// a target built in 0 ticks, a non-positive time factor, or an unrepresentable quotient.
    #[must_use]
    pub fn rate_per_tick(&self, max_hp: SimScalar, build_time_ticks: u32) -> Option<SimScalar> {
        match self.rate {
            HealRate::PerTick(rate) => (rate > SimScalar::ZERO).then_some(rate),
            HealRate::TargetBuildTime { time_factor } => {
                let ticks = i32::try_from(build_time_ticks).ok()?;
                if ticks == 0 || time_factor <= SimScalar::ZERO {
                    return None;
                }
                let duration = SimScalar::from_i32(ticks).checked_mul(time_factor)?;
                max_hp.checked_div(duration)
            }
        }
    }
}

/// The points restored this tick (plan D-2): the least of `rate`, the `missing` points and the
/// `affordable` points, never negative.
#[must_use]
pub fn restored_this_tick(rate: SimScalar, missing: SimScalar, affordable: SimScalar) -> SimScalar {
    rate.min(missing).min(affordable).max(SimScalar::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(rate: HealRate) -> HealerSpec {
        HealerSpec {
            vital: HealedVital::Life,
            rate,
            drain: HealDrain::CasterEnergy {
                per_point: SimScalar::from_num(0.33),
            },
            range_slop: SimScalar::ONE,
            autocast: None,
        }
    }

    /// D-2: a per-tick rate is itself; a build-time rate is the target's life over its build
    /// time; a zero build time, a zero factor and a non-positive fixed rate have no rate.
    #[test]
    fn the_rate_reads_the_target_build_time() {
        let fixed = spec(HealRate::PerTick(SimScalar::from_num(0.504)));
        assert_eq!(
            fixed.rate_per_tick(SimScalar::from_i32(10), 0),
            Some(SimScalar::from_num(0.504))
        );
        let repair = spec(HealRate::TargetBuildTime {
            time_factor: SimScalar::ONE,
        });
        assert_eq!(
            repair.rate_per_tick(SimScalar::from_i32(400), 1071),
            SimScalar::from_i32(400).checked_div(SimScalar::from_i32(1071))
        );
        assert_eq!(repair.rate_per_tick(SimScalar::from_i32(400), 0), None);
        let doubled = spec(HealRate::TargetBuildTime {
            time_factor: SimScalar::from_i32(2),
        });
        assert_eq!(
            doubled.rate_per_tick(SimScalar::from_i32(400), 100),
            Some(SimScalar::from_i32(2))
        );
        let zero_factor = spec(HealRate::TargetBuildTime {
            time_factor: SimScalar::ZERO,
        });
        assert_eq!(zero_factor.rate_per_tick(SimScalar::ONE, 10), None);
        assert_eq!(
            spec(HealRate::PerTick(SimScalar::ZERO)).rate_per_tick(SimScalar::ONE, 10),
            None
        );
    }

    /// D-2 boundaries: the restore is the least of rate, missing and affordable, and zero
    /// missing life or zero affordable points restore nothing; it is never negative.
    #[test]
    fn the_restore_is_the_least_of_rate_missing_and_affordable() {
        let rate = SimScalar::from_num(0.504);
        let plenty = SimScalar::from_i32(100);
        assert_eq!(restored_this_tick(rate, plenty, plenty), rate);
        assert_eq!(
            restored_this_tick(rate, SimScalar::from_num(0.25), plenty),
            SimScalar::from_num(0.25)
        );
        assert_eq!(
            restored_this_tick(rate, plenty, SimScalar::from_num(0.125)),
            SimScalar::from_num(0.125)
        );
        assert_eq!(
            restored_this_tick(rate, SimScalar::ZERO, plenty),
            SimScalar::ZERO
        );
        assert_eq!(
            restored_this_tick(rate, plenty, SimScalar::ZERO),
            SimScalar::ZERO
        );
        assert_eq!(
            restored_this_tick(rate, -SimScalar::ONE, plenty),
            SimScalar::ZERO
        );
    }

    /// The authored form reads as the plan's rows write it and refuses unknown fields.
    #[test]
    fn the_authored_form_reads() -> Result<(), Box<dyn std::error::Error>> {
        let heal: HealerSpec = ron::from_str(
            "(vital: Life, rate: PerTick(0.504), drain: CasterEnergy(per_point: 0.33), \
             range_slop: 1.0, autocast: Some((range: 6.0, min_caster_energy: 5.0, \
             sorts: [VitalFraction, Distance])))",
        )?;
        assert_eq!(heal.rate, HealRate::PerTick(SimScalar::from_num(0.504)));
        let autocast = heal.autocast.ok_or("an autocast")?;
        assert_eq!(
            autocast.sorts,
            vec![HealSort::VitalFraction, HealSort::Distance]
        );
        assert_eq!(autocast.min_caster_energy, SimScalar::from_i32(5));
        assert!(!autocast.skips_unarmed_structures);
        let repair: HealerSpec = ron::from_str(
            "(vital: Life, rate: TargetBuildTime(time_factor: 1.0), \
             drain: OwnerResources(cost_fraction: 0.25), range_slop: 0.2)",
        )?;
        assert_eq!(repair.autocast, None);
        assert_eq!(
            repair.drain,
            HealDrain::OwnerResources {
                cost_fraction: SimScalar::from_num(0.25)
            }
        );
        assert!(ron::from_str::<HealerSpec>(
            "(vital: Life, rate: PerTick(1.0), drain: CasterEnergy(per_point: 1.0), \
             range_slop: 0.0, extra: 1)"
        )
        .is_err());
        Ok(())
    }
}
