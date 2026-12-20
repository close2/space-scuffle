//! The clean-room `choke` family against its WP-C5 bars (plan `2026-12-20-cleanroom-movement`
//! §8.3, §9.1, Amendment 6 (a), Amendment 10; split from `cleanroom_family_tests.rs` by
//! Amendment 14).
//!
//! # Responsibility
//! Plays the development cases of `choke` (groups through a gap) and asserts: every case
//! complete, reversals at most 1.0 per thousand unit-ticks and at most 5 for the worst unit,
//! the largest friendly overlap at most 0.45, and each case's flow at least 0.85 of the
//! prototype's (evidence §P-R dev).
//!
//! # Invariants
//! - Development set only (`support/cleanroom_family.rs`); no test or held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The prototype's choke flow per development case (evidence §P-R dev: `flow=18.4,11.31,20.42`).
const PROTOTYPE_DEV_FLOWS: [f64; 3] = [18.4, 11.31, 20.42];

#[test]
fn the_choke_family_meets_its_bars() -> TestResult {
    let (_, f) = play_family("choke")?;
    assert_eq!(f.incomplete, 0, "{:?}", f.notes);
    assert!(f.rev_per_1k() <= 1.0, "rev/1k {}", f.rev_per_1k());
    assert!(
        f.rev_max <= 5 && f.max_ov <= 0.45,
        "worst {} maxOv {}",
        f.rev_max,
        f.max_ov
    );
    assert_eq!(f.flows.len(), PROTOTYPE_DEV_FLOWS.len());
    for (flow, reference) in f.flows.iter().zip(PROTOTYPE_DEV_FLOWS) {
        assert!(*flow >= 0.85 * reference, "flow {flow} against {reference}");
    }
    Ok(())
}
