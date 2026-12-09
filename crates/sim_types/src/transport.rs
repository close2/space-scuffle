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
//! `2026-12-07-transport-unload-cadence` Amendment 1, D-A4). This module names those fields as plain capability data on the carrier's
//! archetype ([`TransportSpec`]), keyed by nothing but that archetype (charter §3.3).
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
//! All radius when it has one, and passenger types that name archetypes of the catalog. A period
//! of 0 sets every passenger with ground down in one tick (Amendment 1, D-A8).

use crate::math::SimScalar;
use crate::UnitTypeId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A carrier's transport ability (`StarCraft` II 5.0.14 `CAbilTransport`; plan
/// `2026-12-07-transport-unload-cadence` D-1). Distances are world units, periods ticks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportSpec {
    /// Slots for passengers (`TotalCargoSpace`). A passenger fills its supply cost rounded up,
    /// and at least one slot.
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
    /// Whether the card's unload button is the targeted Unload All At (`UnloadAt` shown) rather
    /// than an untargeted Unload All (`UnloadAll` shown).
    pub targeted_unload: bool,
}

impl TransportSpec {
    /// Whether `kind` passes the carrier's passenger list: the list is empty, or names it.
    #[must_use]
    pub fn accepts(&self, kind: UnitTypeId) -> bool {
        self.passenger_types.is_empty() || self.passenger_types.contains(&kind)
    }
}
