//! The clean-room `blocked` family against its WP-C5 bars (plan `2026-12-20-cleanroom-movement`
//! §8.3, §9.1, Amendment 6 (a), Amendment 10; split from `cleanroom_family_tests.rs` by
//! Amendment 14).
//!
//! # Responsibility
//! Plays the development cases of `blocked` (one unit past a line of friends, walking, holding
//! or attacking) and asserts: every case complete, no reversal and no side flip, the worst detour
//! at most 1.20 of the straight distance and the friends displaced at most 0.05 world units.
//!
//! # Invariants
//! - Development set only (`support/cleanroom_family.rs`); no test or held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn the_blocked_family_meets_its_bars() -> TestResult {
    let (_, f) = play_family("blocked")?;
    assert_eq!(f.incomplete, 0, "{:?}", f.notes);
    assert_eq!((f.rev, f.flips), (0, 0), "reversals and side flips");
    assert!(f.worst_detour <= 1.20, "detour {}", f.worst_detour);
    assert!(
        f.friends_displaced <= 0.05,
        "displaced {}",
        f.friends_displaced
    );
    Ok(())
}
