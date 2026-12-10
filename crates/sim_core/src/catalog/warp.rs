//! Warp-in as authored data: reading a gate's warp ability, resolving its network and products,
//! and complete-catalog validation (plan `2026-12-02-morphs-larva-warpin-power` D-13; WP6).
//!
//! # Responsibility
//! A structure row of `structures.ron` may author `warp_train` (5.0.14 `CAbilWarpTrain`): the
//! power network it warps into (by name, as `power_sources` do), the warp time, the fast level and
//! rate, the vitals a warping unit starts with, and its products by slug with their charge times.
//! This module reads the field, resolves the network into a [`sim_types::PowerNetworkId`] and the
//! products into unit ids, and refuses, with a typed [`SimCoreError::CatalogInvalidValue`] naming
//! the row and the field, every authored warp fact the warp-in rules cannot evaluate:
//! - a duration or a charge time that is not finite and positive, a fast rate below 1, a fast
//!   level below 1, or a start fraction outside (0, 1];
//! - no product, a product slug that names no unit, or a product named twice;
//! - (complete catalog) a warp ability on a unit, on a network no archetype provides, or with a
//!   product that is a structure or provides supply (a warping unit is not completed, and an
//!   incomplete entity holds no provider contribution).
//!
//! # How it fits
//! [`super::UnitCatalog::load_structures_from_ron_str`] resolves the field with the row (the
//! network table includes its name); [`super::UnitCatalog::validate_production_references`] runs
//! [`super::UnitCatalog::validate_warp_trains`] once the catalog is complete. Warp-in admission and
//! the warp countdown (`crate::production::warp`) read the resolved spec. Nothing here is hashed.
//!
//! # Invariants
//! A loaded spec satisfies every invariant of [`WarpTrainSpec`].

use super::UnitCatalog;
use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::{ShapeKind, SimScalar, UnitTypeId, WarpProduct, WarpTrainSpec};
use std::collections::BTreeMap;

/// An authored warp ability, written
/// `(network: "power", ticks: 285.714, fast_level: 2, fast_rate: 3.2, vital_start: 0.1,
/// products: [(unit: "...", charge_ticks: 500.0)])`; see [`WarpTrainSpec`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WarpTrainDef {
    /// The network's name.
    network: String,
    /// The warp's duration on level 1, ticks; finite and positive.
    ticks: f64,
    /// The level from which the warp runs fast, at least 1.
    fast_level: u8,
    /// Progress per tick at the fast level; at least 1.
    fast_rate: f64,
    /// The fraction of their maxima life and shields start at; in (0, 1].
    vital_start: f64,
    /// The products and their charge times.
    products: Vec<WarpProductDef>,
}

/// An authored warp product, written `(unit: "...", charge_ticks: 500.0)`; see [`WarpProduct`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WarpProductDef {
    /// The unit's slug.
    unit: String,
    /// Ticks until the gate's charge is ready again; finite and positive.
    charge_ticks: f64,
}

/// A refusal of `row`'s warp field `field`.
fn invalid(row: &str, field: String, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: row.to_owned(),
        field,
        reason,
    }
}

/// `value` converted, or a refusal at `field` of `row` when it is not finite and positive.
fn positive(row: &str, field: &str, value: f64) -> SimResult<SimScalar> {
    if !value.is_finite() || value <= 0.0 {
        return Err(invalid(
            row,
            field.to_owned(),
            "must be finite and positive",
        ));
    }
    Ok(SimScalar::from_num(value))
}

impl WarpTrainDef {
    /// The network name this ability names.
    pub(crate) fn network_name(&self) -> &str {
        &self.network
    }

    /// Converts the warp ability of `row`, resolving its network against `networks` and its
    /// products against `unit_ids`.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `warp_train.<field>` for every rule of the module
    /// that one row decides.
    pub(crate) fn resolve(
        &self,
        networks: &[String],
        unit_ids: &BTreeMap<String, UnitTypeId>,
        row: &str,
    ) -> SimResult<WarpTrainSpec> {
        let ticks = positive(row, "warp_train.ticks", self.ticks)?;
        if !self.fast_rate.is_finite() || self.fast_rate < 1.0 {
            return Err(invalid(
                row,
                "warp_train.fast_rate".into(),
                "must be finite and at least 1",
            ));
        }
        if self.fast_level == 0 {
            return Err(invalid(
                row,
                "warp_train.fast_level".into(),
                "a power level must be at least 1",
            ));
        }
        if !self.vital_start.is_finite() || self.vital_start <= 0.0 || self.vital_start > 1.0 {
            return Err(invalid(
                row,
                "warp_train.vital_start".into(),
                "must lie in (0, 1]",
            ));
        }
        if self.products.is_empty() {
            return Err(invalid(
                row,
                "warp_train.products".into(),
                "a gate warps in at least one unit",
            ));
        }
        let mut products: Vec<WarpProduct> = Vec::with_capacity(self.products.len());
        for (index, product) in self.products.iter().enumerate() {
            let field = format!("warp_train.products[{index}]");
            let unit = *unit_ids.get(&product.unit).ok_or_else(|| {
                invalid(row, format!("{field}.unit"), "names no unit of the catalog")
            })?;
            if products.iter().any(|known| known.unit == unit) {
                return Err(invalid(
                    row,
                    format!("{field}.unit"),
                    "a product is named once",
                ));
            }
            products.push(WarpProduct {
                unit,
                charge_ticks: positive(
                    row,
                    &format!("{field}.charge_ticks"),
                    product.charge_ticks,
                )?,
            });
        }
        let network = super::power::resolve(networks, row, "warp_train", &self.network)?;
        Ok(WarpTrainSpec {
            network,
            ticks,
            fast_level: self.fast_level,
            fast_rate: SimScalar::from_num(self.fast_rate),
            vital_start: SimScalar::from_num(self.vital_start),
            products,
        })
    }
}

