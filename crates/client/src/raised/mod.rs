//! Client presentation support for archetypes drawn raised above the ground on a mist pillar
//! (plan `2026-11-28-raised-bubble-mist-pillar`).
//!
//! # Responsibility
//! - [`looks`]: dense [`UnitTypeId`](sim_types::UnitTypeId)-indexed [`RaisedLooks`] table built
//!   once from the loaded catalog, holding `f32` presentation parameters and derived proxy bounds.
//! - [`ground`]: [`body_ground`], the 25-sample smooth-kernel terrain average over `glide_radius`.
//! - [`lift`]: [`lift_raised_records`] and [`lift_attack_snapshots`], the single per-snapshot pass
//!   that raises `world_pos[2]` while preserving `ground_z`.
//! - [`planes`]: [`StrikePlane`] and [`StrikePlanes`], classifying whether a strike against a
//!   raised target lands [`StrikePlane::Aloft`] on the bubble or [`StrikePlane::Foot`] on the
//!   pillar foot (plan D-7).
//! - [`ripple`]: [`FootRippleState`], [`ripple_age`] and [`lower_glass_hit_glow`], tracking the
//!   latest foot-hit ripple on the presented battle clock (plan D-12).
//! - [`pillar`]: [`MistPillarUniformGpu`], [`MistPillarMaterial`], [`MistPillarPlugin`],
//!   [`RaisedPillarState`], [`RaisedPillarChildren`], [`PillarPose`] and
//!   [`update_pillars_system`], owning the ray-marched column and ground-sheet proxies,
//!   critically damped lean filter, `9 × 9` terrain height grid, presence scaling and shell glow
//!   hook (plan D-6, D-8, D-9, D-10, D-12, D-14).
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
pub mod pillar;
pub mod planes;
pub mod ripple;

pub use ground::body_ground;
pub use lift::{lift_attack_snapshots, lift_raised_records, lift_record};
pub use looks::{sync_raised_looks, MuzzleLookF32, PillarLookF32, RaisedLook, RaisedLooks};
pub use pillar::{
    attach_pillar_children, column_axis_offset, sample_height_grid, sync_pillar_child,
    target_foot_lean, update_pillars_system, MistPillarColumnMarker, MistPillarMaterial,
    MistPillarPlugin, MistPillarSheetMarker, MistPillarUniformGpu, PillarPose,
    RaisedPillarChildren, RaisedPillarState, CLOAK_PILLAR_SHARE, COLUMN_DEPTH_BIAS,
    LEAN_SETTLE_HALF_LIFE,
};
pub use planes::{sync_strike_planes, StrikePlane, StrikePlanes};
pub use ripple::{lower_glass_hit_glow, ripple_age, FootRippleState, NO_RIPPLE_AGE};
