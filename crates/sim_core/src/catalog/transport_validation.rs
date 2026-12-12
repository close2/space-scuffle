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
//! - a passenger faction slug naming no faction (refused while the row is converted);
//! - a shared hold (plan `2026-12-09-nydus-network` D-1) on a carrier that is not a structure
//!   (a unit row naming one is refused while it is converted) or on a carrier with a garrison
//!   (5.0.14 has neither a mobile nor a firing hold); a hold slug that is blank or outside
//!   `[a-z0-9_]` (refused while the table is built, `holds.rs`);
//! - an initial unload delay on a carrier that is not a structure (plan
//!   `2026-12-09-nydus-network` D-4: a structure is in reach of an Unload All At point on the
//!   order's first tick or never, which is where the delay is taken; 5.0.14's only
//!   `InitialUnloadDelay` carriers are the Nydus Network's and Worm's structures);
//! - two specs naming one hold that disagree on a field of the hold's admission
//!   ([`CatalogError::HoldSpecMismatch`]): the hold admits, counts and kills its cargo as one,
//!   so those fields are the hold's, not an exit's.
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_transports`]
//! over the complete catalog, beside the other capability checks. The rule that a hangar member
//! carries no passengers stays in `hangar_validation.rs`; the rule that no `ModifyTransport`
//! upgrade targets a hold carrier is checked with the other upgrade deltas
//! (`UnitCatalog::validate_transport_delta`). The simulation's transport orders
//! (`crate::transport`) read only validated specs.
//!
//! # Invariants
//! On a loaded catalog every transport spec satisfies the module's rules, so readers may rely on
//! `max_unload_range > 0`, `load_all_radius > 0` when set and `1 ≤ max_cargo_size ≤
//! cargo_space`, and every carrier of one hold may be read for the hold's admission. An unload
//! period of 0 is valid: 5.0.14's Command Center and Bunker set no
//! `UnloadPeriod`, and the period-0 unload sets every passenger with ground down at once (D-A8).

use super::spells::CatalogError;
use super::{UnitArchetype, UnitCatalog};
use crate::error::SimResult;
use sim_types::{HoldId, ShapeKind, SimScalar, TransportSpec};
use std::collections::BTreeMap;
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
    /// A shared hold sits on a carrier that is not a structure (plan `2026-12-09-nydus-network`
    /// D-1).
    #[error("only a structure carrier may open on a shared hold")]
    HoldOnUnit,
    /// A shared hold sits on a carrier with a garrison (D-1).
    #[error("a shared hold's carrier has no garrison")]
    GarrisonOnHold,
    /// A hold slug is blank or has a character outside `[a-z0-9_]` (D-1).
    #[error("hold must be a non-empty slug of [a-z0-9_]")]
    InvalidHoldName,
    /// A hold slug is not in the catalog's hold table (D-1).
    #[error("hold names a hold the catalog did not collect")]
    UnknownHold,
    /// The catalog names more holds than a hold id can number (D-1).
    #[error("too many shared holds")]
    TooManyHolds,
    /// `initial_unload_delay_ticks` is set on a carrier that is not a structure (plan
    /// `2026-12-09-nydus-network` D-4).
    #[error("only a structure carrier may have an initial unload delay")]
    DelayOnUnit,
}

/// Two carriers of one shared hold that disagree on a field of its admission (plan
/// `2026-12-09-nydus-network` D-1), carried boxed by [`CatalogError::HoldSpecMismatch`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("'{definition}' transport: hold '{hold}' has {field} unlike '{first}'")]
pub struct HoldMismatch {
    /// The slug of the row that disagrees.
    pub definition: String,
    /// The slug of the hold's first row, in catalog order.
    pub first: String,
    /// The hold's slug.
    pub hold: String,
    /// The field they disagree on.
    pub field: HoldField,
}

