//! The clean-room movement families of WP-C5 and WP-C7: the rules that span families and the
//! intent layer's rows (plan `2026-12-20-cleanroom-movement` §8.3, §9, Amendment 6 (a),
//! Amendments 10, 14 and 15).
//!
//! # Responsibility
//! The parts of the family bars that span families: the intent layer's families (WP-C7:
//! surround, firing) against their rows of Amendment 6 (a), with the firm rules (no attacker
//! pushed out of range, no holder moved); the adversarial list completes as the prototype; a
//! scene plays identically twice. Each family WP-C5 owns has its own file
//! (`cleanroom_{blocked,choke,headon,unreach,fog}_tests.rs`, plan §8.3, Amendment 14). The
//! validation seeds are measured by the harness binary and recorded in the evidence file, not
//! here (a test may not tune on them).
//!
//! # How it fits
//! The scene builders, metrics and summaries are `sim_fixtures::harness::cleanroom`'s; the
//! prototype reference numbers are evidence `2026-12-20-cleanroom-movement` §P-R.
//!
//! # Invariants
//! - No test seed (9,700,001 and up) and no forbidden held-out seed is played.

#[path = "support/cleanroom_family.rs"]
mod cleanroom_family;

use cleanroom_family::play_family;
use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::cleanroom::run::{complete, FamilySummary, SceneResult};
use sim_fixtures::harness::cleanroom::run_set;
use sim_fixtures::harness::cleanroom::sets::{dev, tricky};
use sim_fixtures::harness::RunOptions;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The prototype's surround attackers and fill seconds summed over the development set
/// (evidence §P-R dev: `att` 58, fill 9.3).
const PROTOTYPE_DEV_SURROUND: (f64, f64) = (58.0, 9.3);

fn play(
    cases: &[sim_fixtures::harness::cleanroom::sets::Case],
) -> Result<Vec<SceneResult>, Box<dyn Error>> {
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    Ok(run_set(cases, 4, &options)?)
}

#[test]
fn the_intent_families_meet_the_wp_c7_bars() -> TestResult {
    // `play_family` asserts the firm rules (no attacker pushed out, no holder moved).
    let (_, surround) = play_family("surround")?;
    let (_, firing) = play_family("firing")?;
    assert!(surround.incomplete <= 1, "surround: {:?}", surround.notes);
    assert!(firing.incomplete <= 2, "firing: {:?}", firing.notes);
    surround_and_firing_bars(&surround, &firing);
    Ok(())
}

/// The surround and firing rows of Amendment 6 (a) on the development set (WP-C7).
fn surround_and_firing_bars(surround: &FamilySummary, firing: &FamilySummary) {
    let attackers: f64 = surround.attackers.iter().map(|&a| f64::from(a)).sum();
    let fill: f64 = surround.fills.iter().sum();
    let (prototype_attackers, prototype_fill) = PROTOTYPE_DEV_SURROUND;
    assert!(
        surround.rev_per_1k() <= 6.0,
        "surround rev/1k {}",
        surround.rev_per_1k()
    );
    assert!(
        attackers >= 0.95 * prototype_attackers,
        "surround attackers {attackers}"
    );
    assert!(fill <= 1.15 * prototype_fill, "surround fill {fill}");
    assert!(
        surround.enemy_ov <= 0.10 && surround.max_ov <= 0.50,
        "surround overlap {} / {}",
        surround.enemy_ov,
        surround.max_ov
    );
    assert!(
        firing.rev_per_1k() <= 1.2,
        "firing rev/1k {}",
        firing.rev_per_1k()
    );
}

#[test]
fn the_adversarial_list_completes_as_the_prototype() -> TestResult {
    let results = play(&tricky())?;
    // `run.js tricky` (evidence §P-R tricky): every case completes except `t_plug` (its six
    // units wait at the plugged gap until the end) and `t_chase` (report only, B-410).
    for r in &results {
        let expected = !matches!(r.name.as_str(), "t_plug" | "t_chase");
        assert_eq!(
            complete(r),
            expected,
            "{} {}: {}",
            r.name,
            r.params,
            r.line()
        );
        // `t_chase`'s targets flee: since WP-C7b a weapon wind-up holds its attacker through the
        // swing (B-421 item 3, the shipped rule), so a fleeing target leaves the band of an
        // engaged attacker, which the meter counts as pushed out (plan Amendment 19 (i)).
        // `t_chase_counts_only_targets_leaving_the_band` checks that no count is a push.
        if r.name != "t_chase" {
            assert_eq!(r.row.pushed_out, 0, "{}: attackers pushed out", r.name);
        }
    }
    let plug = results
        .iter()
        .find(|r| r.name == "t_plug")
        .ok_or("t_plug is in the list")?;
    assert_eq!(plug.text("waiting"), Some("6/6"), "{}", plug.line());
    assert_eq!(plug.check("travelAfter16s"), Some(0.0), "{}", plug.line());
    Ok(())
}

/// K-2 of plan Amendment 24 (WP-C8a's `t_chase` trace): in every arm (`off`, `catalog`, and
/// `catalog` with the terrain split), each tick `t_chase` counts as pushed out is traced. None
/// is a push (S-C6: an anchored attacker displaced out of its band). Every count of the merged
/// tree is an attacker whose own intent walked it out of its band to a new place while its
/// target stood (**B-435**, Amendment 24 (e)), so K-2 is not met; the counts are printed
/// (`--nocapture`) and bounded by the frozen build's, so a new class or more of them fails here.
#[test]
fn t_chase_counts_no_push() -> TestResult {
    let cases: Vec<_> = tricky()
        .into_iter()
        .filter(|(name, _)| *name == "t_chase")
        .collect();
    assert!(!cases.is_empty(), "t_chase is in the adversarial list");
    // The frozen build's walked-out counts per arm (Amendment 24 (e), B-435).
    for ((locomotion, split), walked_bound) in
        [((false, false), 9), ((true, false), 3), ((true, true), 3)]
    {
        let mut options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
        options.cleanroom_locomotion = locomotion;
        options.cleanroom_terrain_split = split;
        for r in run_set(&cases, 4, &options)? {
            let events = &r.row.pushed_out_events;
            assert_eq!(
                usize::try_from(r.row.pushed_out)?,
                events.len(),
                "every count is traced"
            );
            for e in events {
                println!(
                    "t_chase loco={locomotion} split={split}: tick {} unit {} distance {:.3} \
                     band {:.3} own step {:.3} target step {:.3} walked {}",
                    e.tick, e.unit, e.distance, e.band, e.own_step, e.target_step, e.walked
                );
                assert!(!e.is_push(), "a push at tick {} unit {}", e.tick, e.unit);
                assert!(
                    e.walked_out() || !e.own_step_left(),
                    "an unclassified count at tick {} unit {}",
                    e.tick,
                    e.unit
                );
            }
            let walked = events.iter().filter(|e| e.walked_out()).count();
            assert!(
                walked <= walked_bound,
                "B-435 walked out {walked} > {walked_bound}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_cleanroom_scene_plays_identically_twice() -> TestResult {
    let cases: Vec<_> = dev()
        .into_iter()
        .filter(|(name, _)| *name == "choke")
        .take(1)
        .collect();
    let first = play(&cases)?;
    let second = play(&cases)?;
    assert_eq!(first, second);
    Ok(())
}
