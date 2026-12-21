//! The clean-room `fog` family against its WP-C5 bars (plan `2026-12-20-cleanroom-movement`
//! §8.3, §9.1, Amendment 6 (a), Amendment 10; split from `cleanroom_family_tests.rs` by
//! Amendment 14).
//!
//! # Responsibility
//! Plays the development cases of `fog` (a group whose route crosses a structure it learns by
//! sight, so its belief and route change on the way) and asserts: every case complete,
//! reversals at most 0.8 per thousand unit-ticks and at most 5 for the worst unit.
//!
//! # Invariants
//! - Development set only (`support/cleanroom_family.rs`); no test or held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn the_fog_family_meets_its_bars() -> TestResult {
    let (_, f) = play_family("fog")?;
    assert_eq!(f.incomplete, 0, "{:?}", f.notes);
    assert!(f.rev_per_1k() <= 0.8 && f.rev_max <= 5, "{f:?}");
    Ok(())
}