/// The admission field of a shared hold on which two of its carriers disagree (plan
/// `2026-12-09-nydus-network` D-1), carried by [`CatalogError::HoldSpecMismatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum HoldField {
    /// `cargo_space`.
    #[error("cargo_space")]
    CargoSpace,
    /// `max_cargo_count`.
    #[error("max_cargo_count")]
    MaxCargoCount,
    /// `max_cargo_size`.
    #[error("max_cargo_size")]
    MaxCargoSize,
    /// `cargo_death`.
    #[error("cargo_death")]
    CargoDeath,
    /// `passenger_types`.
    #[error("passenger_types")]
    PassengerTypes,
    /// `passenger_factions`.
    #[error("passenger_factions")]
    PassengerFactions,
    /// `passenger_attributes`.
    #[error("passenger_attributes")]
    PassengerAttributes,
}

impl UnitCatalog {
    /// Checks every archetype's transport spec (see the module docs).
    ///
    /// # Errors
    /// [`CatalogError::InvalidTransport`] naming the first row, in catalog order, whose spec
    /// breaks a rule.
    /// [`CatalogError::HoldSpecMismatch`] naming the first row, in catalog order, whose spec
    /// disagrees with the first spec of its hold.
    pub(super) fn validate_transports(&self) -> SimResult<()> {
        // The first carrier of each hold, whose spec every later one must match.
        let mut first_of_hold: BTreeMap<HoldId, (&UnitArchetype, &TransportSpec)> = BTreeMap::new();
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
            let Some(hold) = spec.hold else {
                continue;
            };
            let (first, first_spec) = *first_of_hold.entry(hold).or_insert((archetype, spec));
            if let Some(field) = hold_mismatch(first_spec, spec) {
                return Err(CatalogError::HoldSpecMismatch(Box::new(HoldMismatch {
                    definition: archetype.slug.clone(),
                    first: first.slug.clone(),
                    hold: self
                        .holds()
                        .get(usize::from(hold.0))
                        .cloned()
                        .unwrap_or_else(|| hold.to_string()),
                    field,
                }))
                .into());
            }
        }
        Ok(())
    }
}

