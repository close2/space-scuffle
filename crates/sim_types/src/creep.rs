//! Creep capability specs: what an archetype authors about creep (plan `2026-12-02-creep` D-2).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 spreads creep from creep sources (`CBehaviorCreepSource`), lets the
//! Overlord switch one on (`GenerateCreep`), damages Zerg structures that stand off creep
//! (`ZergBuildingNotOnCreep`) and speeds units on creep (`SpeedMultiplierCreep`). This module
//! names the per-archetype parts of those mechanics as plain capability data, keyed by nothing
//! but the archetype that carries them (charter §3.3):
//! - [`CreepSourceId`] indexes a source rule of `assets/catalog/creep_rules.ron`, resolved from
//!   the source's authored name.
//! - [`CreepGenerationSpec`] is a unit's switchable source (the Overlord's Generate Creep).
//! - [`OffCreepDamageSpec`] is the periodic damage a structure takes while its cell has no creep.
//!
//! # How it fits
//! `sim_core`'s catalog reads these from `units.ron` and `structures.ron`, checks every source
//! name against `creep_rules.ron` and every structure slug against the loaded structures, and
//! stores them on the archetype's capabilities. The creep phase of the simulation reads them.
//! Nothing here is hashed: archetypes are catalog data.
//!
//! # Invariants
//! - A loaded catalog's [`CreepGenerationSpec::source`] names a source of the loaded creep rules,
//!   and each of its [`CreepGenerationSpec::requires_any_structure`] slugs names a structure.
//! - A loaded [`OffCreepDamageSpec`] has a positive amount and a period of at least one tick.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// The index of a creep source rule in the loaded `creep_rules.ron`, in the file's order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CreepSourceId(pub u8);

/// A creep source a unit switches on and off itself (5.0.14 `CAbilBehavior` `GenerateCreep`
/// with `Flags Toggle` and `Transient`, granting `makeCreep2x2Overlord`; `liberty`
/// AbilData:3639–3645).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreepGenerationSpec {
    /// The name of the source rule in `creep_rules.ron` the switch turns on.
    pub source: String,
    /// Structure slugs of which the owner must have at least one completed for the switch to
    /// turn on (5.0.14's `On` command requires `HaveLair`: a Lair or a Hive). Turning it off
    /// needs nothing. Empty means no requirement.
    #[serde(default)]
    pub requires_any_structure: Vec<String>,
}

/// Damage a structure takes while its cell has no creep (5.0.14 `ZergBuildingNotOnCreep`:
/// `Period 0.3332`, `Amount 1`, `NoKillCredit`; `liberty` BehaviorData:1263–1268,
/// EffectData:2934–2938).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OffCreepDamageSpec {
    /// Life lost per period, hit points; positive.
    pub amount: SimScalar,
    /// Exact ticks between hits (Normal seconds ÷ 1.4 × 25, kept fractional: 5.95 for
    /// 0.3332 s); at least one tick.
    pub period_ticks: SimScalar,
}

impl OffCreepDamageSpec {
    /// Whether the spec is one a catalog may load: a positive amount and a period of at least
    /// one tick.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.amount > SimScalar::ZERO && self.period_ticks >= SimScalar::ONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_read_from_their_authored_form() -> Result<(), ron::error::SpannedError> {
        let damage: OffCreepDamageSpec = ron::from_str("(amount: 1.0, period_ticks: 5.95)")?;
        assert_eq!(damage.amount, SimScalar::ONE);
        assert!(damage.period_ticks > SimScalar::from_i32(5));
        assert!(damage.period_ticks < SimScalar::from_i32(6));
        assert!(damage.is_valid());
        let generation: CreepGenerationSpec =
            ron::from_str(r#"(source: "s", requires_any_structure: ["a", "b"])"#)?;
        assert_eq!(generation.source, "s");
        assert_eq!(generation.requires_any_structure, ["a", "b"]);
        let bare: CreepGenerationSpec = ron::from_str(r#"(source: "s")"#)?;
        assert_eq!(bare.requires_any_structure, Vec::<String>::new());
        assert!(ron::from_str::<CreepGenerationSpec>(r#"(source: "s", extra: 1)"#).is_err());
        Ok(())
    }

    #[test]
    fn a_damage_spec_needs_an_amount_and_a_whole_tick() {
        let spec = |amount: i32, period: i32| OffCreepDamageSpec {
            amount: SimScalar::from_i32(amount),
            period_ticks: SimScalar::from_i32(period),
        };
        assert!(spec(1, 1).is_valid());
        assert!(!spec(0, 6).is_valid());
        assert!(!spec(-1, 6).is_valid());
        assert!(!spec(1, 0).is_valid());
        let fractional = OffCreepDamageSpec {
            amount: SimScalar::ONE,
            period_ticks: SimScalar::HALF,
        };
        assert!(!fractional.is_valid());
    }
}
