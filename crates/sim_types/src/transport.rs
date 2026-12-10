//! Transport capability spec: what a carrier authors about loading and unloading passengers
//! (plan `2026-12-07-transport-unload-cadence` D-1).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 gives a transport a `CAbilTransport` ability whose fields say how many
//! passengers it holds (`TotalCargoSpace`, `MaxCargoCount`, `MaxCargoSize`), from how far a
//! passenger boards (`Range`), how far from the transport an unload acts and sets passengers down
//! (`MaxUnloadRange`), and how long the transport waits between two passengers it sets down
//! (`UnloadPeriod`), whether passengers die with it (`CargoDeath`), whether a right click boards
//! (`AllowSmartCmd`), how far its Load All searches (`SearchRadius`), which unit types may board
//! (a `CValidatorUnitType` load validator) and which unload its card shows (plan
//! `2026-12-07-transport-unload-cadence` Amendment 1, D-A4). The Bunker's `BunkerTransport` adds
//! a load rule by race and attribute and a garrison: its passengers fire out of it with a range
//! bonus and take its Attack, Stop and Stim orders ([`GarrisonSpec`]; plan
//! `2026-12-09-bunker-garrison` D-1). The Nydus Network's and Worm's abilities add a shared hold
//! (`PlayerHold`), a period between two boardings (`LoadPeriod`) and a delay before an unload's
//! first drop (`InitialUnloadDelay`; plan `2026-12-09-nydus-network` D-1). This module names those
//! fields as plain capability data on the carrier's archetype ([`TransportSpec`]), keyed by
//! nothing but that archetype (charter §3.3).
//!
//! # How it fits
//! `sim_core`'s catalog reads `transport` from a row of `units.ron` or `structures.ron`, converts
//! the authored distances to [`SimScalar`], resolves the passenger slugs and validates the spec. The simulation's load and unload orders
//! (`sim_core::transport`) read it: admission and boarding read the counts and the load range,
//! the unload reads the reach and the period. Nothing here is hashed: archetypes are catalog data.
//!
//! # Invariants
//! A loaded spec has at least one slot, a count of at least one, a size limit of at least one
//! and at most the slots, a load range of at least zero, a positive unload reach, a positive Load
//! All radius when it has one, passenger types that name archetypes of the catalog and passenger
//! factions that name factions of the catalog. A garrison sits only on a structure carrier and
//! its range bonus is not negative. A period of 0 sets every passenger with ground down in one
//! tick (Amendment 1, D-A8). A hold sits only on a structure carrier without a garrison, and
//! every spec naming one hold agrees on the hold's admission fields (plan
//! `2026-12-09-nydus-network` D-1).

use crate::math::SimScalar;
use crate::{AttributeFlags, FactionId, HoldId, UnitTypeId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A carrier's transport ability (`StarCraft` II 5.0.14 `CAbilTransport`; plan
/// `2026-12-07-transport-unload-cadence` D-1). Distances are world units, periods ticks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportSpec {
    /// Slots for passengers (`TotalCargoSpace`). A passenger fills its archetype's
    /// `cargo_size` (plan `2026-12-09-bunker-garrison` D-2).
    pub cargo_space: u32,
    /// Most passengers aboard at once (`MaxCargoCount`).
    pub max_cargo_count: u32,
    /// Largest passenger, in slots (`MaxCargoSize`); a larger one cannot board.
    pub max_cargo_size: u32,
    /// Gap between the passenger's and the carrier's edges at which a passenger boards
    /// (`Range`), world units.
    pub load_range: SimScalar,
    /// Reach of an unload, world units: an `UnloadAt` acts while the target point is within this
    /// distance of the carrier's edge, and a passenger lands at most this far from the carrier's
    /// centre (`MaxUnloadRange`).
    pub max_unload_range: SimScalar,
    /// Ticks from one passenger set down to the next (`UnloadPeriod`, Normal seconds × 25 / 1.4,
    /// rounded half up); 0 sets every passenger with ground down in one tick.
    pub unload_period_ticks: u16,
    /// Whether passengers die with the carrier (`CargoDeath`); otherwise they are set down when
    /// it dies.
    pub cargo_death: bool,
    /// Whether a right click boards (`AllowSmartCmd` and `AllowPassengerSmartCmd`; both are set
    /// or cleared together by every 5.0.14 transport). A client rule: the simulation admits an
    /// explicit `Load` either way.
    pub smart_load: bool,
    /// Radius of Load All's search (`SearchRadius`), world units, the gap between the carrier's
    /// and the passenger's edges; `None` when the carrier has no Load All.
    pub load_all_radius: Option<SimScalar>,
    /// The only archetypes that may board (a `CValidatorUnitType` load validator); empty means
    /// any.
    // PERFORMANCE RATIONALE:
    // Why: The simulation reads a carrier's effective spec by value every tick it loads or
    //      unloads, and the client every frame; a `Vec` would allocate on each copy.
    // What: A shared, immutable slice, whose clone only counts a reference.
    // Trade-off: The spec is `Clone` rather than `Copy`, and the list cannot be edited in place
    //            (a test replaces it whole).
    pub passenger_types: Arc<[UnitTypeId]>,
    /// Factions whose units may board (a `CValidatorUnitCompareField Race` load validator, the
    /// Bunker's `RequiresTerran`); empty means any (plan `2026-12-09-bunker-garrison` D-1).
    // PERFORMANCE RATIONALE:
    // Why: As for `passenger_types`: the spec is copied by value on every read.
    // What: A shared, immutable slice, whose clone only counts a reference.
    // Trade-off: As for `passenger_types`.
    pub passenger_factions: Arc<[FactionId]>,
    /// Attributes every passenger must have (the ability's `TargetFilters` required set); empty
    /// means none required (plan `2026-12-09-bunker-garrison` D-1).
    pub passenger_attributes: AttributeFlags,
    /// Whether the card's unload button is the targeted Unload All At (`UnloadAt` shown) rather
    /// than an untargeted Unload All (`UnloadAll` shown).
    pub targeted_unload: bool,
    /// What passengers do aboard beyond riding; `None` for a carrier that only carries (plan
    /// `2026-12-09-bunker-garrison` D-1).
    pub garrison: Option<GarrisonSpec>,
    /// The shared hold this carrier opens on (5.0.14 `Flags PlayerHold`, keyed by the ability set
    /// its transport ability belongs to); `None` for a carrier with a hold of its own. Every
    /// carrier of one owner whose spec names the same hold shares one cargo (plan
    /// `2026-12-09-nydus-network` D-2).
    pub hold: Option<HoldId>,
    /// Ticks from one passenger boarding this carrier to the next (`LoadPeriod`, Normal seconds ×
    /// 25 / 1.4, rounded half up); 0 boards every passenger at the door at once.
    pub load_period_ticks: u16,
    /// Ticks from the start of an unload to its first drop (`InitialUnloadDelay`, Normal seconds
    /// × 25 / 1.4, rounded half up); 0 for none.
    pub initial_unload_delay_ticks: u16,
}

