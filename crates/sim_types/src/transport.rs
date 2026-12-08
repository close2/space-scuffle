//! Transport capability spec: what a carrier authors about loading and unloading passengers
//! (plan `2026-12-07-transport-unload-cadence` D-1).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 gives a transport a `CAbilTransport` ability whose fields say how many
//! passengers it holds (`TotalCargoSpace`, `MaxCargoCount`, `MaxCargoSize`), from how far a
//! passenger boards (`Range`), how far from the transport an unload acts and sets passengers down
//! (`MaxUnloadRange`), and how long the transport waits between two passengers it sets down
//! (`UnloadPeriod`). This module names those fields as plain capability data on the carrier's
//! archetype ([`TransportSpec`]), keyed by nothing but that archetype (charter §3.3).
//!
//! # How it fits
//! `sim_core`'s catalog reads `transport` from a row of `units.ron`, converts the authored
//! distances to [`SimScalar`] and validates the spec. The simulation's load and unload orders
//! (`sim_core::transport`) read it: admission and boarding read the counts and the load range,
//! the unload reads the reach and the period. Nothing here is hashed: archetypes are catalog data.
//!
//! # Invariants
//! A loaded spec has at least one slot, a count of at least one, a size limit of at least one
//! and at most the slots, a load range of at least zero, a positive unload reach and a period of
//! at least one tick.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// A carrier's transport ability (`StarCraft` II 5.0.14 `CAbilTransport`; plan
/// `2026-12-07-transport-unload-cadence` D-1). Distances are world units, periods ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// rounded half up).
    pub unload_period_ticks: u16,
}
