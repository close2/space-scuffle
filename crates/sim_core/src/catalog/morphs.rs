//! Morph lookups, derived increments and complete-catalog validation (plan
//! `2026-12-02-morphs-larva-warpin-power` D-1, D-2, D-3; WP1).
//!
//! # Responsibility
//! Rows carry totals: a morph's price is derived, never authored (D-2). This module derives the
//! increment a morph costs ([`MorphIncrement`]: the target's minerals, gas and supply less the
//! source's), finds the [`MorphSpec`] a source has into a target, and refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the source row and the field, every authored
//! morph the simulation cannot run:
//! - a target, cocoon or required structure that does not resolve, or a target named twice;
//! - a target or cocoon equal to the source, or a cocoon equal to the target;
//! - a duration that is not positive, or a refund above 100 %;
//! - a structure morph that is not a queue job, changes footprint, passes a cocoon, walks or
//!   dies on cancel, and a unit morph that is a queue job or ends in a structure (which morph
//!   starts by itself is an autocast's, checked by `super::autocasts`; plan
//!   `2026-12-07-autocast-toggle` D-1);
//! - a negative increment (a target cheaper than its source in minerals, gas or supply);
//! - a hangar on either side (its launched members are linked to the morphing entity);
//! - a declared reverse whose target has no forward morph back;
//! - a random extra below 0, or a random extra or a selection-wide command on a structure's
//!   morph (plan `2026-12-15-hellbat-archon-battlecruiser` D-1), and a morph re-timing
//!   ([`UpgradeEffect::ModifyMorphTiming`], D-2) naming no unit morph or able to take its
//!   morph's duration to 0 or its random maximum below 0;
//! - a cycle of forward morphs; and a `morph_only` row that no morph reaches or that a
//!   structure trains.
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_morphs`] once the
//! units and structures files are both loaded, since a unit's cocoon or a structure's
//! requirement may live in the other file. Morph admission and completion in
//! `crate::production::morph` read [`UnitCatalog::morph_spec`] and
//! [`UnitCatalog::morph_increment`].
//!
//! # Invariants
//! On a loaded complete catalog every morph's increment is representable and nonnegative, so
//! admission's [`UnitCatalog::morph_increment`] fails only after a direct catalog mutation.

use super::{UnitArchetype, UnitCatalog};
use crate::error::{SimCoreError, SimResult};
use crate::upgrades::UpgradeCatalog;
use sim_types::{MorphSpec, ShapeKind, SimScalar, Supply, UnitTypeId, UpgradeEffect};
use std::collections::{BTreeMap, BTreeSet};

/// What one morph costs on top of the source: the target's totals less the source's (plan D-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MorphIncrement {
    /// Minerals paid when the morph is admitted.
    pub minerals: u32,
    /// Gas paid when the morph is admitted.
    pub gas: u32,
    /// Supply the morph takes: at once for a unit morph, when its job starts for a structure's.
    pub supply: Supply,
}

/// A refusal of `source`'s morph field `field`.
fn invalid(source: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: source.to_owned(),
        field: format!("morphs.{field}"),
        reason,
    }
}

/// Checks a structure morph's autocast disabler (plan
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-7): positive, and on a morph into an archetype
/// with a morph autocast, which is all it holds off.
fn validate_autocast_disabler(
    slug: &str,
    target: &UnitArchetype,
    spec: &MorphSpec,
) -> SimResult<()> {
    let Some(ticks) = spec.disables_autocast_ticks else {
        return Ok(());
    };
    if ticks == 0 {
        return Err(invalid(slug, "disables_autocast_ticks", "must be positive"));
    }
    let holds = target
        .capabilities
        .autocasts
        .iter()
        .any(|autocast| matches!(autocast.source, sim_types::AutocastSource::Morph(_)));
    if !holds {
        return Err(invalid(
            slug,
            "disables_autocast_ticks",
            "the target has no automatic morph to hold off",
        ));
    }
    Ok(())
}

/// Whether `archetype` is a structure.
const fn is_structure(archetype: &UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

impl UnitCatalog {
    /// The morph `source` has into `target`, if any.
    #[must_use]
    pub fn morph_spec<'a>(
        &self,
        source: &'a UnitArchetype,
        target: UnitTypeId,
    ) -> Option<&'a MorphSpec> {
        source.capabilities.morphs.iter().find(|spec| {
            self.get_by_slug(&spec.into)
                .is_some_and(|into| into.unit_type_id == target)
        })
    }

    /// The increment a morph from `source` into `count` units of `target` costs (plan D-2; plan
    /// `2026-12-05-half-unit-supply` D-5): each of minerals, gas and supply cost of `count`
    /// targets less that of `source`. `None` when any would be negative or `count` targets'
    /// cost does not fit. Pass the spec's [`MorphSpec::count`].
    #[must_use]
    pub fn morph_increment(
        source: &UnitArchetype,
        target: &UnitArchetype,
        count: u8,
    ) -> Option<MorphIncrement> {
        let count = u32::from(count);
        Some(MorphIncrement {
            minerals: target
                .mineral_cost
                .checked_mul(count)?
                .checked_sub(source.mineral_cost)?,
            gas: target
                .gas_cost
                .checked_mul(count)?
                .checked_sub(source.gas_cost)?,
            supply: target
                .supply_cost
                .checked_mul(count)?
                .checked_sub(source.supply_cost)?,
        })
    }

    /// Whether an owned, completed structure of type `owned` meets a requirement for a structure
    /// of type `required` (5.0.14 `TechAliasArray`: the Lair and the Hive alias the Hatchery, the
    /// Hive the Lair, the Greater Spire the Spire, the Orbital Command and the Planetary Fortress
    /// the Command Center, the Warp Gate the Gateway; `liberty` UnitData:8275–8276, :8355–8356,
    /// :9068, :10448, :10503, :4454).
    ///
    /// Derived from the morphs rather than authored: `owned` meets the requirement when it is
    /// `required` itself or a type that `required` reaches by forward morphs (every morph but a
    /// declared reverse, [`MorphSpec::back_morph`]). So a structure that morphs keeps unlocking
    /// what it unlocked, and a reverse morph (the Warp Gate back to the Gateway) adds no alias
    /// the other way. Every 5.0.14 tech alias of a morphable structure has this form.
    #[must_use]
    pub fn meets_requirement(&self, owned: UnitTypeId, required: UnitTypeId) -> bool {
        // Forward morphs are acyclic on a validated catalog; the depth bound (a chain cannot be
        // longer than the catalog) keeps a catalog mutated after validation from recursing
        // without end.
        self.reaches_by_forward_morphs(required, owned, self.archetypes.len())
    }

    /// Whether `from` is `to` or reaches it by forward morphs within `depth` steps.
    fn reaches_by_forward_morphs(&self, from: UnitTypeId, to: UnitTypeId, depth: usize) -> bool {
        if from == to {
            return true;
        }
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        self.get(from).is_ok_and(|source| {
            source
                .capabilities
                .morphs
                .iter()
                .filter(|spec| !spec.back_morph)
                .filter_map(|spec| self.get_by_slug(&spec.into))
                .any(|target| self.reaches_by_forward_morphs(target.unit_type_id, to, depth))
        })
    }

    /// Checks every authored morph against the complete catalog (see the module docs).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first source row and field that breaks a
    /// rule, in catalog order.
    pub(super) fn validate_morphs(&self) -> SimResult<()> {
        for source in self.archetypes() {
            let mut targets = BTreeSet::new();
            for spec in &source.capabilities.morphs {
                let target = self.validate_morph(source, spec)?;
                if !targets.insert(target) {
                    return Err(invalid(
                        &source.slug,
                        "into",
                        "a source has at most one morph into each target",
                    ));
                }
            }
        }
        self.validate_morph_only()?;
        self.validate_morph_cycles()
    }

    /// Checks a morph's `count` (plan `2026-12-05-half-unit-supply` D-5): at least one, above
    /// one only on a hatching morph, and `count` targets' costs representable.
    fn validate_morph_count(slug: &str, target: &UnitArchetype, spec: &MorphSpec) -> SimResult<()> {
        if spec.count == 0 {
            return Err(invalid(slug, "count", "must be at least 1"));
        }
        if spec.count > 1 && spec.hatch_range.is_none() {
            return Err(invalid(
                slug,
                "count",
                "more than one unit only from a hatching morph (one with hatch_range)",
            ));
        }
        let count = u32::from(spec.count);
        let fits = target.mineral_cost.checked_mul(count).is_some()
            && target.gas_cost.checked_mul(count).is_some()
            && target.supply_cost.checked_mul(count).is_some();
        if !fits {
            return Err(invalid(
                slug,
                "count",
                "count times the target's costs must be representable",
            ));
        }
        Ok(())
    }

    /// Checks one morph of `source` and returns its target.
    fn validate_morph(&self, source: &UnitArchetype, spec: &MorphSpec) -> SimResult<UnitTypeId> {
        let slug = source.slug.as_str();
        let target = self.get_by_slug(&spec.into).ok_or_else(|| {
            invalid(
                slug,
                "into",
                "must name an archetype of the complete catalog",
            )
        })?;
        if target.unit_type_id == source.unit_type_id {
            return Err(invalid(slug, "into", "a morph must change the archetype"));
        }
        if spec.ticks <= SimScalar::ZERO {
            return Err(invalid(slug, "ticks", "must be positive"));
        }
        if spec.refund_percent > 100 {
            return Err(invalid(slug, "refund_percent", "must be at most 100"));
        }
        if spec.random_delay_max_ticks < SimScalar::ZERO {
            return Err(invalid(
                slug,
                "random_delay_max_ticks",
                "must be at least 0",
            ));
        }
        self.validate_morph_requirements(slug, spec)?;
        if spec.queue == is_structure(source) {
            self.validate_morph_shape(source, target, spec)?;
        } else {
            return Err(invalid(
                slug,
                "queue",
                "must be true exactly for a structure's morph",
            ));
        }
        Self::validate_morph_count(slug, target, spec)?;
        if Self::morph_increment(source, target, spec.count).is_none() {
            return Err(invalid(
                slug,
                "into",
                "the target's minerals, gas and supply must each be at least the source's",
            ));
        }
        let via_hangar = spec
            .via
            .as_deref()
            .and_then(|via| self.get_by_slug(via))
            .is_some_and(|via| via.capabilities.hangar.is_some());
        if source.capabilities.hangar.is_some()
            || target.capabilities.hangar.is_some()
            || via_hangar
        {
            return Err(invalid(
                slug,
                "into",
                "a hangar unit neither morphs nor is morphed into: its members are linked to it",
            ));
        }
        if spec.back_morph
            && !target.capabilities.morphs.iter().any(|back| {
                !back.back_morph
                    && self
                        .get_by_slug(&back.into)
                        .is_some_and(|into| into.unit_type_id == source.unit_type_id)
            })
        {
            return Err(invalid(
                slug,
                "back_morph",
                "a reverse needs the target's own forward morph into the source",
            ));
        }
        Ok(target.unit_type_id)
    }

    /// The morph's required structures resolve to structures, each once.
    fn validate_morph_requirements(&self, slug: &str, spec: &MorphSpec) -> SimResult<()> {
        let mut seen = BTreeSet::new();
        for required in &spec.requires_structures {
            let structure = self
                .get_by_slug(required)
                .filter(|archetype| is_structure(archetype))
                .ok_or_else(|| {
                    invalid(
                        slug,
                        "requires_structures",
                        "must name structures of the complete catalog",
                    )
                })?;
            if !seen.insert(structure.unit_type_id) {
                return Err(invalid(
                    slug,
                    "requires_structures",
                    "duplicate reference under catalog lookup semantics",
                ));
            }
        }
        Ok(())
    }

    /// The rules that depend on whether the morph is a structure's queue job or a unit's state.
    fn validate_morph_shape(
        &self,
        source: &UnitArchetype,
        target: &UnitArchetype,
        spec: &MorphSpec,
    ) -> SimResult<()> {
        let slug = source.slug.as_str();
        if spec.queue {
            // The morphing structure keeps its foundation and its map record (D-4, D-6).
            if target.shape != source.shape {
                return Err(invalid(
                    slug,
                    "into",
                    "a structure morphs into a structure of the same footprint and shape",
                ));
            }
            let unit_only = [
                ("via", spec.via.is_some()),
                ("mobile_while_morphing", spec.mobile_while_morphing),
                ("cancel_kills", spec.cancel_kills),
                ("hatch_range", spec.hatch_range.is_some()),
                (
                    "random_delay_max_ticks",
                    spec.random_delay_max_ticks != SimScalar::ZERO,
                ),
                ("to_selection", spec.to_selection),
            ];
            if let Some((field, _)) = unit_only.into_iter().find(|(_, set)| *set) {
                return Err(invalid(slug, field, "a structure's morph cannot carry it"));
            }
            return validate_autocast_disabler(slug, target, spec);
        }
        if spec.disables_autocast_ticks.is_some() {
            return Err(invalid(
                slug,
                "disables_autocast_ticks",
                "only a structure's morph holds off automatic morphs",
            ));
        }
        if is_structure(target) {
            return Err(invalid(slug, "into", "a unit morphs into a unit"));
        }
        // A hatch removes the egg and creates the target (plan D-9): it needs an egg to remove
        // and a place to search.
        if let Some(range) = spec.hatch_range {
            if range <= SimScalar::ZERO {
                return Err(invalid(slug, "hatch_range", "must be positive"));
            }
            if spec.via.is_none() {
                return Err(invalid(
                    slug,
                    "hatch_range",
                    "a hatch needs a cocoon (`via`) to hatch from",
                ));
            }
        }
        if spec
            .hatch_crowd_range
            .is_some_and(|wide| spec.hatch_range.is_none_or(|range| wide <= range))
        {
            return Err(invalid(
                slug,
                "hatch_crowd_range",
                "must be above the `hatch_range` of a hatching morph",
            ));
        }
        if let Some(via) = &spec.via {
            let cocoon = self.get_by_slug(via).ok_or_else(|| {
                invalid(
                    slug,
                    "via",
                    "must name an archetype of the complete catalog",
                )
            })?;
            if is_structure(cocoon) {
                return Err(invalid(slug, "via", "a unit morphs through a unit"));
            }
            if cocoon.unit_type_id == source.unit_type_id
                || cocoon.unit_type_id == target.unit_type_id
            {
                return Err(invalid(
                    slug,
                    "via",
                    "the cocoon differs from the source and the target",
                ));
            }
        }
        Ok(())
    }

    /// Checks every morph re-timing ([`UpgradeEffect::ModifyMorphTiming`]; plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-2): its source archetype has a unit morph into
    /// its target, and under any set of completed upgrades the morph's duration stays positive
    /// and its random maximum at least 0, every negative delta summed onto the authored value.
    /// The error names the upgrade whose delta first crosses a bound, in upgrade-id order.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the upgrade and the field.
    pub(super) fn validate_morph_timings(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        // The least duration and random maximum reachable per (source, target) morph.
        let mut least: BTreeMap<(&str, &str), (SimScalar, SimScalar)> = BTreeMap::new();
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                let UpgradeEffect::ModifyMorphTiming {
                    source_slug,
                    into_slug,
                    ticks_delta,
                    random_delay_max_delta,
                } = effect
                else {
                    continue;
                };
                let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
                    definition: upgrade.slug.clone(),
                    field: format!("ModifyMorphTiming.{field}"),
                    reason,
                };
                let spec = self
                    .get_by_slug(source_slug)
                    .ok_or_else(|| {
                        invalid(
                            "source_slug",
                            "must reference an archetype in the unit catalog",
                        )
                    })?
                    .capabilities
                    .morphs
                    .iter()
                    .find(|spec| {
                        !spec.queue
                            && self.get_by_slug(&spec.into).is_some_and(|into| {
                                self.get_by_slug(into_slug)
                                    .is_some_and(|named| named.unit_type_id == into.unit_type_id)
                            })
                    })
                    .ok_or_else(|| {
                        invalid(
                            "into_slug",
                            "must name a unit morph the source archetype has",
                        )
                    })?;
                let entry = least
                    .entry((source_slug.as_str(), into_slug.as_str()))
                    .or_insert((spec.ticks, spec.random_delay_max_ticks));
                if *ticks_delta < SimScalar::ZERO {
                    entry.0 = entry.0.saturating_add(*ticks_delta);
                }
                if *random_delay_max_delta < SimScalar::ZERO {
                    entry.1 = entry.1.saturating_add(*random_delay_max_delta);
                }
                if entry.0 <= SimScalar::ZERO {
                    return Err(invalid(
                        "ticks_delta",
                        "must keep the morph's duration positive",
                    ));
                }
                if entry.1 < SimScalar::ZERO {
                    return Err(invalid(
                        "random_delay_max_delta",
                        "must not take the morph's random maximum below 0 ticks",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Every `morph_only` row is the target of some morph, and no archetype trains it (D-3).
    fn validate_morph_only(&self) -> SimResult<()> {
        let reached: BTreeSet<UnitTypeId> = self
            .archetypes()
            .flat_map(|source| &source.capabilities.morphs)
            .filter_map(|spec| self.get_by_slug(&spec.into))
            .map(|target| target.unit_type_id)
            .collect();
        for archetype in self.archetypes().filter(|a| a.morph_only) {
            if !reached.contains(&archetype.unit_type_id) {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: archetype.slug.clone(),
                    field: "morph_only".to_owned(),
                    reason: "a morph-only row must be the target of some morph",
                });
            }
        }
        for trainer in self.archetypes() {
            let trains_morph_only = trainer.trains_units.iter().any(|slug| {
                self.get_by_slug(slug)
                    .is_some_and(|product| product.morph_only)
            });
            if trains_morph_only {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: trainer.slug.clone(),
                    field: "trains_units".to_owned(),
                    reason: "a morph-only row cannot be trained",
                });
            }
        }
        Ok(())
    }

    /// The forward morphs (every morph but a declared reverse) form no cycle.
    fn validate_morph_cycles(&self) -> SimResult<()> {
        let mut edges: BTreeMap<UnitTypeId, Vec<UnitTypeId>> = BTreeMap::new();
        for source in self.archetypes() {
            for spec in source.capabilities.morphs.iter().filter(|s| !s.back_morph) {
                if let Some(target) = self.get_by_slug(&spec.into) {
                    edges
                        .entry(source.unit_type_id)
                        .or_default()
                        .push(target.unit_type_id);
                }
            }
        }
        // Iterative depth-first search with three colours: absent (unvisited), `false` (on the
        // current path) and `true` (finished). An edge into the current path closes a cycle.
        let mut state: BTreeMap<UnitTypeId, bool> = BTreeMap::new();
        for &start in edges.keys() {
            if state.contains_key(&start) {
                continue;
            }
            let mut stack = vec![(start, 0_usize)];
            state.insert(start, false);
            while let Some(&mut (node, ref mut next)) = stack.last_mut() {
                let successors = edges.get(&node).map_or(&[][..], Vec::as_slice);
                if let Some(&successor) = successors.get(*next) {
                    *next += 1;
                    match state.get(&successor) {
                        Some(false) => {
                            let slug = self.get(node).map(|a| a.slug.clone())?;
                            return Err(invalid(
                                &slug,
                                "into",
                                "forward morphs form a cycle; mark the reverse with back_morph",
                            ));
                        }
                        Some(true) => {}
                        None => {
                            state.insert(successor, false);
                            stack.push((successor, 0));
                        }
                    }
                } else {
                    state.insert(node, true);
                    stack.pop();
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::SimScalar;

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    /// An edit of a morph spec, one refusal case.
    type Edit = Box<dyn Fn(&mut MorphSpec)>;

    /// The shipped bundle: units, structures and factions as the game loads them.
    fn shipped() -> SimResult<UnitCatalog> {
        UnitCatalog::from_ron_str_bundle(
            &crate::test_support::shipped_factions(),
            include_str!("../../../../assets/catalog/units.ron"),
            include_str!("../../../../assets/catalog/structures.ron"),
        )
    }

    /// The shipped bundle with every authored morph, morph-only flag and morph-switched power
    /// field removed, so a test
    /// authors exactly the morphs it checks (the shipped command-hall morphs of plan WP2 would
    /// otherwise leave a morph-only row unreached when a test replaces its source's list).
    fn without_morphs() -> SimResult<UnitCatalog> {
        let mut catalog = shipped()?;
        let ids: Vec<UnitTypeId> = catalog.archetypes().map(|a| a.unit_type_id).collect();
        for id in ids {
            let archetype = catalog.get_mut(id)?;
            archetype.capabilities.morphs.clear();
            // A field switched on by a morph needs a structure morph (plan WP6's Gateway).
            archetype
                .capabilities
                .power_sources
                .retain(|source| !source.only_while_morphing);
            archetype.morph_only = false;
        }
        Ok(catalog)
    }

    /// Three distinct mobile units without a hangar and two distinct structures of one shape
    /// plus one of another shape, chosen by capability and catalog order, never by identity.
    struct Cast {
        units: [UnitTypeId; 3],
        same_shape: [UnitTypeId; 2],
        other_shape: UnitTypeId,
    }

    fn cast(catalog: &UnitCatalog) -> Result<Cast, Box<dyn std::error::Error>> {
        let units: Vec<UnitTypeId> = catalog
            .archetypes()
            .filter(|a| !is_structure(a) && a.capabilities.hangar.is_none())
            .map(|a| a.unit_type_id)
            .take(3)
            .collect();
        let structures: Vec<&UnitArchetype> =
            catalog.archetypes().filter(|a| is_structure(a)).collect();
        let (first, second) = structures
            .iter()
            .enumerate()
            .find_map(|(index, a)| {
                structures[index + 1..]
                    .iter()
                    .find(|b| b.shape == a.shape)
                    .map(|b| (a.unit_type_id, b.unit_type_id))
            })
            .ok_or("two structures of one shape")?;
        let first_shape = catalog.get(first)?.shape;
        let other_shape = structures
            .iter()
            .find(|a| a.shape != first_shape)
            .ok_or("a structure of another shape")?
            .unit_type_id;
        Ok(Cast {
            units: units.try_into().map_err(|_| "three mobile units")?,
            same_shape: [first, second],
            other_shape,
        })
    }

    /// A unit morph into `into`, with every option off.
    fn spec_into(catalog: &UnitCatalog, into: UnitTypeId) -> SimResult<MorphSpec> {
        Ok(MorphSpec {
            into: catalog.get(into)?.slug.clone(),
            via: None,
            ticks: SimScalar::from_i32(10),
            refund_percent: 75,
            requires_structures: Vec::new(),
            mobile_while_morphing: false,
            heal_on_finish: false,
            queue: false,
            cancel_kills: false,
            back_morph: false,
            requires_upgrades: Vec::new(),
            hatch_range: None,
            hatch_crowd_range: None,
            count: 1,
            disables_autocast_ticks: None,
            random_delay_max_ticks: SimScalar::ZERO,
            to_selection: false,
        })
    }

    /// Gives `source` the single morph `spec`, with the target's totals raised to the source's so
    /// the increment is never negative unless a case lowers it.
    fn author(
        catalog: &mut UnitCatalog,
        source: UnitTypeId,
        spec: MorphSpec,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (minerals, gas, supply) = {
            let a = catalog.get(source)?;
            (a.mineral_cost, a.gas_cost, a.supply_cost)
        };
        if let Some(target) = catalog.get_by_slug(&spec.into).map(|a| a.unit_type_id) {
            let target = catalog.get_mut(target)?;
            target.mineral_cost = target.mineral_cost.max(minerals);
            target.gas_cost = target.gas_cost.max(gas);
            target.supply_cost = target.supply_cost.max(supply);
        }
        catalog.get_mut(source)?.capabilities.morphs = vec![spec];
        Ok(())
    }

    /// The field a validation refused, or the outcome as text.
    fn refused(catalog: &UnitCatalog) -> String {
        match catalog.validate_morphs() {
            Err(SimCoreError::CatalogInvalidValue { field, .. }) => field,
            Err(other) => format!("other error: {other}"),
            Ok(()) => "loaded".to_owned(),
        }
    }

    /// D-2: the increment is the difference of totals, and a cheaper target in any of the three
    /// has none.
    #[test]
    fn the_increment_is_the_difference_of_totals() -> TestResult {
        let catalog = shipped()?;
        let mut source = catalog.archetypes().next().ok_or("a row")?.clone();
        source.mineral_cost = 75;
        source.gas_cost = 25;
        source.supply_cost = Supply::whole(2);
        let mut target = source.clone();
        target.mineral_cost = 100;
        target.gas_cost = 100;
        target.supply_cost = Supply::whole(3);
        assert_eq!(
            UnitCatalog::morph_increment(&source, &target, 1),
            Some(MorphIncrement {
                minerals: 25,
                gas: 75,
                supply: Supply::whole(1)
            })
        );
        for (minerals, gas, supply) in [(74, 25, 2), (75, 24, 2), (75, 25, 1)] {
            let mut cheaper = source.clone();
            cheaper.mineral_cost = minerals;
            cheaper.gas_cost = gas;
            cheaper.supply_cost = Supply::whole(supply);
            assert_eq!(UnitCatalog::morph_increment(&source, &cheaper, 1), None);
        }
        Ok(())
    }

    /// Plan `2026-12-05-half-unit-supply` D-5: the increment of a morph into `count` units is
    /// `count` times the target's totals less the source's; an overflowing product is `None`.
    #[test]
    fn the_increment_of_a_pair_is_twice_the_target_less_the_source() -> TestResult {
        let catalog = shipped()?;
        let mut source = catalog.archetypes().next().ok_or("a row")?.clone();
        source.mineral_cost = 0;
        source.gas_cost = 0;
        source.supply_cost = Supply::ZERO;
        let mut target = source.clone();
        target.mineral_cost = 25;
        target.gas_cost = 0;
        target.supply_cost = Supply::HALF;
        assert_eq!(
            UnitCatalog::morph_increment(&source, &target, 2),
            Some(MorphIncrement {
                minerals: 50,
                gas: 0,
                supply: Supply::ONE
            })
        );
        source.mineral_cost = 60;
        assert_eq!(UnitCatalog::morph_increment(&source, &target, 2), None);
        target.mineral_cost = u32::MAX;
        source.mineral_cost = 0;
        assert_eq!(UnitCatalog::morph_increment(&source, &target, 2), None);
        Ok(())
    }

    /// Plan `2026-12-05-half-unit-supply` D-5: `count` is at least one, above one only on a
    /// hatching morph, and `count` targets' costs must fit.
    #[test]
    fn a_morph_count_is_checked() -> TestResult {
        let base = without_morphs()?;
        let cast = cast(&base)?;
        let [source, target, cocoon] = cast.units;
        let hatching = |catalog: &UnitCatalog, count: u8| -> SimResult<MorphSpec> {
            Ok(MorphSpec {
                via: Some(catalog.get(cocoon)?.slug.clone()),
                hatch_range: Some(SimScalar::from_i32(4)),
                count,
                ..spec_into(catalog, target)?
            })
        };
        let mut catalog = base.clone();
        author(&mut catalog, source, hatching(&base, 2)?)?;
        // The pair's costs: the source's totals are at most one target's, so two cover them.
        catalog.validate_morphs()?;
        author(&mut catalog, source, hatching(&base, 0)?)?;
        assert_eq!(refused(&catalog), "morphs.count");
        author(
            &mut catalog,
            source,
            MorphSpec {
                count: 2,
                ..spec_into(&base, target)?
            },
        )?;
        assert_eq!(refused(&catalog), "morphs.count", "no pair without a hatch");
        author(&mut catalog, source, hatching(&base, 2)?)?;
        catalog.get_mut(target)?.mineral_cost = u32::MAX;
        assert_eq!(
            refused(&catalog),
            "morphs.count",
            "two targets' cost overflows"
        );
        Ok(())
    }

    /// The range past a crowd widens a hatch: it needs one, and lies above it.
    #[test]
    fn a_crowd_range_lies_above_a_hatch_range() -> TestResult {
        let base = without_morphs()?;
        let cast = cast(&base)?;
        let [source, target, cocoon] = cast.units;
        let mut catalog = base.clone();
        for (range, wide, fits) in [(Some(4), 5, true), (Some(4), 4, false), (None, 5, false)] {
            let spec = MorphSpec {
                via: Some(base.get(cocoon)?.slug.clone()),
                hatch_range: range.map(SimScalar::from_i32),
                hatch_crowd_range: Some(SimScalar::from_i32(wide)),
                ..spec_into(&base, target)?
            };
            author(&mut catalog, source, spec)?;
            if fits {
                catalog.validate_morphs()?;
            } else {
                assert_eq!(refused(&catalog), "morphs.hatch_crowd_range");
            }
        }
        Ok(())
    }

    /// Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-7: an autocast disabler is positive,
    /// on a structure's morph into an archetype with a morph autocast; the shipped one, on the
    /// Warp Gate analogue's morph back, loads.
    #[test]
    fn an_autocast_disabler_is_checked() -> TestResult {
        let base = shipped()?;
        let holder = base
            .archetypes()
            .find(|a| {
                a.capabilities
                    .morphs
                    .iter()
                    .any(|m| m.disables_autocast_ticks.is_some())
            })
            .ok_or("the shipped back morph holds an autocast off")?
            .unit_type_id;
        let set = |catalog: &mut UnitCatalog, id: UnitTypeId, ticks: Option<u16>| -> TestResult {
            let morph = catalog
                .get_mut(id)?
                .capabilities
                .morphs
                .first_mut()
                .ok_or("a morph")?;
            morph.disables_autocast_ticks = ticks;
            Ok(())
        };
        let mut catalog = base.clone();
        set(&mut catalog, holder, Some(0))?;
        assert_eq!(refused(&catalog), "morphs.disables_autocast_ticks", "zero");
        // The forward morph's target, the Warp Gate analogue, has no morph autocast.
        let forward = base
            .archetypes()
            .find(|a| {
                a.capabilities
                    .morphs
                    .first()
                    .is_some_and(|m| m.queue && !m.back_morph)
                    && a.unit_type_id != holder
                    && base
                        .get_by_slug(&a.capabilities.morphs[0].into)
                        .is_some_and(|t| {
                            t.capabilities.autocasts.iter().all(|autocast| {
                                !matches!(autocast.source, sim_types::AutocastSource::Morph(_))
                            })
                        })
            })
            .ok_or("a structure morph into a row with no morph autocast")?
            .unit_type_id;
        let mut catalog = base.clone();
        set(&mut catalog, forward, Some(36))?;
        assert_eq!(
            refused(&catalog),
            "morphs.disables_autocast_ticks",
            "nothing to hold"
        );
        let unit_morph = base
            .archetypes()
            .find(|a| a.capabilities.morphs.first().is_some_and(|m| !m.queue))
            .ok_or("a unit morph")?
            .unit_type_id;
        let mut catalog = base.clone();
        set(&mut catalog, unit_morph, Some(36))?;
        assert_eq!(
            refused(&catalog),
            "morphs.disables_autocast_ticks",
            "a unit morph"
        );
        base.validate_morphs()?;
        Ok(())
    }

    /// The shipped catalog's morphs validate, and each of its morph-only rows is the target of
    /// one of them (plan WP2 authors the first).
    #[test]
    fn the_shipped_morphs_validate_and_reach_every_morph_only_row() -> TestResult {
        let catalog = shipped()?;
        catalog.validate_morphs()?;
        let morph_only: Vec<&UnitArchetype> =
            catalog.archetypes().filter(|a| a.morph_only).collect();
        assert!(
            !morph_only.is_empty(),
            "the shipped catalog has morph-only rows"
        );
        for target in morph_only {
            assert!(
                catalog.archetypes().any(|source| source
                    .capabilities
                    .morphs
                    .iter()
                    .any(|spec| spec.into == target.slug)),
                "{} is reached by a morph",
                target.slug
            );
        }
        Ok(())
    }

    /// 5.0.14 `TechAliasArray`: a structure meets the requirements of every type that reaches it
    /// by forward morphs, transitively, and of itself; never the other way, and never through a
    /// declared reverse.
    #[test]
    fn a_morph_target_meets_its_sources_requirements() -> TestResult {
        let mut catalog = without_morphs()?;
        let cast = cast(&catalog)?;
        let [first, second] = cast.same_shape;
        let shape = catalog.get(first)?.shape;
        let third = catalog
            .archetypes()
            .find(|a| a.shape == shape && a.unit_type_id != first && a.unit_type_id != second)
            .ok_or("a third structure of the shape")?
            .unit_type_id;
        let mut forward = spec_into(&catalog, second)?;
        forward.queue = true;
        author(&mut catalog, first, forward)?;
        let mut onward = spec_into(&catalog, third)?;
        onward.queue = true;
        author(&mut catalog, second, onward)?;
        catalog.validate_morphs()?;
        for (owned, required, meets) in [
            (first, first, true),
            (second, first, true),
            (third, first, true),
            (third, second, true),
            (first, second, false),
            (second, third, false),
            (cast.other_shape, first, false),
        ] {
            assert_eq!(
                catalog.meets_requirement(owned, required),
                meets,
                "{owned:?} meets {required:?}"
            );
        }
        // A declared reverse from the third back to the second aliases nothing (`author` raises
        // the second's totals to the third's, so both increments stay nonnegative).
        let mut back = spec_into(&catalog, second)?;
        back.queue = true;
        back.back_morph = true;
        author(&mut catalog, third, back)?;
        catalog.validate_morphs()?;
        assert!(!catalog.meets_requirement(second, third));
        assert!(catalog.meets_requirement(third, second));
        Ok(())
    }

    /// The shipped aliases: the Lair and Hive analogues meet the Hatchery analogue's
    /// requirement, the Hive the Lair's, the Greater Spire the Spire's, and the Orbital and
    /// Planetary Fortress analogues the Command Center's; found by analogue, never by slug.
    #[test]
    fn the_shipped_morph_targets_meet_their_sources_requirements() -> TestResult {
        let catalog = shipped()?;
        let id = |name: &str| -> Result<UnitTypeId, Box<dyn std::error::Error>> {
            Ok(catalog
                .archetypes()
                .find(|a| {
                    a.sc2_analogue()
                        .and_then(|analogue| analogue.split(" (").next())
                        == Some(name)
                })
                .ok_or_else(|| format!("the {name} analogue"))?
                .unit_type_id)
        };
        for (owned, required) in [
            ("Lair", "Hatchery"),
            ("Hive", "Hatchery"),
            ("Hive", "Lair"),
            ("Greater Spire", "Spire"),
            ("Orbital Command", "Command Center"),
            ("Planetary Fortress", "Command Center"),
        ] {
            assert!(
                catalog.meets_requirement(id(owned)?, id(required)?),
                "{owned} meets {required}"
            );
            assert!(
                !catalog.meets_requirement(id(required)?, id(owned)?),
                "{required} does not meet {owned}"
            );
        }
        Ok(())
    }

    /// A valid unit morph through a cocoon and a valid structure morph load, and the lookups
    /// find them.
    #[test]
    fn valid_morphs_load_and_resolve() -> TestResult {
        let mut catalog = without_morphs()?;
        let cast = cast(&catalog)?;
        let [src, dst, coc] = cast.units;
        let mut unit = spec_into(&catalog, dst)?;
        unit.via = Some(catalog.get(coc)?.slug.clone());
        author(&mut catalog, src, unit)?;
        let [hall, hall_to] = cast.same_shape;
        let mut structure = spec_into(&catalog, hall_to)?;
        structure.queue = true;
        author(&mut catalog, hall, structure)?;
        catalog.get_mut(hall_to)?.morph_only = true;
        catalog.validate_morphs()?;
        let source = catalog.get(src)?;
        assert_eq!(
            catalog.morph_spec(source, dst).map(|spec| spec.via.clone()),
            Some(Some(catalog.get(coc)?.slug.clone()))
        );
        assert!(catalog.morph_spec(source, coc).is_none());
        Ok(())
    }

    /// Every rule of the module docs refuses its case, naming the field.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one table of refusals, each case a line; tests are exempt (charter §2.4)"
    )]
    fn invalid_morphs_are_refused_naming_the_field() -> TestResult {
        let base = without_morphs()?;
        let cast = cast(&base)?;
        let [src, dst, coc] = cast.units;
        let [hall, hall_to] = cast.same_shape;
        let structure_slug = base.get(hall)?.slug.clone();
        let unit_slug = base.get(coc)?.slug.clone();
        let unit_cases: Vec<(Edit, &str)> = vec![
            (
                Box::new(|m| m.into = "no_such_row".to_owned()),
                "morphs.into",
            ),
            (Box::new(|m| m.ticks = SimScalar::ZERO), "morphs.ticks"),
            (
                Box::new(|m| m.refund_percent = 101),
                "morphs.refund_percent",
            ),
            (
                Box::new(move |m| m.requires_structures = vec![unit_slug.clone()]),
                "morphs.requires_structures",
            ),
            (
                Box::new({
                    let slug = structure_slug.clone();
                    move |m| m.requires_structures = vec![slug.clone(), slug.clone()]
                }),
                "morphs.requires_structures",
            ),
            (Box::new(|m| m.queue = true), "morphs.queue"),
            (
                Box::new(|m| m.via = Some("no_such_row".to_owned())),
                "morphs.via",
            ),
            (
                Box::new({
                    let slug = structure_slug.clone();
                    move |m| m.via = Some(slug.clone())
                }),
                "morphs.via",
            ),
            (Box::new(|m| m.back_morph = true), "morphs.back_morph"),
            (
                Box::new(|m| m.random_delay_max_ticks = -SimScalar::ONE),
                "morphs.random_delay_max_ticks",
            ),
        ];
        for (edit, field) in unit_cases {
            let mut catalog = base.clone();
            let mut spec = spec_into(&catalog, dst)?;
            edit(&mut spec);
            author(&mut catalog, src, spec)?;
            assert_eq!(refused(&catalog), field);
        }
        // The cocoon is the target; the target is the source.
        let mut catalog = base.clone();
        let mut spec = spec_into(&catalog, dst)?;
        spec.via = Some(catalog.get(dst)?.slug.clone());
        author(&mut catalog, src, spec)?;
        assert_eq!(refused(&catalog), "morphs.via");
        let mut catalog = base.clone();
        let spec = spec_into(&catalog, src)?;
        author(&mut catalog, src, spec)?;
        assert_eq!(refused(&catalog), "morphs.into");
        // A unit into a structure; a cheaper target.
        let mut catalog = base.clone();
        let spec = spec_into(&catalog, hall)?;
        author(&mut catalog, src, spec)?;
        assert_eq!(refused(&catalog), "morphs.into");
        let mut catalog = base.clone();
        let spec = spec_into(&catalog, dst)?;
        author(&mut catalog, src, spec)?;
        catalog.get_mut(dst)?.mineral_cost = catalog.get(src)?.mineral_cost;
        catalog.get_mut(src)?.mineral_cost = catalog.get(dst)?.mineral_cost + 1;
        assert_eq!(refused(&catalog), "morphs.into");
        // The same target twice.
        let mut catalog = base.clone();
        let spec = spec_into(&catalog, dst)?;
        author(&mut catalog, src, spec.clone())?;
        catalog.get_mut(src)?.capabilities.morphs.push(spec);
        assert_eq!(refused(&catalog), "morphs.into");
        // Structure morphs: a queue job, same shape, no unit-only option.
        let structure_cases: Vec<(Edit, UnitTypeId, &str)> = vec![
            (Box::new(|m| m.queue = false), hall_to, "morphs.queue"),
            (Box::new(|_| {}), cast.other_shape, "morphs.into"),
            (
                Box::new(|m| m.mobile_while_morphing = true),
                hall_to,
                "morphs.mobile_while_morphing",
            ),
            (
                Box::new(|m| m.cancel_kills = true),
                hall_to,
                "morphs.cancel_kills",
            ),
            (
                Box::new(|m| m.random_delay_max_ticks = SimScalar::ONE),
                hall_to,
                "morphs.random_delay_max_ticks",
            ),
            (
                Box::new(|m| m.to_selection = true),
                hall_to,
                "morphs.to_selection",
            ),
        ];
        for (edit, target, field) in structure_cases {
            let mut catalog = base.clone();
            let mut spec = spec_into(&catalog, target)?;
            spec.queue = true;
            edit(&mut spec);
            author(&mut catalog, hall, spec)?;
            assert_eq!(refused(&catalog), field);
        }
        Ok(())
    }

    /// Forward morphs form no cycle; a declared reverse may close one.
    #[test]
    fn a_cycle_needs_a_declared_reverse() -> TestResult {
        let base = without_morphs()?;
        let [a, b, _] = cast(&base)?.units;
        let mut catalog = base.clone();
        let spec = spec_into(&catalog, b)?;
        author(&mut catalog, a, spec)?;
        // Equal totals both ways, so both increments are zero.
        let (minerals, gas, supply) = {
            let x = catalog.get(b)?;
            (x.mineral_cost, x.gas_cost, x.supply_cost)
        };
        let source = catalog.get_mut(a)?;
        source.mineral_cost = minerals;
        source.gas_cost = gas;
        source.supply_cost = supply;
        let back = spec_into(&catalog, a)?;
        catalog.get_mut(b)?.capabilities.morphs = vec![back.clone()];
        assert_eq!(refused(&catalog), "morphs.into");
        catalog.get_mut(b)?.capabilities.morphs = vec![MorphSpec {
            back_morph: true,
            ..back
        }];
        catalog.validate_morphs()?;
        Ok(())
    }

    /// D-3: a morph-only row is reached by a morph and trained by no structure.
    #[test]
    fn a_morph_only_row_is_reached_and_never_trained() -> TestResult {
        let base = without_morphs()?;
        let trained = base
            .archetypes()
            .flat_map(|trainer| &trainer.trains_units)
            .filter_map(|slug| base.get_by_slug(slug))
            .find(|a| !is_structure(a) && a.capabilities.hangar.is_none())
            .ok_or("a trained mobile unit")?
            .unit_type_id;
        let source = cast(&base)?
            .units
            .into_iter()
            .find(|&id| id != trained)
            .ok_or("another unit")?;
        let mut catalog = base.clone();
        catalog.get_mut(trained)?.morph_only = true;
        assert_eq!(refused(&catalog), "morph_only");
        let spec = spec_into(&catalog, trained)?;
        author(&mut catalog, source, spec)?;
        assert_eq!(refused(&catalog), "trains_units");
        let slug = catalog.get(trained)?.slug.clone();
        let trainers: Vec<UnitTypeId> = catalog
            .archetypes()
            .filter(|a| a.trains_units.contains(&slug))
            .map(|a| a.unit_type_id)
            .collect();
        for trainer in trainers {
            catalog
                .get_mut(trainer)?
                .trains_units
                .retain(|s| *s != slug);
        }
        catalog.validate_morphs()?;
        Ok(())
    }
}
