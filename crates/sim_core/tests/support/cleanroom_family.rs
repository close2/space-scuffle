//! Shared play-and-summarise helpers of the clean-room family test files (plan
//! `2026-12-20-cleanroom-movement` §8.3: one integration file per family of §9.1).
//!
//! # Responsibility
//! [`play_family`] plays the development set's cases of one family (`run.js` `DEV`) under
//! `MovementPipeline::Cleanroom` through the movement harness and returns the scene results and
//! the family's summary, after asserting the firm rules every family keeps (no attacker pushed
//! out of range, no holder moved; Amendment 6 (a)). Each `cleanroom_<family>_tests.rs` then
//! asserts its own rows.
//!
//! # Invariants
//! - Development set only; validation seeds are measured by the harness binary and recorded in
//!   the evidence file, never here (a test may not tune on them).

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::cleanroom::run::{summary, FamilySummary, SceneResult};
use sim_fixtures::harness::cleanroom::run_set;
use sim_fixtures::harness::cleanroom::sets::dev;
use sim_fixtures::harness::RunOptions;
use std::error::Error;

/// The development set's results for `family` and the family's summary, with the firm rules
/// checked.
///
/// # Errors
/// A harness error, or a family with no development case.
pub fn play_family(family: &str) -> Result<(Vec<SceneResult>, FamilySummary), Box<dyn Error>> {
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let cases: Vec<_> = dev().into_iter().filter(|(n, _)| *n == family).collect();
    let results = run_set(&cases, 4, &options)?;
    let summary = summary(&results)
        .into_iter()
        .find(|f| f.family == family)
        .ok_or_else(|| format!("family {family} has no development case"))?;
    assert_eq!(
        summary.pushed_out, 0,
        "{family}: attackers pushed out of range"
    );
    assert!(summary.hold_moved == 0.0, "{family}: a holder moved");
    Ok((results, summary))
}
