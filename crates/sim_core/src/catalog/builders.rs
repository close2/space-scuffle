//! Validation of the builder spec, the construction model a worker carries (plan
//! `2026-12-10-faction-construction` D-1, WP1).
//!
//! # Responsibility
//! A unit that raises structures carries a [`sim_types::BuilderSpec`]: its [`PeonRule`] (5.0.14
//! `PeonMaintained`, `PeonHide`, `PeonKillFinish`) and its [`BuildApproach`] (5.0.14
//! `RangeIncludesBuilding`). This module refuses, with a typed [`CatalogError`], every spec the
//! simulation cannot run:
//! - a spec on a structure ([`CatalogError::BuilderOnStructure`]): a building lays nothing;
//! - [`PeonRule::Consumed`] on a unit with no supply cost
//!   ([`CatalogError::ConsumedBuilderWithoutSupply`]): the supply ledger rule of plan D-4 moves
//!   the consumed builder's supply out of the ledger and back on a cancel, so it needs one;
//! - [`PeonRule::Maintained`] with [`BuildApproach::Centre`]
//!   ([`CatalogError::MaintainedFromCentre`]): a builder that works at the centre would stand
//!   inside its own footprint for the whole build.
//!
//! # How it fits
//! The unit row's conversion runs [`UnitArchetype::validate_builder`] on every unit it loads, so a
//! partial units-only parse refuses a bad row too, and
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_builders`] over the
//! complete catalog, structures included, which also covers archetypes registered in code.
//!
//! # Invariants
//! On a validated catalog every archetype with a builder spec is a unit (no building dome), every
//! consumed builder costs supply, and no maintained builder works from the centre.

use super::{CatalogError, UnitArchetype, UnitCatalog};
use crate::error::SimResult;
use sim_types::{BuildApproach, PeonRule, ShapeKind};

impl UnitArchetype {
    /// Checks this archetype's builder spec against the three rules of plan
    /// `2026-12-10-faction-construction` D-1. An archetype without a spec passes.
    ///
    /// # Errors
    /// [`CatalogError::BuilderOnStructure`], [`CatalogError::ConsumedBuilderWithoutSupply`] or
    /// [`CatalogError::MaintainedFromCentre`], naming the archetype's slug.
    pub(crate) fn validate_builder(&self) -> Result<(), CatalogError> {
        let Some(builder) = self.capabilities.builder else {
            return Ok(());
        };
        let definition = || self.slug.clone();
        if matches!(self.shape, ShapeKind::BuildingDome { .. }) {
            return Err(CatalogError::BuilderOnStructure {
                definition: definition(),
            });
        }
        match (builder.peon, builder.approach) {
            (PeonRule::Consumed, _) if self.supply_cost.is_zero() => {
                Err(CatalogError::ConsumedBuilderWithoutSupply {
                    definition: definition(),
                })
            }
            (PeonRule::Maintained, BuildApproach::Centre) => {
                Err(CatalogError::MaintainedFromCentre {
                    definition: definition(),
                })
            }
            _ => Ok(()),
        }
    }
}

impl UnitCatalog {
    /// Checks every archetype's builder spec, units and structures alike (plan
    /// `2026-12-10-faction-construction` D-1).
    ///
    /// # Errors
    /// The first [`CatalogError`] of [`UnitArchetype::validate_builder`], as a
    /// [`crate::error::SimCoreError::SpellCatalog`].
    pub(super) fn validate_builders(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            archetype.validate_builder()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SimCoreError;
    use sim_types::{BuilderSpec, Supply};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped units and structures, loaded as the runtime loads them.
    fn shipped() -> SimResult<UnitCatalog> {
        UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            include_str!("../../../../assets/catalog/structures.ron"),
        )
    }

    /// The slug of the first shipped archetype `keep` selects.
    fn first_slug(
        catalog: &UnitCatalog,
        keep: impl Fn(&UnitArchetype) -> bool,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Ok(catalog
            .archetypes()
            .find(|archetype| keep(archetype))
            .ok_or("a shipped archetype matches")?
            .slug
            .clone())
    }

    /// Gives the archetype `slug` the builder spec `builder`.
    fn give(
        catalog: &mut UnitCatalog,
        slug: &str,
        builder: BuilderSpec,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let id = catalog.id_by_slug(slug).ok_or("slug resolves")?;
        catalog.get_mut(id)?.capabilities.builder = Some(builder);
        Ok(())
    }

    const fn spec(peon: PeonRule, approach: BuildApproach) -> BuilderSpec {
        BuilderSpec { peon, approach }
    }

    /// The shipped catalog passes, and its three builders are the only archetypes with a spec.
    #[test]
    fn the_shipped_catalog_passes() -> TestResult {
        let catalog = shipped()?;
        catalog.validate_builders()?;
        assert_eq!(
            catalog
                .archetypes()
                .filter(|archetype| archetype.capabilities.can_construct())
                .count(),
            3
        );
        Ok(())
    }

    /// P-13: a builder spec on a structure is refused, whatever its rule.
    #[test]
    fn a_structure_with_a_builder_spec_is_refused() -> TestResult {
        for (peon, approach) in [
            (PeonRule::Maintained, BuildApproach::Edge),
            (PeonRule::Released, BuildApproach::Edge),
            (PeonRule::Consumed, BuildApproach::Centre),
        ] {
            let mut catalog = shipped()?;
            let dome = first_slug(&catalog, |a| {
                matches!(a.shape, ShapeKind::BuildingDome { .. })
            })?;
            give(&mut catalog, &dome, spec(peon, approach))?;
            assert_eq!(
                catalog.validate_builders(),
                Err(SimCoreError::SpellCatalog(
                    CatalogError::BuilderOnStructure { definition: dome }
                ))
            );
        }
        Ok(())
    }

    /// P-13: a consumed builder must cost supply; the same unit with a supply cost passes.
    #[test]
    fn a_consumed_builder_without_supply_is_refused() -> TestResult {
        let mut catalog = shipped()?;
        let unit = first_slug(&catalog, |a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. }) && !a.supply_cost.is_zero()
        })?;
        give(
            &mut catalog,
            &unit,
            spec(PeonRule::Consumed, BuildApproach::Centre),
        )?;
        catalog.validate_builders()?;
        let id = catalog.id_by_slug(&unit).ok_or("slug resolves")?;
        catalog.get_mut(id)?.supply_cost = Supply::ZERO;
        assert_eq!(
            catalog.validate_builders(),
            Err(SimCoreError::SpellCatalog(
                CatalogError::ConsumedBuilderWithoutSupply { definition: unit }
            ))
        );
        Ok(())
    }

    /// P-13: a maintained builder working from the centre is refused; from the edge it passes,
    /// and the released and consumed rules may use either approach.
    #[test]
    fn a_maintained_builder_from_the_centre_is_refused() -> TestResult {
        let mut catalog = shipped()?;
        let unit = first_slug(&catalog, |a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. }) && !a.supply_cost.is_zero()
        })?;
        for (peon, approach) in [
            (PeonRule::Maintained, BuildApproach::Edge),
            (PeonRule::Released, BuildApproach::Edge),
            (PeonRule::Released, BuildApproach::Centre),
            (PeonRule::Consumed, BuildApproach::Edge),
            (PeonRule::Consumed, BuildApproach::Centre),
        ] {
            give(&mut catalog, &unit, spec(peon, approach))?;
            catalog.validate_builders()?;
        }
        give(
            &mut catalog,
            &unit,
            spec(PeonRule::Maintained, BuildApproach::Centre),
        )?;
        assert_eq!(
            catalog.validate_builders(),
            Err(SimCoreError::SpellCatalog(
                CatalogError::MaintainedFromCentre { definition: unit }
            ))
        );
        Ok(())
    }

    /// The unit row's conversion refuses a bad spec in a units-only parse, before the complete
    /// catalog exists.
    #[test]
    fn a_units_only_parse_refuses_a_bad_row() {
        let units = include_str!("../../../../assets/catalog/units.ron");
        let bad = units.replacen(
            "builder: Some((peon: Maintained, approach: Edge))",
            "builder: Some((peon: Maintained, approach: Centre))",
            1,
        );
        assert_ne!(bad, units, "the shipped SCV analogue row authors the edge");
        let refused = UnitCatalog::from_ron_str(&crate::test_support::shipped_factions(), &bad);
        assert!(
            matches!(
                refused,
                Err(SimCoreError::SpellCatalog(
                    CatalogError::MaintainedFromCentre { .. }
                ))
            ),
            "{refused:?}"
        );
    }
}
