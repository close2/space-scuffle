//! Healer validation (plan `2026-12-16-heal-and-repair` D-1, D-2, D-6).
//!
//! # Responsibility
//! An archetype that heals or repairs carries an ability whose effect is
//! [`AbilityEffectSpec::Healer`]. This module refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the row and field, every row the healing pass
//! (`world/healing.rs`) or the healer autocast (`world/heal_autocast.rs`) cannot run:
//! - a healer on an ability that is not `TargetEntity` (5.0.14's `MedivacHeal` and `Repair` are
//!   `CAbilEffectTarget`s aimed at a unit);
//! - a healer of shields at a build-time rate or paid from the owner's bank (B-385): both are
//!   measured by the target's life;
//! - a non-positive per-tick rate or time factor, a non-positive drain, a negative range slop;
//! - an autocast rule whose range is not positive or whose minimum energy is negative;
//! - a build-time rate (D-2) that some row its filter admits could not be restored at: a row of
//!   the healer's faction, admitted by the filter's attribute, plane and structure clauses, built
//!   in 0 ticks.
//!
//! A channel, a prep and a finish hold on a healer are refused by the ability checks of
//! `catalog/validation.rs`, which allow them only on an effect tree.
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_healers`] over
//! the complete catalog, derived rows included, beside the other capability checks.
//!
//! # Invariants
//! On a loaded catalog every healer is a `TargetEntity` ability restoring at a positive
//! rate for a positive drain, and every row a build-time healer may admit has a positive build
//! time.

use super::{UnitArchetype, UnitCatalog};
use crate::error::{SimCoreError, SimResult};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, HealDrain, HealRate, HealedVital,
    HealerSpec, MoverType, ShapeKind, SimScalar, StructureRule, TargetPlane,
};

/// A refusal of `field` of `archetype` for `reason`.
fn invalid(archetype: &UnitArchetype, field: String, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: archetype.slug.clone(),
        field,
        reason,
    }
}

impl UnitCatalog {
    /// Checks every archetype's healer abilities (module docs).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first row and field that break a rule.
    pub(super) fn validate_healers(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            for (index, ability) in archetype.abilities.iter().enumerate() {
                let AbilityEffectSpec::Healer(spec) = &ability.effect else {
                    continue;
                };
                validate_healer(archetype, index, ability, spec)?;
                self.validate_build_time_targets(archetype, index, ability, spec)?;
            }
        }
        Ok(())
    }

    /// Refuses a build-time healer (D-2) when a row of its faction that its filter's static
    /// clauses admit was built in 0 ticks.
    fn validate_build_time_targets(
        &self,
        archetype: &UnitArchetype,
        index: usize,
        ability: &AbilitySpec,
        spec: &HealerSpec,
    ) -> SimResult<()> {
        if !matches!(spec.rate, HealRate::TargetBuildTime { .. }) {
            return Ok(());
        }
        let unbuilt = self.archetypes().find(|target| {
            target.faction == archetype.faction
                && target.build_time_ticks == 0
                && statically_admitted(ability, target)
        });
        match unbuilt {
            Some(_) => Err(invalid(
                archetype,
                format!("abilities[{index}].effect.rate"),
                "a build-time healer admits a row of its faction built in 0 ticks",
            )),
            None => Ok(()),
        }
    }
}

/// Whether `ability`'s target filter's static clauses (required and excluded attributes, planes
/// at the default stance, structures) admit rows of `target`.
fn statically_admitted(ability: &AbilitySpec, target: &UnitArchetype) -> bool {
    let Some(filter) = ability.target_filter.as_ref() else {
        return true;
    };
    let required = super::spells::attribute_flags(&filter.with_attributes);
    let excluded = super::spells::attribute_flags(&filter.without_attributes);
    let structure = matches!(target.shape, ShapeKind::BuildingDome { .. });
    let structures = match filter.structures {
        StructureRule::Include => true,
        StructureRule::Exclude => !structure,
        StructureRule::Only => structure,
    };
    let plane = if target.default_locomotion.mover_type == MoverType::Air {
        TargetPlane::Air
    } else {
        TargetPlane::Ground
    };
    target.attributes.contains(required)
        && !target.attributes.intersects(excluded)
        && structures
        && filter.planes.contains(&plane)
}

/// Checks one healer ability's own values (module docs).
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the first field that breaks a rule.
fn validate_healer(
    archetype: &UnitArchetype,
    index: usize,
    ability: &AbilitySpec,
    spec: &HealerSpec,
) -> SimResult<()> {
    let refuse = |field: &str, reason: &'static str| {
        Err(invalid(
            archetype,
            format!("abilities[{index}].{field}"),
            reason,
        ))
    };
    if ability.target_kind != AbilityTargetKind::TargetEntity {
        return refuse("target_kind", "a healer is a TargetEntity ability");
    }
    let fixed_and_paid_in_energy = matches!(
        (spec.rate, spec.drain),
        (HealRate::PerTick(_), HealDrain::CasterEnergy { .. })
    );
    if spec.vital == HealedVital::Shields && !fixed_and_paid_in_energy {
        return refuse(
            "effect.vital",
            "a healer of shields restores at a fixed rate and pays with its energy",
        );
    }
    let positive_rate = match spec.rate {
        HealRate::PerTick(rate) => rate > SimScalar::ZERO,
        HealRate::TargetBuildTime { time_factor } => time_factor > SimScalar::ZERO,
    };
    if !positive_rate {
        return refuse("effect.rate", "a healer restores at a positive rate");
    }
    let positive_drain = match spec.drain {
        HealDrain::CasterEnergy { per_point } => per_point > SimScalar::ZERO,
        HealDrain::OwnerResources { cost_fraction } => cost_fraction > SimScalar::ZERO,
    };
    if !positive_drain {
        return refuse("effect.drain", "a healer pays a positive cost per point");
    }
    if spec.range_slop < SimScalar::ZERO {
        return refuse("effect.range_slop", "a range slop is at least 0");
    }
    if let Some(autocast) = &spec.autocast {
        if autocast.range <= SimScalar::ZERO {
            return refuse(
                "effect.autocast.range",
                "a healer autocast looks within a positive range",
            );
        }
        if autocast.min_caster_energy < SimScalar::ZERO {
            return refuse(
                "effect.autocast.min_caster_energy",
                "a minimum energy is at least 0",
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::RuntimeCatalogs;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped catalog.
    fn catalogs() -> Result<RuntimeCatalogs, Box<dyn std::error::Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        Ok(RuntimeCatalogs::load_from_directory(directory)?)
    }

    /// The field a refusal names, or `None` if the ability passes.
    fn refused(archetype: &UnitArchetype, ability: &AbilitySpec) -> Option<String> {
        let spec = ability.effect.healer()?;
        match validate_healer(archetype, 0, ability, spec) {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    fn healer(target_kind: &str, effect: &str) -> Result<AbilitySpec, ron::error::SpannedError> {
        ron::from_str(&format!(
            "(name: \"Heal\", target_kind: {target_kind}, energy_cost: 0.0, cooldown_ticks: 0, \
             cast_range: 4.0, effect: Healer({effect}))"
        ))
    }

    /// D-1, D-2, D-6: a well-formed healer passes; each rule refuses its broken ability naming
    /// the field.
    #[test]
    fn each_healer_rule_refuses_its_broken_ability() -> TestResult {
        let catalogs = catalogs()?;
        let archetype = catalogs.units.archetypes().next().ok_or("an archetype")?;
        let good = "(vital: Life, rate: PerTick(0.504), drain: CasterEnergy(per_point: 0.33), \
                    range_slop: 1.0, autocast: Some((range: 6.0, min_caster_energy: 5.0)))";
        assert_eq!(refused(archetype, &healer("TargetEntity", good)?), None);
        let shields = "(vital: Shields, rate: PerTick(2.016), \
                       drain: CasterEnergy(per_point: 0.33), range_slop: 1.0)";
        assert_eq!(refused(archetype, &healer("TargetEntity", shields)?), None);
        let cases = [
            ("TargetPosition", good, "abilities[0].target_kind"),
            (
                "TargetEntity",
                "(vital: Shields, rate: PerTick(1.0), drain: OwnerResources(cost_fraction: 0.25), \
                 range_slop: 0.0)",
                "abilities[0].effect.vital",
            ),
            (
                "TargetEntity",
                "(vital: Shields, rate: TargetBuildTime(time_factor: 1.0), \
                 drain: CasterEnergy(per_point: 1.0), range_slop: 0.0)",
                "abilities[0].effect.vital",
            ),
            (
                "TargetEntity",
                "(vital: Life, rate: PerTick(0.0), drain: CasterEnergy(per_point: 1.0), \
                 range_slop: 0.0)",
                "abilities[0].effect.rate",
            ),
            (
                "TargetEntity",
                "(vital: Life, rate: TargetBuildTime(time_factor: 0.0), \
                 drain: OwnerResources(cost_fraction: 0.25), range_slop: 0.0)",
                "abilities[0].effect.rate",
            ),
            (
                "TargetEntity",
                "(vital: Life, rate: PerTick(1.0), drain: OwnerResources(cost_fraction: 0.0), \
                 range_slop: 0.0)",
                "abilities[0].effect.drain",
            ),
            (
                "TargetEntity",
                "(vital: Life, rate: PerTick(1.0), drain: CasterEnergy(per_point: 1.0), \
                 range_slop: -1.0)",
                "abilities[0].effect.range_slop",
            ),
            (
                "TargetEntity",
                "(vital: Life, rate: PerTick(1.0), drain: CasterEnergy(per_point: 1.0), \
                 range_slop: 0.0, autocast: Some((range: 0.0)))",
                "abilities[0].effect.autocast.range",
            ),
            (
                "TargetEntity",
                "(vital: Life, rate: PerTick(1.0), drain: CasterEnergy(per_point: 1.0), \
                 range_slop: 0.0, autocast: Some((range: 1.0, min_caster_energy: -1.0)))",
                "abilities[0].effect.autocast.min_caster_energy",
            ),
        ];
        for (kind, effect, field) in cases {
            assert_eq!(
                refused(archetype, &healer(kind, effect)?).as_deref(),
                Some(field),
                "{effect}"
            );
        }
        Ok(())
    }

    /// D-2: a build-time repairer whose filter admits a row of its faction built in 0 ticks is
    /// refused; the shipped catalog loads (its repairers admit no such row).
    #[test]
    fn a_build_time_healer_refuses_a_row_built_in_no_time() -> TestResult {
        let mut catalogs = catalogs()?;
        let units = &mut catalogs.units;
        units.validate_healers()?;
        let repairer = units
            .archetypes()
            .find(|arch| {
                arch.abilities.iter().any(|ability| {
                    ability
                        .effect
                        .healer()
                        .is_some_and(|spec| matches!(spec.rate, HealRate::TargetBuildTime { .. }))
                })
            })
            .map(|arch| (arch.unit_type_id, arch.faction))
            .ok_or("a shipped build-time healer")?;
        let victim = units
            .archetypes()
            .find(|arch| {
                arch.faction == repairer.1
                    && arch.unit_type_id != repairer.0
                    && arch
                        .attributes
                        .contains(sim_types::AttributeFlags::MECHANICAL)
            })
            .map(|arch| arch.unit_type_id)
            .ok_or("a Mechanical row of the faction")?;
        units.get_mut(victim)?.build_time_ticks = 0;
        assert!(matches!(
            units.validate_healers(),
            Err(SimCoreError::CatalogInvalidValue { field, .. }) if field.ends_with("effect.rate")
        ));
        Ok(())
    }
}
