//! The clean-room `unreach` family against its WP-C5 bars (plan `2026-12-20-cleanroom-movement`
//! §8.3, §9.1, Amendment 6 (a), Amendment 10; split from `cleanroom_family_tests.rs` by
//! Amendment 14).
//!
//! # Responsibility
//! Plays the development cases of `unreach` (an attacker whose target cannot be reached into
//! range) and asserts: every case complete, no reversal, and no travel once the unit has come
//! to rest at the nearest reachable point (`driftAfterRest` 0).
//!
//! # Invariants
//! - Development set only (`support/cleanroom_family.rs`); no test or held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn the_unreachable_family_meets_its_bars() -> TestResult {
    let (results, f) = play_family("unreach")?;
    assert_eq!(f.incomplete, 0, "{:?}", f.notes);
    assert_eq!(f.rev, 0, "reversals");
    for r in &results {
        assert_eq!(r.check("driftAfterRest"), Some(0.0), "{}", r.line());
    }
    Ok(())
}
