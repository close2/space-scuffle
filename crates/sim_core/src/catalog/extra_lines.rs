//! Complete-catalog validation of the modules that add production lines ([`ExtraLinesSpec`]).
//!
//! # Responsibility
//! Refuses, with a typed [`SimCoreError::CatalogInvalidValue`] naming the row and the field, a
//! module the simulation cannot run: one that is no structure, adds no line, serves nothing, or
//! serves a name that is unknown, repeated, of another faction or trains nothing.
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_extra_lines`] over
//! the complete catalog. `crate::production::lines` reads only validated specs.

use super::derivation::{ReferenceVisitor, References, VisitResult};
use super::UnitCatalog;
use crate::error::{SimCoreError, SimResult};
use sim_types::{ExtraLinesSpec, ShapeKind};

impl UnitCatalog {
    /// Checks every module's `extra_lines` (module docs).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first row and field that break a rule.
    pub(super) fn validate_extra_lines(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            let Some(spec) = &archetype.capabilities.extra_lines else {
                continue;
            };
            let refuse = |field: &str, reason| {
                Err(SimCoreError::CatalogInvalidValue {
                    definition: archetype.slug.clone(),
                    field: field.to_owned(),
                    reason,
                })
            };
            if !matches!(archetype.shape, ShapeKind::BuildingDome { .. }) {
                return refuse("extra_lines", "only a structure adds production lines");
            }
            if spec.lines == 0 {
                return refuse("extra_lines.lines", "must be at least 1");
            }
            if spec.serves.is_empty() {
                return refuse("extra_lines.serves", "must name a structure");
            }
            for (index, slug) in spec.serves.iter().enumerate() {
                let trains = self.get_by_slug(slug).is_some_and(|served| {
                    served.faction == archetype.faction
                        && matches!(served.shape, ShapeKind::BuildingDome { .. })
                        && !served.trains_units.is_empty()
                });
                if !trains {
                    return refuse(
                        "extra_lines.serves",
                        "must name structures of the module's faction that train units",
                    );
                }
                if spec.serves[..index].contains(slug) {
                    return refuse("extra_lines.serves", "names a structure twice");
                }
            }
        }
        Ok(())
    }
}

impl References for ExtraLinesSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self { lines: _, serves } = self;
        serves
            .iter_mut()
            .try_for_each(|slug| visitor.archetype("extra_lines.serves", slug))
    }
}

#[cfg(test)]
mod tests {
    use crate::error::SimCoreError;
    use crate::UnitCatalog;
    use sim_types::ExtraLinesSpec;

    /// The field refused when the shipped module's spec is changed by `edit`, if any.
    fn refused(edit: impl FnOnce(&mut ExtraLinesSpec, &UnitCatalog)) -> Option<String> {
        let mut units = crate::test_support::shipped_catalogs().units.clone();
        let mut module = units
            .archetypes()
            .find(|a| a.capabilities.extra_lines.is_some())
            .cloned()?;
        edit(module.capabilities.extra_lines.as_mut()?, &units);
        units.register(module);
        match units.validate_extra_lines() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    #[test]
    fn each_rule_refuses_its_broken_row() {
        assert_eq!(refused(|_, _| ()), None, "the shipped row loads");
        let lines = refused(|spec, _| spec.lines = 0);
        assert_eq!(lines.as_deref(), Some("extra_lines.lines"));
        let serves = Some("extra_lines.serves");
        assert_eq!(refused(|spec, _| spec.serves.clear()).as_deref(), serves);
        let twice = refused(|spec, _| spec.serves.push(spec.serves[0].clone()));
        assert_eq!(twice.as_deref(), serves);
        let unknown = refused(|spec, _| spec.serves.push("nothing".to_owned()));
        assert_eq!(unknown.as_deref(), serves);
        let foreign = refused(|spec, units| {
            let own = units.get_by_slug(&spec.serves[0]).map(|a| a.faction);
            let other = units
                .archetypes()
                .find(|a| Some(a.faction) != own && !a.trains_units.is_empty());
            spec.serves.extend(other.map(|a| a.slug.clone()));
        });
        assert_eq!(foreign.as_deref(), serves);
        let idle = refused(|spec, units| {
            let own = units.get_by_slug(&spec.serves[0]).map(|a| a.faction);
            let other = units.archetypes().find(|a| {
                Some(a.faction) == own && !a.supply_provided.is_zero() && a.trains_units.is_empty()
            });
            spec.serves.extend(other.map(|a| a.slug.clone()));
        });
        assert_eq!(idle.as_deref(), serves);
    }
}
