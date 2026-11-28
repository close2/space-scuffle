//! Client presentation support for archetypes drawn raised above the ground on a mist pillar
//! (plan `2026-11-28-raised-bubble-mist-pillar`).
//!
//! # Responsibility
//! - [`looks`]: dense [`UnitTypeId`](sim_types::UnitTypeId)-indexed [`RaisedLooks`] table built
//!   once from the loaded catalog, holding `f32` presentation parameters and derived proxy bounds.
//! - [`ground`]: [`body_ground`], the 25-sample smooth-kernel terrain average over `glide_radius`.
//! - [`lift`]: [`lift_raised_records`] and [`lift_attack_snapshots`], the single per-snapshot pass
//!   that raises `world_pos[2]` while preserving `ground_z`.
//!
//! # How it fits
//! Simulation crates (`sim_types`, `sim_map`, `sim_core`) never lift raised records or read
//! [`RaisedBody`](sim_core::catalog::RaisedBody) in systems; this module owns the client
//! presentation boundary so every height-aware consumer sees one lifted altitude per snapshot.
//!
//! # Invariants
//! - All raised behaviour is driven strictly by catalog data (`RaisedBody`), never by hardcoded
//!   unit slugs or IDs (charter §3.3, C5).
//! - Steady-state lookups and per-tick lifts perform zero heap allocations.

pub mod ground;
pub mod lift;
pub mod looks;

pub use ground::body_ground;
pub use lift::{lift_attack_snapshots, lift_raised_records, lift_record};
pub use looks::{sync_raised_looks, MuzzleLookF32, PillarLookF32, RaisedLook, RaisedLooks};
