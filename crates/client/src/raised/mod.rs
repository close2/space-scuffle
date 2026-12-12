//! Client presentation support for archetypes drawn raised above the ground on a mist pillar
//! (plan `2026-11-28-raised-bubble-mist-pillar`).
//!
//! # Responsibility
//! - [`looks`]: dense [`UnitTypeId`](sim_types::UnitTypeId)-indexed [`RaisedLooks`] table built
//!   once from the loaded catalog, holding `f32` presentation parameters and derived proxy bounds.
//! - [`cliff_glide`]: [`GlideWalkers`], [`CliffGlides`] and [`glide_walker_records`], the per-tick
//!   glide of a cliff walker's drawn height over a cliff edge (plan
//!   `2026-12-10-cliff-walkers-and-jumpers` D-9).
//! - [`ground`]: [`body_ground`], the 25-sample smooth-kernel terrain average over `glide_radius`.
//! - [`lift`]: [`lift_raised_records`] and [`lift_attack_snapshots`], the single per-snapshot pass
//!   that raises `world_pos[2]` while preserving `ground_z`.
//! - [`planes`]: [`StrikePlane`] and [`StrikePlanes`], classifying whether a strike against a
//!   raised target lands [`StrikePlane::Aloft`] on the bubble or [`StrikePlane::Foot`] on the
//!   pillar foot (plan D-7).
//! - [`ripple`]: [`FootRippleState`], [`ripple_age`] and [`lower_glass_hit_glow`], tracking the
//!   latest foot-hit ripple on the presented battle clock (plan D-12).
//! - [`status_lift`]: [`StatusLifts`], [`LiftTracks`] and [`lift_status_records`], the per-tick
//!   raise of a unit a status lifts off the ground, easing up and down (plan
//!   `2026-12-08-control-spells` D-11: Graviton Beam's lift).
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

pub mod cliff_glide;
pub mod ground;
pub mod lift;
pub mod looks;
pub mod planes;
pub mod ripple;
pub mod status_lift;

pub use cliff_glide::{glide_walker_records, CliffGlides, GlideWalkers, GLIDE_TIME_CONSTANT_TICKS};
pub use ground::body_ground;
pub use lift::{lift_attack_snapshots, lift_raised_records, lift_record};
pub use looks::{sync_raised_looks, MuzzleLookF32, PillarLookF32, RaisedLook, RaisedLooks};
pub use planes::{sync_strike_planes, StrikePlane, StrikePlanes};
pub use ripple::{lower_glass_hit_glow, ripple_age, FootRippleState, NO_RIPPLE_AGE};
pub use status_lift::{lift_status_records, LiftLook, LiftTracks, StatusLifts};
