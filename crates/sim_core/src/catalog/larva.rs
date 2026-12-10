//! Larva as authored data: reading a hatchery's spawn rule, resolving its larva and spawn points,
//! and complete-catalog validation of spawners and larva (plan
//! `2026-12-02-morphs-larva-warpin-power` D-8, D-14, §11; WP7).
//!
//! # Responsibility
//! A structure row of `structures.ron` may author `larva` (5.0.14 `CBehaviorSpawn`
//! `SpawnLarva`): the larva's slug, the natural cap and period, the inject limit and release time,
//! the spawn centre, offsets and range, and the slop searched around a spawn point. This module
//! reads the field, resolves the slug to the larva's unit id and turns the centre, offsets and
//! range into spawn points relative to the structure's centre (each offset scaled so the ring's
//! Chebyshev radius is the range, plus the centre), and refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the row and the field, every authored fact the
//! larva phase cannot evaluate:
//! - a natural cap of 0 or above the limit, a period, release time, range or slop that is not
//!   finite and positive, no offset or a zero offset, a slug that names no unit;
//! - (complete catalog) a spawner that is no structure, a larva that is a structure or has no
//!   [`sim_types::LarvaBodySpec`]; a larva body on a structure, or with a leash, range or delay
//!   that is not positive or a negative radius bonus.
//!
//! # How it fits
//! [`super::UnitCatalog::load_structures_from_ron_str`] resolves the field with the row;
//! [`super::UnitCatalog::validate_production_references`] runs
//! [`super::UnitCatalog::validate_larva`] once the catalog is complete. The larva phase
//! (`crate::larva`) reads the resolved specs. Nothing here is hashed.
//!
//! # Invariants
//! A loaded spec satisfies every invariant of [`LarvaSpec`] and [`sim_types::LarvaBodySpec`].

use super::UnitCatalog;
use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::{LarvaSpec, ShapeKind, SimScalar, SimVec2, UnitTypeId};
use std::collections::BTreeMap;

/// An authored larva spawn rule, written
/// `(larva: "...", natural_cap: 3, period_ticks: 267.857143, limit: 19, release_ticks: 4.464286,
/// spawn_centre: (0.0, -3.0), spawn_offsets: [(0, -3), ...], spawn_range: 1.0, spawn_slop: 1.0)`;
/// see [`LarvaSpec`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LarvaSpecDef {
    /// The larva's slug.
    larva: String,
    /// Larva below which the natural spawn runs; 1 to `limit`.
    natural_cap: u8,
    /// Ticks between natural spawns; finite and positive.
    period_ticks: f64,
    /// Larva an inject may raise the count to.
    limit: u8,
    /// Ticks between released larva; finite and positive.
    release_ticks: f64,
    /// The spawn ring's centre relative to the structure's, world units (`Center`).
    spawn_centre: (f64, f64),
    /// The ring's offsets around the centre (`Offset`), in the game's whole units; none zero.
    spawn_offsets: Vec<(i8, i8)>,
    /// The ring's Chebyshev radius once scaled, world units (`Range`); finite and positive.
    spawn_range: f64,
    /// World units searched around a spawn point for a free place (`Slop`); finite and positive.
    spawn_slop: f64,
}

/// A refusal of `row`'s larva field `field`.
fn invalid(row: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: row.to_owned(),
        field: field.to_owned(),
        reason,
    }
}

/// `value` converted, or a refusal at `field` of `row` when it is not finite and positive.
fn positive(row: &str, field: &str, value: f64) -> SimResult<SimScalar> {
    if !value.is_finite() || value <= 0.0 {
        return Err(invalid(row, field, "must be finite and positive"));
    }
    Ok(SimScalar::from_num(value))
}

/// `value` converted, or a refusal at `field` of `row` when it is not finite.
fn finite(row: &str, field: &str, value: f64) -> SimResult<SimScalar> {
    if !value.is_finite() {
        return Err(invalid(row, field, "must be finite"));
    }
    Ok(SimScalar::from_num(value))
}

