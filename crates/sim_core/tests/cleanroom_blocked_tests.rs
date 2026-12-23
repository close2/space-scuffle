//! The clean-room `blocked` family against its WP-C5 bars (plan `2026-12-20-cleanroom-movement`
//! §8.3, §9.1, Amendment 6 (a), Amendment 10; split from `cleanroom_family_tests.rs` by
//! Amendment 14).
//!
//! # Responsibility
//! Plays the development cases of `blocked` (one unit past a line of friends, walking, holding
//! or attacking) and asserts: every case complete, no reversal and no side flip, the worst detour
//! at most 1.20 of the straight distance, the holding and attacking friends displaced at most 0.05
//! world units, and the idle ones, which step aside, at most [`IDLE_DISPLACED`].
//!
//! # Invariants
//! - Development set only (`support/cleanroom_family.rs`); no test or held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The most the idle posts of a case may walk, there and back, summed over its three to five posts,
/// world units.
const IDLE_DISPLACED: f64 = 4.5;

#[test]
fn the_blocked_family_meets_its_bars() -> TestResult {
    let (results, f) = play_family("blocked")?;
    assert_eq!(f.incomplete, 0, "{:?}", f.notes);
    assert_eq!((f.rev, f.flips), (0, 0), "reversals and side flips");
    assert!(f.worst_detour <= 1.20, "detour {}", f.worst_detour);
    for result in &results {
        // Idle posts step aside, unlike the prototype's; one that holds or attacks stays.
        let busy = result.params.contains("state");
        let bar = if busy { 0.05 } else { IDLE_DISPLACED };
        let moved = result.check("postsMoved").ok_or("postsMoved")?;
        println!("{}: posts moved {moved}", result.params);
        assert!(moved <= bar, "{}: displaced {moved}", result.params);
        assert_eq!(moved > 0.05, !busy, "{}: displaced {moved}", result.params);
    }
    Ok(())
}
