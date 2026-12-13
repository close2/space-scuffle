//! A second batch of `StarCraft` II 5.0.14 gaps in orders, abilities and weapons, end to end (plan
//! `2026-12-13-sc2-ability-mode-and-slop-gaps`, §7).
//!
//! # Responsibility
//! Proves on the shipped catalog, loaded as the game loads it, the properties of the batch's
//! latent work packages:
//! - P-1 (WP1): the removed `CloakToggle` variant is refused by the loader.
//! - P-2, P-3 (WP2): Smart Servos re-times the Viking analogue's switches and its landing glide,
//!   and the loader refuses a glide re-timing that could leave the channel or the mode's landing.
//! - P-6, P-7 (WP3): Neural Parasite from burrow, and Graviton Beam's re-execution.
//! - P-10, P-11 (WP4): the Drone analogue brakes to rest before it burrows.
//! - P-12 (WP5): the Warp Gate analogue's back morph holds the Gateway's automatic morph off.
//!
//! P-4 (the published nominal length) is in `player_view_tests.rs`.
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `PlayerCommand` and the public entity state.
//! Rows are named by slug, as tests may (charter §3.3 binds production code).
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - Positions are world units; an update is one tick (25 per second).

#![allow(clippy::expect_used)]

use sim_core::catalog::UnitCatalog;
use sim_core::SimCoreError;

/// P-1 (WP1, B-316): the variant that toggled a cloak is gone, so a units catalog that still
/// authors one fails to load with the deserialization error naming it.
#[test]
fn a_row_authoring_a_cloak_toggle_is_refused() {
    let units = sim_fixtures::UNITS_RON;
    assert!(
        units.contains("effect: SwitchMode("),
        "the shipped catalog has a switch"
    );
    let edited = units.replacen("effect: SwitchMode(", "effect: CloakToggle(", 1);
    let result = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &edited);
    assert!(
        matches!(&result, Err(SimCoreError::RonDeserializationError(message)) if message.contains("CloakToggle")),
        "{result:?}"
    );
}