impl LarvaSpecDef {
    /// Converts the spawn rule of `row`, resolving its larva against `unit_ids`.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `larva.<field>` for every rule of the module that
    /// one row decides.
    pub(crate) fn resolve(
        &self,
        unit_ids: &BTreeMap<String, UnitTypeId>,
        row: &str,
    ) -> SimResult<LarvaSpec> {
        let larva = *unit_ids
            .get(&self.larva)
            .ok_or_else(|| invalid(row, "larva.larva", "names no unit of the catalog"))?;
        if self.natural_cap == 0 || self.natural_cap > self.limit {
            return Err(invalid(
                row,
                "larva.natural_cap",
                "must be at least 1 and at most the limit",
            ));
        }
        let period_ticks = positive(row, "larva.period_ticks", self.period_ticks)?;
        let release_ticks = positive(row, "larva.release_ticks", self.release_ticks)?;
        let range = positive(row, "larva.spawn_range", self.spawn_range)?;
        let spawn_slop = positive(row, "larva.spawn_slop", self.spawn_slop)?;
        let centre = SimVec2::new(
            finite(row, "larva.spawn_centre", self.spawn_centre.0)?,
            finite(row, "larva.spawn_centre", self.spawn_centre.1)?,
        );
        if self.spawn_offsets.is_empty() {
            return Err(invalid(
                row,
                "larva.spawn_offsets",
                "a spawner needs at least one offset",
            ));
        }
        let mut spawn_points = Vec::with_capacity(self.spawn_offsets.len());
        for &(x, y) in &self.spawn_offsets {
            let norm = x.unsigned_abs().max(y.unsigned_abs());
            if norm == 0 {
                return Err(invalid(
                    row,
                    "larva.spawn_offsets",
                    "an offset gives a direction: it is never zero",
                ));
            }
            // Each offset scaled so its Chebyshev norm is the range: the authored ring keeps its
            // shape at the authored radius. Multiplied before the division, so a whole ratio is
            // exact.
            let norm = SimScalar::from_num(norm);
            let offset = SimVec2::new(
                SimScalar::from_num(x) * range / norm,
                SimScalar::from_num(y) * range / norm,
            );
            spawn_points.push(centre + offset);
        }
        Ok(LarvaSpec {
            larva,
            natural_cap: self.natural_cap,
            period_ticks,
            limit: self.limit,
            release_ticks,
            spawn_points,
            spawn_slop,
        })
    }
}

