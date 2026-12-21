//! The clean-room ground movement pipeline (plan `2026-12-20-cleanroom-movement`, design
//! `docs/research/movement-cleanroom/DESIGN.md`).
//!
//! # Responsibility
//! Owns the five-layer `MovementPipeline::Cleanroom` (route fields, intent, steering, contact,
//! clamp) and its tick entry. Work package WP-C2 adds the skeleton the layers plug into:
//! - [`step`] and [`resolve_contact`], the two hooks the tick calls under `Cleanroom` in place
//!   of the other pipelines' movement and contact phases (plan §2.1);
//! - [`snapshot`]: the previous-tick snapshot layers 1–3 read (D-3);
//! - [`memory`]: the hashed per-unit state, `Entity::cleanroom` (checksum schema 98);
//! - [`layers`]: the layers as named stubs that are **errors** until built, so selecting the
//!   pipeline before WP-C5 reports a [`CleanroomError`] each tick and never falls back to
//!   another pipeline.
//!
//! Work package WP-C4 adds [`route`], layer 1: the per-player belief, component labels and
//! portal graph per radius class, the corridor-field cache keyed (player, belief version,
//! radius class, goal) and the budgeted route work. No tick calls it yet (the intent layer,
//! WP-C7, and the tick integration, WP-C5, come first); its tests drive it directly.
//!
//! Work package WP-C1 added its **pure** fixed-point kernels, which no tick calls yet:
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
pub mod layers;
pub mod memory;
mod place_count_table;
pub mod places;
pub mod route;
pub mod snapshot;

use crate::world::SimWorld;
use layers::CleanroomLayer;
use sim_types::EntityId;
use thiserror::Error;

/// A failure of the clean-room pipeline, reported as a movement diagnostic
/// (`MovementInvariant::Cleanroom`); the phase it ends moves no unit.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CleanroomError {
    /// The pipeline reached a layer that is not built yet (plan `2026-12-20-cleanroom-movement`
    /// §7); never answered by another pipeline.
    #[error(
        "clean-room layer {layer} is not built yet (plan 2026-12-20-cleanroom-movement \
         {work_package}); no unit moved this phase"
    )]
    LayerNotBuilt {
        /// The layer reached.
        layer: CleanroomLayer,
        /// The work package that builds it.
        work_package: &'static str,
    },
    /// `Cleanroom` is selected but the movement rules carry no `cleanroom` section. The rules'
    /// validation refuses that combination, so this means the rules were replaced unchecked.
    #[error("the Cleanroom pipeline is selected but the movement rules have no cleanroom section")]
    MissingRules,
    /// An entity references an archetype the catalog does not have.
    #[error("clean-room entity {0:?} references a missing archetype")]
    MissingArchetype(EntityId),
}

/// The movement hook under `Cleanroom` (plan §2.1 "Movement"): rebuilds the previous-tick
/// snapshot, then runs layers 2, 1 and 3 for every unit in id order and integrates.
///
/// # Errors
/// [`CleanroomError::MissingRules`] without clean-room rules, a snapshot error, or
/// [`CleanroomError::LayerNotBuilt`] at the first layer not built (every layer, before WP-C5).
pub(crate) fn step(world: &mut SimWorld) -> Result<(), CleanroomError> {
    if world.catalog.movement_rules().cleanroom().is_none() {
        return Err(CleanroomError::MissingRules);
    }
    let mut snapshot = std::mem::take(&mut world.movement.cleanroom_snapshot);
    let built = snapshot.rebuild(world);
    world.movement.cleanroom_snapshot = snapshot;
    built?;
    layers::run(CleanroomLayer::Intent)?;
    layers::run(CleanroomLayer::Route)?;
    layers::run(CleanroomLayer::Steer)
}

/// The contact hook under `Cleanroom` (plan §2.1 "Contact"): layers 4 and 5.
///
/// # Errors
/// [`CleanroomError::MissingRules`] without clean-room rules, or
/// [`CleanroomError::LayerNotBuilt`] at the first layer not built (every layer, before WP-C5).
pub(crate) fn resolve_contact(world: &SimWorld) -> Result<(), CleanroomError> {
    if world.catalog.movement_rules().cleanroom().is_none() {
        return Err(CleanroomError::MissingRules);
    }
    layers::run(CleanroomLayer::Contact)?;
    layers::run(CleanroomLayer::Clamp)
}
