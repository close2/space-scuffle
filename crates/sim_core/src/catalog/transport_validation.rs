//! Transport spec validation (plan `2026-12-07-transport-unload-cadence` D-1).
//!
//! # Responsibility
//! A carrier's archetype carries a [`sim_types::TransportSpec`]
//! ([`sim_types::ArchetypeCapabilities::transport`], 5.0.14 `CAbilTransport`). This module
//! refuses, with a typed [`CatalogError::InvalidTransport`] naming the row, every spec the
//! simulation cannot run:
//! - no slot, a passenger count of zero, or a size limit of zero or above the slots;
//! - a negative load range or a unload reach that is not positive;
//! - a Load All radius that is not positive (plan `2026-12-07-transport-unload-cadence`
//!   Amendment 1, D-A4);
//! - a passenger slug naming no archetype (refused while the row is converted, before this
//!   module runs);
//! - a unit's `cargo_size` above [`MAX_CARGO_SIZE`] (checked on the authored row, with the
//!   rule that no structure row authors one; plan `2026-12-09-bunker-garrison` D-2);
//! - a spec on an archetype that is neither mobile nor a structure (5.0.14 has transports of
//!   both kinds; an immobile unit has no way to unload anywhere but where it stands and no
//!   analogue in the game);
//! - a garrison on a carrier that is not a structure (a passenger's firing position is set once
//!   at boarding, and 5.0.14 has no mobile garrison), or with a negative range bonus (plan
//!   `2026-12-09-bunker-garrison` D-1);
//! - a passenger faction slug naming no faction (refused while the row is converted).
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_transports`]
//! over the complete catalog, beside the other capability checks. The rule that a hangar member
//! carries no passengers stays in `hangar_validation.rs`. The simulation's transport orders
//! (`crate::transport`) read only validated specs.
//!
//! # Invariants
//! On a loaded catalog every transport spec satisfies the module's rules, so readers may rely on
//! `max_unload_range > 0`, `load_all_radius > 0` when set and `1 ≤ max_cargo_size ≤
//! cargo_space`. An unload period of 0 is valid: 5.0.14's Command Center and Bunker set no
//! `UnloadPeriod`, and the period-0 unload sets every passenger with ground down at once (D-A8).

use super::spells::CatalogError;
use super::{UnitArchetype, UnitCatalog};
use crate::error::SimResult;
use sim_types::{ShapeKind, SimScalar, TransportSpec};
use thiserror::Error;

/// The most transport slots one unit may fill (`cargo_size`): 5.0.14's largest `CargoSize`, the
/// Thor's, Colossus's and Ultralisk's 8 (`liberty` UnitData:5269, :4050, :8025), which is also
/// the largest carrier's whole hold (plan `2026-12-09-bunker-garrison` D-2). A larger value could
/// never board anything, so validation refuses it as an authoring mistake.
pub const MAX_CARGO_SIZE: u32 = 8;

/// The rule an archetype's transport spec breaks (plan `2026-12-07-transport-unload-cadence`
/// D-1), carried by [`CatalogError::InvalidTransport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TransportRefusal {
    /// `cargo_space` is zero.
    #[error("cargo_space must be at least 1")]
    NoCargoSpace,
    /// `max_cargo_count` is zero.
    #[error("max_cargo_count must be at least 1")]
    NoCargoCount,
    /// `max_cargo_size` is zero or above `cargo_space`.
    #[error("max_cargo_size must be at least 1 and at most cargo_space")]
    CargoSizeOutOfRange,
    /// `load_range` is negative.
    #[error("load_range must not be negative")]
    NegativeLoadRange,
    /// `max_unload_range` is zero or negative.
    #[error("max_unload_range must be positive")]
    NonPositiveUnloadRange,
    /// `load_all_radius` is set and zero or negative.
    #[error("load_all_radius must be positive when set")]
    NonPositiveLoadAllRadius,
    /// A `passenger_types` slug names no archetype.
    #[error("passenger_types names an unknown archetype")]
    UnknownPassengerType,
    /// The archetype is an immobile unit, not a structure.
    #[error("only a mobile unit or a structure may carry passengers")]
    ImmobileUnit,
    /// A `passenger_factions` slug names no faction (plan `2026-12-09-bunker-garrison` D-1).
    #[error("passenger_factions names an unknown faction")]
    UnknownPassengerFaction,
    /// A garrison sits on a carrier that is not a structure (D-1).
    #[error("only a structure carrier may have a garrison")]
    GarrisonOnUnit,
    /// A garrison's `weapon_range_bonus` is negative (D-1).
    #[error("garrison weapon_range_bonus must not be negative")]
    NegativeRangeBonus,
}