impl UnitCatalog {
    /// Checks every larva spawner and larva body against the complete catalog (plan D-8, D-14):
    /// only a structure spawns larva, and its larva is a unit with a larva body; only a unit has
    /// a larva body, with a positive leash, range and delay and a radius bonus of at least zero.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the row and the field.
    pub(crate) fn validate_larva(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            let slug = archetype.slug.as_str();
            let structure = matches!(archetype.shape, ShapeKind::BuildingDome { .. });
            if let Some(spec) = &archetype.capabilities.larva {
                if !structure {
                    return Err(invalid(slug, "larva", "only a structure spawns larva"));
                }
                let larva = self
                    .get(spec.larva)
                    .map_err(|_| invalid(slug, "larva.larva", "names no unit of the catalog"))?;
                if matches!(larva.shape, ShapeKind::BuildingDome { .. })
                    || larva.capabilities.larva_body.is_none()
                {
                    return Err(invalid(
                        slug,
                        "larva.larva",
                        "must name a unit with a larva body",
                    ));
                }
            }
            if let Some(body) = &archetype.capabilities.larva_body {
                if structure {
                    return Err(invalid(
                        slug,
                        "capabilities.larva_body",
                        "only a unit is a larva",
                    ));
                }
                let positive = [
                    ("capabilities.larva_body.wander_leash", body.wander_leash),
                    ("capabilities.larva_body.wander_range", body.wander_range),
                    (
                        "capabilities.larva_body.wander_delay_ticks",
                        body.wander_delay_ticks,
                    ),
                ];
                if let Some((field, _)) = positive
                    .into_iter()
                    .find(|(_, value)| *value <= SimScalar::ZERO)
                {
                    return Err(invalid(slug, field, "must be positive"));
                }
                if body.creep_radius_bonus < SimScalar::ZERO {
                    return Err(invalid(
                        slug,
                        "capabilities.larva_body.creep_radius_bonus",
                        "must be at least zero",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl super::derivation::References for LarvaSpecDef {
    fn walk<V: super::derivation::ReferenceVisitor>(
        &mut self,
        visitor: &mut V,
    ) -> super::derivation::VisitResult {
        let Self {
            larva,
            natural_cap: _,
            period_ticks: _,
            limit: _,
            release_ticks: _,
            spawn_centre: _,
            spawn_offsets: _,
            spawn_range: _,
            spawn_slop: _,
        } = self;
        visitor.archetype("larva.larva", larva)
    }
}

#[cfg(test)]
mod tests {
    use super::LarvaSpecDef;
    use crate::error::SimCoreError;
    use sim_types::{SimScalar, SimVec2, UnitTypeId};
    use std::collections::BTreeMap;

    const VALID: &str = "(larva: \"grub\", natural_cap: 3, period_ticks: 267.857143, limit: 19, \
        release_ticks: 4.464286, spawn_centre: (0.0, -3.0), spawn_offsets: [(0, -3), (3, 3), \
        (-3, 1)], spawn_range: 1.0, spawn_slop: 1.0)";

    fn units() -> BTreeMap<String, UnitTypeId> {
        BTreeMap::from([("grub".to_owned(), UnitTypeId(7))])
    }

    fn resolve(text: &str) -> Result<sim_types::LarvaSpec, String> {
        let def: LarvaSpecDef = ron::from_str(text).map_err(|e| e.to_string())?;
        def.resolve(&units(), "hatch").map_err(|e| e.to_string())
    }

    fn field_of(text: &str) -> Option<String> {
        let def: LarvaSpecDef = ron::from_str(text).ok()?;
        match def.resolve(&units(), "hatch") {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
            _ => None,
        }
    }

    /// A valid rule resolves its larva and scales each offset to the range around the centre.
    #[test]
    fn a_rule_resolves_its_larva_and_spawn_points() -> Result<(), String> {
        let spec = resolve(VALID)?;
        let third = SimScalar::ONE / SimScalar::from_i32(3);
        assert_eq!(spec.larva, UnitTypeId(7));
        assert_eq!(spec.natural_cap, 3);
        assert_eq!(spec.limit, 19);
        assert_eq!(
            spec.spawn_points,
            vec![
                SimVec2::from_i32(0, -4),
                SimVec2::from_i32(1, -2),
                // A third, in fixed point: (-3, 1) scaled by 1/3 about (0, -3).
                SimVec2::new(SimScalar::from_i32(-1), SimScalar::from_i32(-3) + third),
            ]
        );
        Ok(())
    }

    /// Every rule one row decides is refused naming its field.
    #[test]
    fn invalid_rules_are_refused_naming_the_field() {
        let cases = [
            ("larva: \"grub\"", "larva: \"none\"", "larva.larva"),
            ("natural_cap: 3", "natural_cap: 0", "larva.natural_cap"),
            ("natural_cap: 3", "natural_cap: 20", "larva.natural_cap"),
            (
                "period_ticks: 267.857143",
                "period_ticks: 0.0",
                "larva.period_ticks",
            ),
            (
                "release_ticks: 4.464286",
                "release_ticks: -1.0",
                "larva.release_ticks",
            ),
            ("spawn_range: 1.0", "spawn_range: 0.0", "larva.spawn_range"),
            ("spawn_slop: 1.0", "spawn_slop: 0.0", "larva.spawn_slop"),
            (
                "spawn_offsets: [(0, -3), (3, 3), (-3, 1)]",
                "spawn_offsets: []",
                "larva.spawn_offsets",
            ),
            (
                "spawn_offsets: [(0, -3), (3, 3), (-3, 1)]",
                "spawn_offsets: [(0, 0)]",
                "larva.spawn_offsets",
            ),
        ];
        for (from, to, field) in cases {
            assert!(VALID.contains(from), "{from}");
            assert_eq!(
                field_of(&VALID.replace(from, to)).as_deref(),
                Some(field),
                "{to}"
            );
        }
    }
}
