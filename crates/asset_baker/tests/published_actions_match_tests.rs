//! The publishable-actions rule, held against every state a whole scripted match shows.
//!
//! # Responsibility
//! `published_actions_tests.rs` fights and casts every archetype on open ground; this file adds
//! what only a real match exercises, harvesting and construction. It plays the scripted
//! skirmish of `sim_core`'s `full_match_tests.rs` for both of that test's seeds and fails if
//! any snapshot shows an `(identity, state)` that [`publishable_actions`] leaves out, or if the
//! match never shows one of the states a player's media must cover.
//!
//! # How it fits
//! The rule moved from `sim_core` to this crate (plan `2026-12-19-gate-boundary-and-sim-split`
//! §6.3, WP-P1), and `sim_core` cannot depend on `asset_baker` (charter §5), so the check moved
//! here. The match driver is shared, not copied: it is `sim_core/tests/support/full_match.rs`,
//! included with `#[path]` by both test binaries.
//!
//! # Invariants
//! - The match is the same one `full_match_tests.rs` plays: same scenario, seeds and script.
//! - The check is containment: observed states are a subset of the rule's states.

#[path = "../../sim_core/tests/support/full_match.rs"]
mod full_match;

use asset_baker::publishable_actions;
use full_match::{play, Played, SCENARIO};
use sim_core::scenario::ScenarioManifest;
use sim_types::AnimState;
use std::collections::BTreeSet;
use std::error::Error;

/// Holds every published `(identity, state)` to [`publishable_actions`], and makes
/// sure the match showed every state a player's media must cover.
fn assert_published_within_the_rule(played: &Played) -> Result<(), Box<dyn Error>> {
    let catalog = &played.world.catalog;
    for &(unit_type, state) in &played.published {
        let archetype = catalog.get(unit_type)?;
        assert!(
            publishable_actions(catalog, archetype).contains(state),
            "{} published {state:?}, which the rule leaves out",
            archetype.slug
        );
    }
    let states: BTreeSet<AnimState> = played.published.iter().map(|&(_, state)| state).collect();
    for state in [
        AnimState::Constructing,
        AnimState::Idle,
        AnimState::Walk,
        AnimState::Attack,
        AnimState::Cast,
    ] {
        assert!(states.contains(&state), "the match never showed {state:?}");
    }
    Ok(())
}

#[test]
fn a_whole_match_publishes_only_what_the_rule_allows() -> Result<(), Box<dyn Error>> {
    let manifest = ScenarioManifest::from_ron_str(SCENARIO)?;
    // One match takes half a minute in a debug build, so the two seeds play in parallel.
    let played = std::thread::scope(|scope| {
        let runs: Vec<_> = [manifest.seed, 0xC0FF_EE00]
            .into_iter()
            .map(|seed| scope.spawn(move || play(seed)))
            .collect();
        runs.into_iter()
            .map(|run| run.join().map_err(|_| "match thread panicked".to_owned())?)
            .collect::<Result<Vec<_>, String>>()
    })?;
    for match_played in &played {
        assert_published_within_the_rule(match_played)?;
    }
    Ok(())
}