impl UnitCatalog {
    /// Checks every archetype's transport spec (see the module docs).
    ///
    /// # Errors
    /// [`CatalogError::InvalidTransport`] naming the first row, in catalog order, whose spec
    /// breaks a rule.
    pub(super) fn validate_transports(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            let Some(spec) = &archetype.capabilities.transport else {
                continue;
            };
            if let Some(refusal) = transport_refusal(archetype, spec) {
                return Err(CatalogError::InvalidTransport {
                    definition: archetype.slug.clone(),
                    refusal,
                }
                .into());
            }
        }
        Ok(())
    }
}

/// Why `spec` cannot be `archetype`'s transport, if it cannot: the first rule broken, in the
/// order the module docs list them.
fn transport_refusal(archetype: &UnitArchetype, spec: &TransportSpec) -> Option<TransportRefusal> {
    let structure = matches!(archetype.shape, ShapeKind::BuildingDome { .. });
    let mobile = !structure && archetype.default_locomotion().max_speed > SimScalar::ZERO;
    let rules = [
        (spec.cargo_space >= 1, TransportRefusal::NoCargoSpace),
        (spec.max_cargo_count >= 1, TransportRefusal::NoCargoCount),
        (
            (1..=spec.cargo_space).contains(&spec.max_cargo_size),
            TransportRefusal::CargoSizeOutOfRange,
        ),
        (
            spec.load_range >= SimScalar::ZERO,
            TransportRefusal::NegativeLoadRange,
        ),
        (
            spec.max_unload_range > SimScalar::ZERO,
            TransportRefusal::NonPositiveUnloadRange,
        ),
        (
            spec.load_all_radius
                .is_none_or(|radius| radius > SimScalar::ZERO),
            TransportRefusal::NonPositiveLoadAllRadius,
        ),
        (structure || mobile, TransportRefusal::ImmobileUnit),
        (
            spec.garrison.is_none() || structure,
            TransportRefusal::GarrisonOnUnit,
        ),
        (
            spec.garrison
                .is_none_or(|garrison| garrison.weapon_range_bonus >= SimScalar::ZERO),
            TransportRefusal::NegativeRangeBonus,
        ),
    ];
    rules
        .into_iter()
        .find(|(holds, _)| !holds)
        .map(|(_, refusal)| refusal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SimCoreError;
    use sim_types::UnitTypeId;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The refusal of a validation, or the outcome as text.
    fn refused(catalog: &UnitCatalog) -> String {
        match catalog.validate_transports() {
            Err(SimCoreError::SpellCatalog(CatalogError::InvalidTransport { refusal, .. })) => {
                format!("{refusal:?}")
            }
            Err(other) => format!("other error: {other}"),
            Ok(()) => "loaded".to_owned(),
        }
    }

    /// A carrier of the shipped catalog, found by capability.
    fn carrier(catalog: &UnitCatalog) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
        Ok(catalog
            .archetypes()
            .find(|a| a.capabilities.transport.is_some())
            .ok_or("the shipped catalog has a carrier")?
            .unit_type_id)
    }

    /// Plan P-13 and Amendment 1 P-A20: each D-1 and D-A4 bound is refused with its typed
    /// refusal; the shipped specs load.
    #[test]
    fn each_bound_is_refused_with_its_typed_refusal() -> TestResult {
        type Edit = fn(&mut TransportSpec);
        let mut units = crate::test_support::shipped_catalogs().units;
        assert_eq!(refused(&units), "loaded");
        let id = carrier(&units)?;
        let cases: [(Edit, &str); 7] = [
            (|s| s.cargo_space = 0, "NoCargoSpace"),
            (|s| s.max_cargo_count = 0, "NoCargoCount"),
            (|s| s.max_cargo_size = 0, "CargoSizeOutOfRange"),
            (
                |s| s.max_cargo_size = s.cargo_space + 1,
                "CargoSizeOutOfRange",
            ),
            (
                |s| s.load_range = SimScalar::from_num(-1),
                "NegativeLoadRange",
            ),
            (
                |s| s.max_unload_range = SimScalar::ZERO,
                "NonPositiveUnloadRange",
            ),
            (
                |s| s.load_all_radius = Some(SimScalar::ZERO),
                "NonPositiveLoadAllRadius",
            ),
        ];
        for (edit, expected) in cases {
            let saved = units.get(id)?.clone();
            let spec = units
                .get_mut(id)?
                .capabilities
                .transport
                .as_mut()
                .ok_or("a spec")?;
            edit(spec);
            assert_eq!(refused(&units), expected);
            *units.get_mut(id)? = saved;
        }
        // A zero load range is legal (5.0.14's Bunker has `Range 0`).
        let spec = units
            .get_mut(id)?
            .capabilities
            .transport
            .as_mut()
            .ok_or("a spec")?;
        spec.load_range = SimScalar::ZERO;
        // A zero period is legal too (5.0.14's Command Center sets no `UnloadPeriod`; D-A8).
        spec.unload_period_ticks = 0;
        assert_eq!(refused(&units), "loaded");
        Ok(())
    }

    /// Plan P-13: a spec on an immobile unit is refused; on a structure it loads.
    #[test]
    fn only_a_mobile_unit_or_a_structure_carries() -> TestResult {
        let mut units = crate::test_support::shipped_catalogs().units;
        let spec = units
            .get(carrier(&units)?)?
            .capabilities
            .transport
            .clone()
            .ok_or("a spec")?;
        let structure = units
            .archetypes()
            .find(|a| matches!(a.shape, ShapeKind::BuildingDome { .. }))
            .ok_or("a structure")?
            .unit_type_id;
        units.get_mut(structure)?.capabilities.transport = Some(spec.clone());
        assert_eq!(refused(&units), "loaded");
        units.get_mut(structure)?.capabilities.transport = None;
        let walker = units
            .archetypes()
            .find(|a| {
                !matches!(a.shape, ShapeKind::BuildingDome { .. })
                    && a.capabilities.transport.is_none()
            })
            .ok_or("a unit")?
            .unit_type_id;
        let arch = units.get_mut(walker)?;
        arch.capabilities.transport = Some(spec);
        arch.default_locomotion.max_speed = SimScalar::ZERO;
        assert_eq!(refused(&units), "ImmobileUnit");
        Ok(())
    }

    /// A transport row naming passenger `slug` and faction `faction`, with `garrison` authored
    /// as given (`None` or a `Some((..))`).
    fn row(slug: &str, faction: &str, garrison: &str) -> String {
        format!(
            "(cargo_space: 5, max_cargo_count: 5, max_cargo_size: 1, load_range: 1.0, \
             max_unload_range: 3.0, unload_period_ticks: 0, cargo_death: false, \
             smart_load: false, load_all_radius: Some(8.0), passenger_types: [\"{slug}\"], \
             passenger_factions: [\"{faction}\"], passenger_attributes: [Biological], \
             targeted_unload: false, garrison: {garrison})"
        )
    }

    /// The refusal of converting `def`, or the outcome as text.
    fn converted(
        def: super::super::TransportSpecDef,
        ids: &std::collections::BTreeMap<String, UnitTypeId>,
    ) -> String {
        let factions = crate::test_support::shipped_factions();
        match def.into_spec("hall", ids, &factions) {
            Err(SimCoreError::SpellCatalog(CatalogError::InvalidTransport {
                definition,
                refusal,
            })) => format!("{definition}: {refusal:?}"),
            Err(other) => format!("other error: {other}"),
            Ok(_) => "converted".to_owned(),
        }
    }

    /// Amendment 1 P-A20 and plan `2026-12-09-bunker-garrison` D-1: a passenger slug that
    /// names no archetype is refused with `UnknownPassengerType`, a faction slug that names no
    /// faction with `UnknownPassengerFaction`, while the row converts; known slugs resolve to
    /// their ids and the attribute names to their flags.
    #[test]
    fn an_unknown_passenger_or_faction_slug_is_refused() -> TestResult {
        let factions = crate::test_support::shipped_factions();
        let faction = factions.factions().next().ok_or("a faction")?;
        let mut ids = std::collections::BTreeMap::new();
        ids.insert("known".to_owned(), UnitTypeId(7));
        let known: super::super::TransportSpecDef =
            ron::from_str(&row("known", &faction.slug, "None"))?;
        let spec = known.into_spec("hall", &ids, &factions)?;
        assert_eq!(&*spec.passenger_types, [UnitTypeId(7)]);
        assert_eq!(&*spec.passenger_factions, [faction.faction_id]);
        assert_eq!(
            spec.passenger_attributes,
            sim_types::AttributeFlags::BIOLOGICAL
        );
        assert_eq!(spec.garrison, None);
        let unknown = ron::from_str(&row("missing", &faction.slug, "None"))?;
        assert_eq!(converted(unknown, &ids), "hall: UnknownPassengerType");
        let unknown = ron::from_str(&row("known", "no_such_faction", "None"))?;
        assert_eq!(converted(unknown, &ids), "hall: UnknownPassengerFaction");
        Ok(())
    }

    /// Plan `2026-12-09-bunker-garrison` D-1: a garrison converts its range bonus to fixed
    /// point; on a structure carrier it validates, on a mobile one it is refused
    /// `GarrisonOnUnit`, and a negative bonus is refused `NegativeRangeBonus`.
    #[test]
    fn a_garrison_needs_a_structure_and_a_bonus_of_at_least_zero() -> TestResult {
        let factions = crate::test_support::shipped_factions();
        let faction = factions.factions().next().ok_or("a faction")?;
        let mut ids = std::collections::BTreeMap::new();
        ids.insert("known".to_owned(), UnitTypeId(7));
        let garrison = "Some((weapon_range_bonus: 1.0, melee_weapons_fire: false, \
                        redirect_attack: true, redirect_stop: true, redirect_stim: true))";
        let def: super::super::TransportSpecDef =
            ron::from_str(&row("known", &faction.slug, garrison))?;
        let spec = def.into_spec("hall", &ids, &factions)?;
        let held = spec.garrison.ok_or("a garrison")?;
        assert_eq!(held.weapon_range_bonus, SimScalar::from_num(1));
        assert!(!held.melee_weapons_fire && held.redirect_attack);
        let mut units = crate::test_support::shipped_catalogs().units;
        let structure = units
            .archetypes()
            .find(|a| matches!(a.shape, ShapeKind::BuildingDome { .. }))
            .ok_or("a structure")?
            .unit_type_id;
        let mobile = units
            .archetypes()
            .find(|a| {
                a.capabilities.transport.is_some()
                    && !matches!(a.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("a mobile carrier")?
            .unit_type_id;
        units.get_mut(structure)?.capabilities.transport = Some(spec.clone());
        assert_eq!(refused(&units), "loaded");
        let mut negative = spec.clone();
        negative.garrison = Some(sim_types::GarrisonSpec {
            weapon_range_bonus: SimScalar::from_num(-1),
            ..held
        });
        units.get_mut(structure)?.capabilities.transport = Some(negative);
        assert_eq!(refused(&units), "NegativeRangeBonus");
        units.get_mut(structure)?.capabilities.transport = None;
        units.get_mut(mobile)?.capabilities.transport = Some(spec);
        assert_eq!(refused(&units), "GarrisonOnUnit");
        Ok(())
    }

    /// Amendment 1 P-A20: a `ModifyTransport` on an archetype without a transport, or on no
    /// archetype, is refused; on a carrier it validates.
    #[test]
    fn a_transport_delta_needs_a_carrier() -> TestResult {
        let units = crate::test_support::shipped_catalogs().units;
        let carrier = units.get(carrier(&units)?)?.slug.clone();
        let plain = units
            .archetypes()
            .find(|a| a.capabilities.transport.is_none())
            .ok_or("a non-carrier")?
            .slug
            .clone();
        let effect = |target_slug: &str| sim_types::UpgradeEffect::ModifyTransport {
            target_slug: target_slug.to_owned(),
            cargo_space_delta: 5,
            max_cargo_count_delta: 5,
        };
        assert!(units
            .validate_transport_delta("u", &effect(&carrier))
            .is_ok());
        for target in [plain.as_str(), "no_such_archetype"] {
            assert!(
                matches!(
                    units.validate_transport_delta("u", &effect(target)),
                    Err(SimCoreError::CatalogInvalidValue { .. })
                ),
                "{target} refused"
            );
        }
        Ok(())
    }
}
