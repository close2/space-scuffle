//! The clean-room `headon` family against its WP-C5 bars (plan `2026-12-20-cleanroom-movement`
//! §8.3, §9.1, Amendment 6 (a), Amendment 10; split from `cleanroom_family_tests.rs` by
//! Amendment 14).
//!
//! # Responsibility
//! Plays the development cases of `headon` (two groups crossing, straight and at an angle)
//! and asserts: every case complete, reversals at most 1.2 per thousand unit-ticks and at most
//! 8 for the worst unit.
//!
//! # Invariants
//! - Development set only (`support/cleanroom_family.rs`); no test or held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn the_head_on_family_meets_its_bars() -> TestResult {
    let (_, f) = play_family("headon")?;
    assert_eq!(f.incomplete, 0, "{:?}", f.notes);
    assert!(f.rev_per_1k() <= 1.2 && f.rev_max <= 8, "{f:?}");
    Ok(())
}
