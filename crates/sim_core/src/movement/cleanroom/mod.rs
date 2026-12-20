//! The clean-room ground movement pipeline (plan `2026-12-20-cleanroom-movement`, design
//! `docs/research/movement-cleanroom/DESIGN.md`).
//!
//! # Responsibility
//! Will own the five-layer `MovementPipeline::Cleanroom` (route fields, intent, steering,
//! contact, clamp). Work package WP-C1 adds only its **pure** fixed-point kernels, which no tick
//! calls yet, so no battle outcome, checksum or golden replay changes:
//! - [`fixed`]: division and shift rounding rules, Q32.32 products, the id-derived fallback
//!   direction;
//! - [`arcs`]: pseudo-angle, disc tangents, blocked arcs split at ±180°, the union connected to
//!   the desired direction, the truncated hit test;
//! - [`places`]: the melee place count from a checked-in table and place positions.
//!
//! The pure modules read no `SimWorld`, `Entity` or catalog (plan §2.3), so the `sim_motion`
//! split (plan §12.3) can move them by path.
//!
//! # Invariants
//! - No floats, no `HashMap`, no clock, no randomness.
//! - Every division states its rounding through [`fixed`]; no signed value is shifted
//!   (enforced by the unit test `cleanroom_sources_shift_no_signed_values`).

pub mod arcs;
pub mod fixed;
mod place_count_table;
pub mod places;