/// The first admission field of a shared hold on which `a` and `b` disagree, in [`HoldField`]
/// order; `None` when they agree (plan `2026-12-09-nydus-network` D-1).
fn hold_mismatch(a: &TransportSpec, b: &TransportSpec) -> Option<HoldField> {
    let fields = [
        (a.cargo_space == b.cargo_space, HoldField::CargoSpace),
        (
            a.max_cargo_count == b.max_cargo_count,
            HoldField::MaxCargoCount,
        ),
        (
            a.max_cargo_size == b.max_cargo_size,
            HoldField::MaxCargoSize,
        ),
        (a.cargo_death == b.cargo_death, HoldField::CargoDeath),
        (
            a.passenger_types == b.passenger_types,
            HoldField::PassengerTypes,
        ),
        (
            a.passenger_factions == b.passenger_factions,
            HoldField::PassengerFactions,
        ),
        (
            a.passenger_attributes == b.passenger_attributes,
            HoldField::PassengerAttributes,
        ),
    ];
    fields
        .into_iter()
        .find(|(agree, _)| !agree)
        .map(|(_, field)| field)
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
        (
            spec.hold.is_none() || structure,
            TransportRefusal::HoldOnUnit,
        ),
        (
            spec.hold.is_none() || spec.garrison.is_none(),
            TransportRefusal::GarrisonOnHold,
        ),
        (
            spec.initial_unload_delay_ticks == 0 || structure,
            TransportRefusal::DelayOnUnit,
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

    /// Plan `2026-12-09-nydus-network` D-4: an initial unload delay on a mobile carrier is
    /// refused `DelayOnUnit`; on a structure carrier it loads.
    #[test]
    fn only_a_structure_carrier_has_an_initial_unload_delay() -> TestResult {
        let mut units = crate::test_support::shipped_catalogs().units;
        let find = |units: &UnitCatalog, structure: bool| {
            units
                .archetypes()
                .find(|a| {
                    a.capabilities.transport.is_some()
                        && matches!(a.shape, ShapeKind::BuildingDome { .. }) == structure
                })
                .map(|a| a.unit_type_id)
                .ok_or("the shipped catalog has a carrier of each kind")
        };
        let (mobile, structure) = (find(&units, false)?, find(&units, true)?);
        for (id, expected) in [(structure, "loaded"), (mobile, "DelayOnUnit")] {
            let saved = units.get(id)?.clone();
            units
                .get_mut(id)?
                .capabilities
                .transport
                .as_mut()
                .ok_or("a spec")?
                .initial_unload_delay_ticks = 9;
            assert_eq!(refused(&units), expected);
            *units.get_mut(id)? = saved;
        }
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
             targeted_unload: false, garrison: {garrison}, hold: None, load_period_ticks: 0, \
             initial_unload_delay_ticks: 0)"
        )
    }

    /// The refusal of converting `def`, or the outcome as text.
    fn converted(
        def: super::super::TransportSpecDef,
        ids: &BTreeMap<String, UnitTypeId>,
    ) -> String {
        let factions = crate::test_support::shipped_factions();
        match def.into_spec("hall", ids, &factions, None) {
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
        let mut ids = BTreeMap::new();
        ids.insert("known".to_owned(), UnitTypeId(7));
        let known: super::super::TransportSpecDef =
            ron::from_str(&row("known", &faction.slug, "None"))?;
        let spec = known.into_spec("hall", &ids, &factions, None)?;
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
        let mut ids = BTreeMap::new();
        ids.insert("known".to_owned(), UnitTypeId(7));
        let garrison = "Some((weapon_range_bonus: 1.0, melee_weapons_fire: false, \
                        redirect_attack: true, redirect_stop: true, redirect_stim: true))";
        let def: super::super::TransportSpecDef =
            ron::from_str(&row("known", &faction.slug, garrison))?;
        let spec = def.into_spec("hall", &ids, &factions, None)?;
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

    /// The shipped carriers of a shared hold, in catalog order, and the hold.
    fn hold_carriers(
        units: &UnitCatalog,
    ) -> Result<(HoldId, Vec<UnitTypeId>), Box<dyn std::error::Error>> {
        let carriers: Vec<_> = units
            .archetypes()
            .filter_map(|a| Some((a.capabilities.transport.as_ref()?.hold?, a.unit_type_id)))
            .collect();
        let hold = carriers.first().ok_or("the shipped catalog has a hold")?.0;
        Ok((hold, carriers.into_iter().map(|(_, id)| id).collect()))
    }

    /// The hold spec of `id`, for editing.
    fn hold_spec(
        units: &mut UnitCatalog,
        id: UnitTypeId,
    ) -> Result<&mut TransportSpec, Box<dyn std::error::Error>> {
        Ok(units
            .get_mut(id)?
            .capabilities
            .transport
            .as_mut()
            .ok_or("a spec")?)
    }

    /// Plan `2026-12-09-nydus-network` P-18: two carriers of one hold that disagree on any field
    /// of the hold's admission are refused `HoldSpecMismatch` naming the field, the row and the
    /// hold; the periods and reach are an exit's own and may differ.
    #[test]
    fn the_carriers_of_one_hold_agree_on_its_admission() -> TestResult {
        type Edit = fn(&mut TransportSpec);
        let mut units = crate::test_support::shipped_catalogs().units;
        let (hold, carriers) = hold_carriers(&units)?;
        assert!(
            carriers.len() >= 2,
            "the Network and the Worm share the hold"
        );
        let second = carriers[1];
        let cases: [(Edit, HoldField); 7] = [
            (|s| s.cargo_space -= 1, HoldField::CargoSpace),
            (|s| s.max_cargo_count -= 1, HoldField::MaxCargoCount),
            (|s| s.max_cargo_size -= 1, HoldField::MaxCargoSize),
            (|s| s.cargo_death = !s.cargo_death, HoldField::CargoDeath),
            (
                |s| s.passenger_types = std::sync::Arc::from([UnitTypeId(1)]),
                HoldField::PassengerTypes,
            ),
            (
                |s| s.passenger_factions = std::sync::Arc::from([sim_types::FactionId(0)]),
                HoldField::PassengerFactions,
            ),
            (
                |s| s.passenger_attributes = sim_types::AttributeFlags::BIOLOGICAL,
                HoldField::PassengerAttributes,
            ),
        ];
        for (edit, expected) in cases {
            let saved = units.get(second)?.clone();
            edit(hold_spec(&mut units, second)?);
            match units.validate_transports() {
                Err(SimCoreError::SpellCatalog(CatalogError::HoldSpecMismatch(mismatch))) => {
                    assert_eq!(mismatch.field, expected);
                    assert_eq!(mismatch.definition, saved.slug);
                    assert_eq!(Some(&mismatch.hold), units.holds().get(usize::from(hold.0)));
                }
                other => return Err(format!("{expected:?}: {other:?}").into()),
            }
            *units.get_mut(second)? = saved;
        }
        let spec = hold_spec(&mut units, second)?;
        spec.load_period_ticks += 1;
        spec.initial_unload_delay_ticks += 1;
        spec.unload_period_ticks += 1;
        spec.max_unload_range = SimScalar::from_num(2);
        assert_eq!(refused(&units), "loaded", "an exit's own fields may differ");
        Ok(())
    }

    /// Plan P-18: a hold on a unit (edited in memory), a hold with a garrison and a unit row
    /// naming a hold are refused with their typed refusals.
    #[test]
    fn a_hold_needs_a_structure_without_a_garrison() -> TestResult {
        let mut units = crate::test_support::shipped_catalogs().units;
        let (_, carriers) = hold_carriers(&units)?;
        let spec = units
            .get(carriers[0])?
            .capabilities
            .transport
            .clone()
            .ok_or("a spec")?;
        let mobile = units
            .archetypes()
            .find(|a| {
                a.capabilities.transport.is_some()
                    && !matches!(a.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("a mobile carrier")?
            .unit_type_id;
        let saved = units.get(mobile)?.clone();
        units.get_mut(mobile)?.capabilities.transport = Some(spec);
        assert_eq!(refused(&units), "HoldOnUnit");
        *units.get_mut(mobile)? = saved;
        hold_spec(&mut units, carriers[0])?.garrison = Some(sim_types::GarrisonSpec {
            weapon_range_bonus: SimScalar::ZERO,
            melee_weapons_fire: true,
            redirect_attack: false,
            redirect_stop: false,
            redirect_stim: false,
        });
        assert_eq!(refused(&units), "GarrisonOnHold");
        let factions = crate::test_support::shipped_factions();
        let faction = factions.factions().next().ok_or("a faction")?;
        let text = row("known", &faction.slug, "None").replace("hold: None", "hold: Some(\"h\")");
        let def: super::super::TransportSpecDef = ron::from_str(&text)?;
        let mut ids = BTreeMap::new();
        ids.insert("known".to_owned(), UnitTypeId(7));
        assert_eq!(converted(def.clone(), &ids), "hall: HoldOnUnit");
        let table = super::super::HoldTable::default();
        assert!(
            matches!(
                def.into_spec("hall", &ids, &factions, Some(&table)),
                Err(SimCoreError::SpellCatalog(CatalogError::InvalidTransport {
                    refusal: TransportRefusal::UnknownHold,
                    ..
                }))
            ),
            "a slug outside the table"
        );
        Ok(())
    }

    /// Plan P-18: a `ModifyTransport` on a hold carrier is refused `ModifyTransportOnHold`.
    #[test]
    fn a_transport_delta_may_not_target_a_hold() -> TestResult {
        let units = crate::test_support::shipped_catalogs().units;
        let (_, carriers) = hold_carriers(&units)?;
        let target = units.get(carriers[0])?.slug.clone();
        let effect = sim_types::UpgradeEffect::ModifyTransport {
            target_slug: target.clone(),
            cargo_space_delta: 1,
            max_cargo_count_delta: 1,
        };
        assert!(
            matches!(
                units.validate_transport_delta("u", &effect),
                Err(SimCoreError::SpellCatalog(CatalogError::ModifyTransportOnHold {
                    ref upgrade,
                    target: ref named,
                })) if upgrade == "u" && *named == target
            ),
            "refused"
        );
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