impl UnitCatalog {
    /// Checks every warp ability against the complete catalog (plan D-13): only a structure
    /// warps; its network has a source; each product is a mobile unit that provides no supply.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the row and the field.
    pub(crate) fn validate_warp_trains(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            let Some(spec) = &archetype.capabilities.warp_train else {
                continue;
            };
            if !matches!(archetype.shape, ShapeKind::BuildingDome { .. }) {
                return Err(invalid(
                    &archetype.slug,
                    "warp_train".into(),
                    "only a structure warps units in",
                ));
            }
            if !self.provides(spec.network) {
                return Err(invalid(
                    &archetype.slug,
                    "warp_train.network".into(),
                    "no archetype provides it",
                ));
            }
            for (index, product) in spec.products.iter().enumerate() {
                let field = format!("warp_train.products[{index}].unit");
                let unit = self.get(product.unit).map_err(|_| {
                    invalid(
                        &archetype.slug,
                        field.clone(),
                        "names no unit of the catalog",
                    )
                })?;
                if matches!(unit.shape, ShapeKind::BuildingDome { .. }) {
                    return Err(invalid(
                        &archetype.slug,
                        field,
                        "a structure is never warped in",
                    ));
                }
                if !unit.supply_provided.is_zero() {
                    return Err(invalid(
                        &archetype.slug,
                        field,
                        "a warped unit provides no supply",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl super::derivation::References for WarpTrainDef {
    fn walk<V: super::derivation::ReferenceVisitor>(
        &mut self,
        visitor: &mut V,
    ) -> super::derivation::VisitResult {
        // The network name is a key shared by every row on the network.
        let Self {
            network: _,
            ticks: _,
            fast_level: _,
            fast_rate: _,
            vital_start: _,
            products,
        } = self;
        products.iter_mut().try_for_each(|product| {
            let WarpProductDef {
                unit,
                charge_ticks: _,
            } = product;
            visitor.archetype("warp_train.products.unit", unit)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::WarpTrainDef;
    use crate::error::SimCoreError;
    use sim_types::{SimScalar, UnitTypeId};
    use std::collections::BTreeMap;

    fn def(text: &str) -> Result<WarpTrainDef, ron::error::SpannedError> {
        ron::from_str(text)
    }

    fn units() -> BTreeMap<String, UnitTypeId> {
        BTreeMap::from([
            ("blade".to_owned(), UnitTypeId(4)),
            ("lancer".to_owned(), UnitTypeId(22)),
        ])
    }

    fn networks() -> Vec<String> {
        vec!["power".to_owned(), "fast".to_owned()]
    }

    fn refused(text: &str) -> Option<String> {
        let parsed = def(text).ok()?;
        match parsed.resolve(&networks(), &units(), "gate") {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    const VALID: &str = "(network: \"power\", ticks: 285.714, fast_level: 2, fast_rate: 3.2, \
        vital_start: 0.1, products: [(unit: \"blade\", charge_ticks: 500.0), \
        (unit: \"lancer\", charge_ticks: 571.428)])";

    #[test]
    fn a_valid_ability_resolves_its_network_and_products() -> Result<(), Box<dyn std::error::Error>>
    {
        let spec = def(VALID)?.resolve(&networks(), &units(), "gate")?;
        assert_eq!(spec.network.0, 0);
        assert_eq!(spec.ticks, SimScalar::from_num(285.714));
        assert_eq!(spec.fast_level, 2);
        assert_eq!(spec.fast_rate, SimScalar::from_num(3.2));
        assert_eq!(spec.vital_start, SimScalar::from_num(0.1));
        assert_eq!(
            spec.products
                .iter()
                .map(|product| product.unit)
                .collect::<Vec<_>>(),
            [UnitTypeId(4), UnitTypeId(22)]
        );
        Ok(())
    }

    #[test]
    fn every_row_rule_refuses_naming_its_field() {
        let cases = [
            (
                VALID.replace("ticks: 285.714", "ticks: 0.0"),
                "warp_train.ticks",
            ),
            (
                VALID.replace("fast_rate: 3.2", "fast_rate: 0.5"),
                "warp_train.fast_rate",
            ),
            (
                VALID.replace("fast_level: 2", "fast_level: 0"),
                "warp_train.fast_level",
            ),
            (
                VALID.replace("vital_start: 0.1", "vital_start: 1.5"),
                "warp_train.vital_start",
            ),
            (
                VALID.replace("vital_start: 0.1", "vital_start: 0.0"),
                "warp_train.vital_start",
            ),
            (
                VALID.replace("\"lancer\"", "\"nobody\""),
                "warp_train.products[1].unit",
            ),
            (
                VALID.replace("\"lancer\"", "\"blade\""),
                "warp_train.products[1].unit",
            ),
            (
                VALID.replace("charge_ticks: 500.0", "charge_ticks: -1.0"),
                "warp_train.products[0].charge_ticks",
            ),
            (
                VALID.replace("network: \"power\"", "network: \"elsewhere\""),
                "warp_train.network",
            ),
            (
                "(network: \"power\", ticks: 1.0, fast_level: 2, fast_rate: 3.2, \
                 vital_start: 0.1, products: [])"
                    .to_owned(),
                "warp_train.products",
            ),
        ];
        for (text, field) in cases {
            assert_eq!(refused(&text).as_deref(), Some(field), "{text}");
        }
    }
}
