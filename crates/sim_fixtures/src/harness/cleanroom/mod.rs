//! The clean-room movement scenes: the prototype's scenarios, played on the simulation.
//!
//! # Responsibility
//! Plan `2026-12-20-cleanroom-movement` WP-C0 ports the acceptance input of the clean-room design
//! (`docs/research/movement-cleanroom/DESIGN.md` §6, §7.1, §9) to the harness: the prototype's
//! generator ([`rng`]), its unit types as a test catalog fixture ([`types`]), its scenario
//! builders ([`scenes`], and the flyer and cliff scenes of [`movers`]) and scene sets
//! ([`sets`]), the world each scene is built into
//! ([`world`]) and the play that measures it ([`run`]) with the CR-§9 meter
//! ([`super::metrics::cleanroom`]). [`run_set`] plays a set and returns its scenes' results in
//! set order.
//!
//! # How it fits
//! Test support beside the older families ([`super::corpus`], [`super::answers`]): the movement
//! harness binary runs a set with `--cleanroom dev|tricky|big|held` under any pipeline, the
//! `Cleanroom` pipeline (built by WP-C2 to WP-C5) with `--pipeline cleanroom`. The prototype in
//! `tools/prototypes/movement/` stays the reference its numbers are compared with (evidence
//! `2026-12-20-cleanroom-movement`).
//!
//! # Invariants
//! - A scene's result is a function of `(builder, params, rules)`; results come back in set
//!   order whatever the number of worker threads.
//! - The seed tiers of plan §9.3 are guarded: the test seeds and the forbidden held-out ranges
//!   are refused ([`seed_allowed`]).

pub mod bigmap;
pub mod movers;
pub mod orders;
pub mod rng;
pub mod run;
pub mod scenes;
pub mod sets;
pub mod types;
pub mod world;

use super::{HarnessError, RunOptions};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The test tier of plan §9.3 (9,700,001 – 9,700,002, rotating upward): run once per frozen
/// build at WP-C8, never during development.
pub const TEST_SEEDS: std::ops::RangeInclusive<u64> = 9_700_001..=9_799_999;

/// Held-out seed ranges no clean-room run may draw (common rules: 500,001 – 500,016 and XD
/// 7,000,001 – 7,010,000).
pub const FORBIDDEN_SEEDS: [std::ops::RangeInclusive<u64>; 2] =
    [500_001..=500_016, 7_000_001..=7_010_000];

/// Whether a validation draw from `seed` may be run now.
#[must_use]
pub fn seed_allowed(seed: u64) -> bool {
    !TEST_SEEDS.contains(&seed) && FORBIDDEN_SEEDS.iter().all(|r| !r.contains(&seed))
}

/// Plays every case of `cases` under `options` on `jobs` threads; results in case order.
///
/// # Errors
/// The first [`HarnessError`] of any case (type fixture, scene or world).
pub fn run_set(
    cases: &[sets::Case],
    jobs: usize,
    options: &RunOptions,
) -> Result<Vec<run::SceneResult>, HarnessError> {
    let types = types::TypeTable::load()?;
    let scenes: Vec<scenes::Scene> = cases
        .iter()
        .map(|(name, params)| scenes::build(name, params, &types))
        .collect::<Result<_, _>>()?;
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Result<run::SceneResult, HarnessError>)>> =
        Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(scene) = scenes.get(index) else {
                    break;
                };
                let result = run::run_scene(scene, options);
                if let Ok(mut guard) = results.lock() {
                    guard.push((index, result));
                }
            });
        }
    });
    let mut results = results
        .into_inner()
        .map_err(|_| HarnessError::Io("a worker thread panicked".to_owned()))?;
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_and_forbidden_seeds_are_refused() {
        assert!(seed_allowed(sets::VALIDATION_SEED));
        assert!(seed_allowed(9_600_001));
        assert!(!seed_allowed(9_700_001));
        assert!(!seed_allowed(500_008));
        assert!(!seed_allowed(7_000_123));
    }
}