impl TransportSpec {
    /// Whether a unit of archetype `kind`, faction `faction` and attributes `attributes` may
    /// board: the passenger list is empty or names `kind`, the faction list is empty or names
    /// `faction`, and `attributes` holds every required attribute (plan
    /// `2026-12-09-bunker-garrison` D-1). The one admission predicate: boarding, the door, Load
    /// All, the morph check and the client's right click all call it, so no caller names a unit.
    #[must_use]
    pub fn admits(&self, kind: UnitTypeId, faction: FactionId, attributes: AttributeFlags) -> bool {
        (self.passenger_types.is_empty() || self.passenger_types.contains(&kind))
            && (self.passenger_factions.is_empty() || self.passenger_factions.contains(&faction))
            && attributes.contains(self.passenger_attributes)
    }
}

/// What a carrier's passengers do aboard it beyond riding (`StarCraft` II 5.0.14
/// `LoadCargoBehavior BunkerWeaponRangeBonus` and the Bunker's redirect abilities; plan
/// `2026-12-09-bunker-garrison` D-1). Distances are world units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent 5.0.14 facts of one garrison (melee disabled, three redirects), authored in data"
)]
pub struct GarrisonSpec {
    /// Added to every weapon's range of a passenger aboard (`Modification WeaponRange`), world
    /// units.
    pub weapon_range_bonus: SimScalar,
    /// Whether a passenger's melee weapons fire from inside (`WeaponDisableArray`; the Bunker
    /// disables its one melee passenger weapon).
    pub melee_weapons_fire: bool,
    /// Whether an attack order on the carrier passes to its passengers (`AttackRedirect`).
    pub redirect_attack: bool,
    /// Whether a stop order on the carrier passes to its passengers (`StopRedirect`).
    pub redirect_stop: bool,
    /// Whether a stim order on the carrier passes to its passengers (`StimpackRedirect`).
    pub redirect_stim: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A spec with the given lists and required attributes, otherwise plain.
    fn spec(
        types: &[UnitTypeId],
        factions: &[FactionId],
        attributes: AttributeFlags,
    ) -> TransportSpec {
        TransportSpec {
            cargo_space: 4,
            max_cargo_count: 4,
            max_cargo_size: 2,
            load_range: SimScalar::ZERO,
            max_unload_range: SimScalar::from_num(3),
            unload_period_ticks: 0,
            cargo_death: false,
            smart_load: true,
            load_all_radius: None,
            passenger_types: Arc::from(types),
            passenger_factions: Arc::from(factions),
            passenger_attributes: attributes,
            targeted_unload: false,
            garrison: None,
            hold: None,
            load_period_ticks: 0,
            initial_unload_delay_ticks: 0,
        }
    }

    /// Plan `2026-12-09-bunker-garrison` D-1: empty lists and no required attribute admit
    /// anything; each list and the attribute set refuses on its own.
    #[test]
    fn admits_checks_type_faction_and_attributes() {
        let (marine, ghost) = (UnitTypeId(1), UnitTypeId(2));
        let (own, other) = (FactionId(0), FactionId(1));
        let bio = AttributeFlags::BIOLOGICAL | AttributeFlags::LIGHT;
        let open = spec(&[], &[], AttributeFlags::empty());
        assert!(open.admits(marine, other, AttributeFlags::MECHANICAL));
        let bunker = spec(&[], &[own], AttributeFlags::BIOLOGICAL);
        assert!(bunker.admits(marine, own, bio));
        assert!(!bunker.admits(marine, other, bio), "another faction");
        assert!(
            !bunker.admits(marine, own, AttributeFlags::MECHANICAL),
            "not biological"
        );
        let listed = spec(&[ghost], &[], AttributeFlags::empty());
        assert!(listed.admits(ghost, own, bio));
        assert!(!listed.admits(marine, own, bio), "not listed");
    }
}
