//! Complete-catalog validation of merges (plan `2026-12-15-hellbat-archon-battlecruiser` D-3,
//! D-4; 5.0.14 `CAbilMerge`).
//!
//! # Responsibility
//! A merge consumes two units and makes one ([`MergeSpec`]). This module refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the source row and the field, every authored
//! merge the simulation cannot run:
//! - a merge on a structure, an `into` or partner that does not resolve, an `into` that is a
//!   structure or lacks `merge_only`, a duration that is not positive, an empty partner list or
//!   a partner named twice;
//! - a partner whose own merge is missing, names another `into`, or does not list the source
//!   back (both ends of every pair agree);
//! - a merged unit whose supply cost differs from the pair's, so that a merge never changes
//!   supply (D-4);
//! - a `merge_only` row that no merge reaches, or that a structure trains (D-3).
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_merges`] once
//! the units and structures files are both loaded, beside the morphs' check. The merge command
//! and contact in `crate::world::merge` read the validated specs.
//!
//! # Invariants
//! On a loaded complete catalog every partner pair agrees on its `into`, and the merged unit's
//! supply equals the pair's, so the contact's supply transfer is exact.

use super::{UnitArchetype, UnitCatalog};
use crate::error::{SimCoreError, SimResult};
use sim_types::{MergeSpec, ShapeKind, SimScalar, UnitTypeId};
use std::collections::BTreeSet;

/// A refusal of `source`'s `merge.<field>` for `reason`.
fn invalid(source: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: source.to_owned(),
        field: format!("merge.{field}"),
        reason,
    }
}

/// Whether `archetype` is a structure.
const fn is_structure(archetype: &UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

impl UnitCatalog {
    /// Checks every authored merge against the complete catalog (see the module docs).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first source row and field that breaks a
    /// rule, in catalog order.
    pub(super) fn validate_merges(&self) -> SimResult<()> {
        for source in self.archetypes() {
            if let Some(spec) = &source.capabilities.merge {
                self.validate_merge(source, spec)?;
            }
        }
        self.validate_merge_only()
    }

    /// Checks one merge of `source`.
    fn validate_merge(&self, source: &UnitArchetype, spec: &MergeSpec) -> SimResult<()> {
        let slug = source.slug.as_str();
        if is_structure(source) {
            return Err(invalid(slug, "into", "a structure merges with nothing"));
        }
        let into = self.get_by_slug(&spec.into).ok_or_else(|| {
            invalid(
                slug,
                "into",
                "must name an archetype of the complete catalog",
            )
        })?;
        if is_structure(into) || !into.merge_only {
            return Err(invalid(
                slug,
                "into",
                "must name a unit row marked merge_only",
            ));
        }
        if spec.ticks <= SimScalar::ZERO {
            return Err(invalid(slug, "ticks", "must be positive"));
        }
        if spec.partners.is_empty() {
            return Err(invalid(slug, "partners", "must name at least one partner"));
        }
        let mut seen = BTreeSet::new();
        for name in &spec.partners {
            let partner = self.get_by_slug(name).ok_or_else(|| {
                invalid(
                    slug,
                    "partners",
                    "must name archetypes of the complete catalog",
                )
            })?;
            if !seen.insert(partner.unit_type_id) {
                return Err(invalid(slug, "partners", "names a partner twice"));
            }
            let agrees = partner.capabilities.merge.as_ref().is_some_and(|back| {
                self.same_archetype(&back.into, into.unit_type_id)
                    && back
                        .partners
                        .iter()
                        .any(|name| self.same_archetype(name, source.unit_type_id))
            });
            if !agrees {
                return Err(invalid(
                    slug,
                    "partners",
                    "each partner's own merge must name the same into and list this row",
                ));
            }
            let pair = source.supply_cost.checked_add(partner.supply_cost);
            if pair != Some(into.supply_cost) {
                return Err(invalid(
                    slug,
                    "into",
                    "the merged unit's supply must equal the pair's",
                ));
            }
        }
        Ok(())
    }

    /// Whether the slug `name` resolves to the archetype `id`.
    fn same_archetype(&self, name: &str, id: UnitTypeId) -> bool {
        self.get_by_slug(name)
            .is_some_and(|archetype| archetype.unit_type_id == id)
    }

    /// Every `merge_only` row is the `into` of some merge, and no archetype trains it (D-3).
    fn validate_merge_only(&self) -> SimResult<()> {
        let reached: BTreeSet<UnitTypeId> = self
            .archetypes()
            .filter_map(|source| source.capabilities.merge.as_ref())
            .filter_map(|spec| self.get_by_slug(&spec.into))
            .map(|into| into.unit_type_id)
            .collect();
        for archetype in self.archetypes().filter(|a| a.merge_only) {
            if !reached.contains(&archetype.unit_type_id) {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: archetype.slug.clone(),
                    field: "merge_only".to_owned(),
                    reason: "a merge-only row must be the into of some merge",
                });
            }
        }
        for trainer in self.archetypes() {
            let trains_merge_only = trainer.trains_units.iter().any(|slug| {
                self.get_by_slug(slug)
                    .is_some_and(|product| product.merge_only)
            });
            if trains_merge_only {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: trainer.slug.clone(),
                    field: "trains_units".to_owned(),
                    reason: "a merge-only row cannot be trained",
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::Supply;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn shipped() -> SimResult<UnitCatalog> {
        UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            include_str!("../../../../assets/catalog/structures.ron"),
        )
    }

    /// The shipped merge's two sources and its merged row, found by data.
    fn cast(
        catalog: &UnitCatalog,
    ) -> Result<(UnitTypeId, UnitTypeId, UnitTypeId), Box<dyn std::error::Error>> {
        let mut sources = catalog
            .archetypes()
            .filter(|a| a.capabilities.merge.is_some())
            .map(|a| a.unit_type_id);
        let first = sources.next().ok_or("a shipped merge")?;
        let second = sources.next().ok_or("a second merging row")?;
        let into = catalog
            .archetypes()
            .find(|a| a.merge_only)
            .map(|a| a.unit_type_id)
            .ok_or("a merge-only row")?;
        Ok((first, second, into))
    }

    /// The field a refused catalog names.
    fn refused(catalog: &UnitCatalog) -> String {
        match catalog.validate_merges() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            other => format!("not a field refusal: {other:?}"),
        }
    }

    /// The shipped merges validate.
    #[test]
    fn the_shipped_merges_validate() -> TestResult {
        let catalog = shipped()?;
        catalog.validate_merges()?;
        let (first, second, into) = cast(&catalog)?;
        assert_ne!(first, second);
        assert!(catalog.get(into)?.merge_only);
        Ok(())
    }

    /// P-9: partners that disagree on `into`, an `into` without `merge_only`, a supply mismatch,
    /// a one-sided partner list, an unreached merge-only row and a trained one are refused.
    #[test]
    fn invalid_merges_are_refused_naming_the_field() -> TestResult {
        let base = shipped()?;
        let (first, second, into) = cast(&base)?;
        let other_unit = base
            .archetypes()
            .find(|a| {
                !is_structure(a)
                    && !a.merge_only
                    && a.capabilities.merge.is_none()
                    && a.unit_type_id != into
            })
            .map(|a| a.unit_type_id)
            .ok_or("a plain unit")?;
        let other_slug = base.get(other_unit)?.slug.clone();

        let mut catalog = base.clone();
        if let Some(spec) = catalog.get_mut(second)?.capabilities.merge.as_mut() {
            spec.into.clone_from(&other_slug);
        }
        assert_eq!(refused(&catalog), "merge.partners", "partners disagree");

        let mut catalog = base.clone();
        catalog.get_mut(into)?.merge_only = false;
        assert_eq!(refused(&catalog), "merge.into", "into without merge_only");

        let mut catalog = base.clone();
        catalog.get_mut(into)?.supply_cost = Supply::whole(5);
        assert_eq!(refused(&catalog), "merge.into", "supply mismatch");

        let mut catalog = base.clone();
        let first_slug = catalog.get(first)?.slug.clone();
        if let Some(spec) = catalog.get_mut(second)?.capabilities.merge.as_mut() {
            spec.partners.retain(|name| name != &first_slug);
        }
        assert_eq!(refused(&catalog), "merge.partners", "one-sided pair");

        let mut catalog = base.clone();
        if let Some(spec) = catalog.get_mut(first)?.capabilities.merge.as_mut() {
            spec.ticks = SimScalar::ZERO;
        }
        assert_eq!(refused(&catalog), "merge.ticks");

        let mut catalog = base.clone();
        if let Some(spec) = catalog.get_mut(first)?.capabilities.merge.as_mut() {
            spec.partners.push("no_such_row".to_owned());
        }
        assert_eq!(refused(&catalog), "merge.partners", "unknown partner");

        let mut catalog = base.clone();
        catalog.get_mut(first)?.capabilities.merge = None;
        catalog.get_mut(second)?.capabilities.merge = None;
        assert_eq!(
            refused(&catalog),
            "merge_only",
            "an unreached merge-only row"
        );

        let mut catalog = base.clone();
        let into_slug = catalog.get(into)?.slug.clone();
        let trainer = catalog
            .archetypes()
            .find(|a| !a.trains_units.is_empty())
            .map(|a| a.unit_type_id)
            .ok_or("a trainer")?;
        catalog.get_mut(trainer)?.trains_units.push(into_slug);
        assert_eq!(
            refused(&catalog),
            "trains_units",
            "a trained merge-only row"
        );
        Ok(())
    }
}
