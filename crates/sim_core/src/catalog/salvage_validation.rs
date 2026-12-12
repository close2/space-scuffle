//! Salvage validation (plan `2026-12-12-sc2-mechanic-gaps` D-1).
//!
//! # Responsibility
//! A structure that salvages carries an ability whose effect is
//! [`AbilityEffectSpec::Salvage`]. This module refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the row and field, every row the simulation
//! cannot run:
//! - a `Salvage` ability that is not `InstantSelf` (5.0.14's `SalvageEffect` is a
//!   `CAbilEffectInstant`, G1);
//! - a `Salvage` ability on an archetype that is not a structure (G9 names only structures; the
//!   removal and the refund are a structure's, D-1);
//! - a duration of 0 ticks, or a refund fraction outside (0, 1].
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_salvages`] over
//! the complete catalog, derived rows included, beside the other capability checks. The salvage
//! (`world/salvage.rs`) reads only validated specs.
//!
//! # Invariants
//! On a loaded catalog every `Salvage` ability is an `InstantSelf` ability of a structure, with
//! a positive duration and a refund fraction in (0, 1].

use super::{UnitArchetype, UnitCatalog};
use crate::error::{SimCoreError, SimResult};
use sim_types::{AbilityEffectSpec, AbilityTargetKind, ShapeKind, SimScalar};

/// A refusal of `field` of `archetype` for `reason`.
fn invalid(archetype: &UnitArchetype, field: String, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: archetype.slug.clone(),
        field,
        reason,
    }
}

impl UnitCatalog {
    /// Checks every archetype's `Salvage` abilities (module docs).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first row and field that break a rule.
    pub(super) fn validate_salvages(&self) -> SimResult<()> {
        self.archetypes().try_for_each(validate_salvage)
    }
}

/// Checks one archetype's `Salvage` abilities (module docs).
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the first field that breaks a rule.
pub(super) fn validate_salvage(archetype: &UnitArchetype) -> SimResult<()> {
    for (index, ability) in archetype.abilities.iter().enumerate() {
        let AbilityEffectSpec::Salvage(spec) = ability.effect else {
            continue;
        };
        if ability.target_kind != AbilityTargetKind::InstantSelf {
            return Err(invalid(
                archetype,
                format!("abilities[{index}].target_kind"),
                "a Salvage ability is InstantSelf",
            ));
        }
        if !matches!(archetype.shape, ShapeKind::BuildingDome { .. }) {
            return Err(invalid(
                archetype,
                format!("abilities[{index}].effect"),
                "only a structure salvages",
            ));
        }
        if spec.duration_ticks == 0 {
            return Err(invalid(
                archetype,
                format!("abilities[{index}].effect.duration_ticks"),
                "a salvage lasts at least one tick",
            ));
        }
        if spec.refund_fraction <= SimScalar::ZERO || spec.refund_fraction > SimScalar::ONE {
            return Err(invalid(
                archetype,
                format!("abilities[{index}].effect.refund_fraction"),
                "a salvage refunds a fraction in (0, 1] of the cost",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::RuntimeCatalogs;
    use sim_types::AbilitySpec;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped catalog's archetypes.
    fn catalogs() -> Result<RuntimeCatalogs, Box<dyn std::error::Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        Ok(RuntimeCatalogs::load_from_directory(directory)?)
    }

    /// The field a refusal names, or `None` if the row passes.
    fn refused(archetype: &UnitArchetype) -> Option<String> {
        match validate_salvage(archetype) {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    fn salvage(duration: u16, fraction: &str) -> Result<AbilitySpec, ron::error::SpannedError> {
        ron::from_str(&format!(
            "(name: \"Salvage\", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 0, \
             cast_range: 0.0, effect: Salvage((duration_ticks: {duration}, refund_fraction: \
             {fraction})))"
        ))
    }

    /// P-19 (D-1): a well-formed Salvage on a structure loads; each rule refuses its broken row
    /// naming the field.
    #[test]
    fn each_salvage_rule_refuses_its_broken_row() -> TestResult {
        let catalogs = catalogs()?;
        let structure = catalogs
            .units
            .archetypes()
            .find(|arch| {
                matches!(arch.shape, ShapeKind::BuildingDome { .. }) && arch.abilities.is_empty()
            })
            .cloned()
            .ok_or("a shipped structure without abilities")?;
        let unit = catalogs
            .units
            .archetypes()
            .find(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
            .cloned()
            .ok_or("a shipped unit")?;

        let mut row = structure;
        row.abilities.push(salvage(89, "0.75")?);
        assert_eq!(refused(&row), None);
        let index = row.abilities.len() - 1;

        let mut aimed = row.clone();
        aimed.abilities[index].target_kind = AbilityTargetKind::TargetPosition;
        assert_eq!(
            refused(&aimed),
            Some(format!("abilities[{index}].target_kind"))
        );

        let mut walker = unit;
        walker.abilities.push(salvage(89, "0.75")?);
        let walker_index = walker.abilities.len() - 1;
        assert_eq!(
            refused(&walker),
            Some(format!("abilities[{walker_index}].effect"))
        );

        let mut instant = row.clone();
        instant.abilities[index] = salvage(0, "0.75")?;
        assert_eq!(
            refused(&instant),
            Some(format!("abilities[{index}].effect.duration_ticks"))
        );

        for fraction in ["0.0", "1.5", "-0.25"] {
            let mut broken = row.clone();
            broken.abilities[index] = salvage(89, fraction)?;
            assert_eq!(
                refused(&broken),
                Some(format!("abilities[{index}].effect.refund_fraction")),
                "fraction {fraction}"
            );
        }
        let mut whole = row;
        whole.abilities[index] = salvage(89, "1.0")?;
        assert_eq!(refused(&whole), None);
        Ok(())
    }
}
