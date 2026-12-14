//! Detonation validation (plan `2026-12-12-sc2-mechanic-gaps` D-3).
//!
//! # Responsibility
//! A unit that detonates carries a [`sim_types::DetonationSpec`]
//! ([`sim_types::ArchetypeCapabilities::detonation`]) and may carry an ability whose effect is
//! [`AbilityEffectSpec::Detonate`]. This module refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the row and field, every row the simulation
//! cannot run:
//! - a `Detonate` ability that is not `InstantSelf` (5.0.14's `Explode` is a
//!   `CAbilEffectInstant`), or one on an archetype without a detonation;
//! - a detonation whose slot holds no weapon, whose weapon is not `suicide_on_attack`, or whose
//!   weapon has no attacker-centred splash (the only area that needs no target, evidence V-1).
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_detonations`]
//! over the complete catalog, derived rows included, beside the other capability checks. The
//! release (`combat_resolution/detonation.rs`) reads only validated specs.
//!
//! # Invariants
//! On a loaded catalog every `Detonate` ability is an `InstantSelf` ability of an archetype with
//! a detonation, and every detonation names a suicide weapon of the default stance whose splash
//! is centred on the attacker.

use super::{UnitArchetype, UnitCatalog};
use crate::error::{SimCoreError, SimResult};
use sim_types::{AbilityEffectSpec, AbilityTargetKind, SplashImpact};

/// A refusal of `field` of `archetype` for `reason`.
fn invalid(archetype: &UnitArchetype, field: String, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: archetype.slug.clone(),
        field,
        reason,
    }
}

impl UnitCatalog {
    /// Checks every archetype's `Detonate` abilities and detonation (module docs).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first row and field that break a rule.
    pub(super) fn validate_detonations(&self) -> SimResult<()> {
        self.archetypes().try_for_each(validate_detonation)
    }
}

/// Checks one archetype's `Detonate` abilities and detonation (module docs).
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the first field that breaks a rule.
pub(super) fn validate_detonation(archetype: &UnitArchetype) -> SimResult<()> {
    for (index, ability) in archetype.abilities.iter().enumerate() {
        if !matches!(ability.effect, AbilityEffectSpec::Detonate) {
            continue;
        }
        if ability.target_kind != AbilityTargetKind::InstantSelf {
            return Err(invalid(
                archetype,
                format!("abilities[{index}].target_kind"),
                "a Detonate ability is InstantSelf",
            ));
        }
        if archetype.capabilities.detonation.is_none() {
            return Err(invalid(
                archetype,
                format!("abilities[{index}].effect"),
                "a Detonate ability needs capabilities.detonation",
            ));
        }
    }
    let Some(spec) = archetype.capabilities.detonation else {
        return Ok(());
    };
    let field = || "capabilities.detonation.weapon".to_owned();
    let Some(weapon) = archetype.weapon_in_slot(spec.weapon) else {
        return Err(invalid(
            archetype,
            field(),
            "the detonation's slot holds no weapon",
        ));
    };
    if !weapon.suicide_on_attack {
        return Err(invalid(
            archetype,
            field(),
            "the detonation's weapon is a suicide_on_attack weapon",
        ));
    }
    if !weapon
        .splash
        .as_ref()
        .is_some_and(|splash| splash.impact == SplashImpact::Attacker)
    {
        return Err(invalid(
            archetype,
            field(),
            "the detonation's weapon has a splash centred on the attacker",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::RuntimeCatalogs;
    use sim_types::{AbilitySpec, DetonationSpec, WeaponSlot};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped archetype with a suicide weapon whose splash is centred on the attacker.
    fn bursting() -> Result<UnitArchetype, Box<dyn std::error::Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        let catalogs = RuntimeCatalogs::load_from_directory(directory)?;
        let found = catalogs
            .units
            .archetypes()
            .find(|arch| {
                arch.weapon.as_ref().is_some_and(|weapon| {
                    weapon.suicide_on_attack
                        && weapon
                            .splash
                            .as_ref()
                            .is_some_and(|splash| splash.impact == SplashImpact::Attacker)
                })
            })
            .cloned();
        found.ok_or_else(|| "a shipped suicide weapon with an attacker-centred area".into())
    }

    /// The field a refusal names, or `None` if the row passes.
    fn refused(archetype: &UnitArchetype) -> Option<String> {
        match validate_detonation(archetype) {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    fn explode(target_kind: AbilityTargetKind) -> Result<AbilitySpec, ron::error::SpannedError> {
        let mut ability: AbilitySpec = ron::from_str(
            "(name: \"Explode\", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 0, \
             cast_range: 0.0, effect: Detonate)",
        )?;
        ability.target_kind = target_kind;
        Ok(ability)
    }

    /// P-19 (D-3): a well-formed detonation and Explode load; each rule refuses its broken row
    /// naming the field.
    #[test]
    fn each_detonation_rule_refuses_its_broken_row() -> TestResult {
        let mut row = bursting()?;
        row.capabilities.detonation = Some(DetonationSpec {
            weapon: WeaponSlot::Primary,
            on_death: true,
        });
        row.abilities
            .retain(|ability| !matches!(ability.effect, AbilityEffectSpec::Detonate));
        row.abilities.push(explode(AbilityTargetKind::InstantSelf)?);
        assert_eq!(refused(&row), None);
        let index = row.abilities.len() - 1;

        let mut aimed = row.clone();
        aimed.abilities[index] = explode(AbilityTargetKind::TargetPosition)?;
        assert_eq!(
            refused(&aimed),
            Some(format!("abilities[{index}].target_kind"))
        );

        let mut without = row.clone();
        without.capabilities.detonation = None;
        assert_eq!(
            refused(&without),
            Some(format!("abilities[{index}].effect"))
        );

        let weapon_field = Some("capabilities.detonation.weapon".to_owned());
        let mut empty_slot = row.clone();
        empty_slot.capabilities.detonation = Some(DetonationSpec {
            weapon: WeaponSlot::Air,
            on_death: false,
        });
        assert_eq!(refused(&empty_slot), weapon_field);

        let mut survivor = row.clone();
        if let Some(weapon) = survivor.weapon.as_mut() {
            weapon.suicide_on_attack = false;
        }
        assert_eq!(refused(&survivor), weapon_field);

        let mut aimed_area = row.clone();
        if let Some(splash) = aimed_area
            .weapon
            .as_mut()
            .and_then(|weapon| weapon.splash.as_mut())
        {
            splash.impact = SplashImpact::Target;
        }
        assert_eq!(refused(&aimed_area), weapon_field);

        let mut no_area = row;
        if let Some(weapon) = no_area.weapon.as_mut() {
            weapon.splash = None;
        }
        assert_eq!(refused(&no_area), weapon_field);
        Ok(())
    }
}
