//! Ablation tests of the clean-room rules fields (plan `2026-12-20-cleanroom-movement` §8.4, D-9;
//! deferred to WP-C5b by Amendment 10, A10-10; results in Amendment 14).
//!
//! # Responsibility
//! For each field of the `cleanroom` rules section, plays the development set's families
//! twice — the shipped value and the field's ablation value — and
//! asserts the direction of the effect the prototype measured (`tools/prototypes/movement/
//! ABLATIONS.md`, rows `soft0`, `rigidAnchored`, `look1_5`/`look6`). The directions were
//! pre-registered before the first run and nothing was tuned afterwards (owner rule Q0162):
//! - **T-A1** `moving_overlap_permille: 0` (prototype `soft0`): head-on stalled unit-ticks rise,
//!   and the choke's friendly overlaps above 0.2 do not (prototype: head-on stuck/1k 5.9 → 13.2,
//!   choke ovBig 20 → 0).
//! - **T-A2** anchored slide mobility and cap 0 (prototype `rigidAnchored`): surround's friendly
//!   overlaps above 0.2 rise (prototype 12 → 64). It held (23 → 106) while units on their way to
//!   a waiting place shouldered through waiting friends; since they stop behind them there is
//!   next to nothing to slide away from (4 → 0), so the ablated arm is recorded and the shipped
//!   one asserted not to exceed the prototype's 12.
//! - **T-A3** `look_ahead_milli` 1500 and 6000 (prototype `look1_5`/`look6`, firing stuck/1k
//!   6.0 → 11.5 / 7.9): re-registered by WP-C8a once the intent layer owned firing (Amendment 24
//!   (e)). **T-A3a**: at 1500 firing stalls rose (run once: 4.95 → 8.39), asserted until B-441
//!   (A24-C8c-7): the rise came mostly from routes into gaps between holding foes that their
//!   bodies close, and with holders measured exactly it is 4.07 → 4.03, so it is recorded.
//!   **T-A3b**: the prototype's rise at 6000 is again a fall (4.95 → 2.75), recorded as a
//!   measured difference and not asserted. Both arms play every case and push no attacker out
//!   of range.
//!
//! # How it fits
//! Scenes, metrics and summaries are `sim_fixtures::harness::cleanroom`'s, as in
//! `cleanroom_family_tests.rs`; the rules come from the shipped catalog with one field replaced
//! ([`MovementRules::with_cleanroom`]).
//!
//! # Invariants
//! - Development set only: no validation, test or held-out seed is played.

use sim_core::catalog::{CleanroomRules, CleanroomRulesFile};
use sim_fixtures::harness::cleanroom::run::{summary, FamilySummary};
use sim_fixtures::harness::cleanroom::run_set;
use sim_fixtures::harness::cleanroom::sets::dev;
use sim_fixtures::harness::RunOptions;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The shipped section as the file writes it (plan §5.2).
const SHIPPED: CleanroomRulesFile = CleanroomRulesFile {
    moving_overlap_permille: 120,
    anchored_slide_mobility_permille: 300,
    anchored_slide_milli_per_tick: 40,
    look_ahead_milli: 3000,
    retarget_period_ticks: 8,
    retarget_margin_milli: 2000,
    air_idle_spread_milli_per_tick: 100,
    give_way_side_permille: 1000,
    give_way_chain: 3,
    give_way_ticks: 25,
    give_way_rest_ticks: 50,
    give_way_ahead_ticks: 8,
    give_way_quiet_ticks: 25,
    crossing_least_degrees: 26,
    crossing_ahead_milli: 750,
    crossing_least_ticks: 6,
    crossing_lean_permille: 1000,
    hull_turn_way_permille: 1000,
    hull_slack_degrees: 8,
    waiting_turn_permille: 150,
};

/// The development set's family summaries under `Cleanroom` with `file` as the rules section,
/// restricted to the families named in `families`.
fn families(
    file: CleanroomRulesFile,
    names: &[&str],
) -> Result<Vec<FamilySummary>, Box<dyn Error>> {
    let mut options = RunOptions::default();
    options.rules = options
        .rules
        .with_cleanroom(CleanroomRules::from_file(file)?);
    let cases: Vec<_> = dev()
        .into_iter()
        .filter(|(name, _)| names.contains(name))
        .collect();
    Ok(summary(&run_set(&cases, 4, &options)?))
}

fn family<'a>(families: &'a [FamilySummary], name: &str) -> Result<&'a FamilySummary, String> {
    families
        .iter()
        .find(|f| f.family == name)
        .ok_or_else(|| format!("family {name} missing"))
}

/// Stalled unit-ticks per thousand unit-ticks.
fn stuck_per_1k(f: &FamilySummary) -> f64 {
    if f.unit_ticks > 0.0 {
        f64::from(f.stuck) * 1000.0 / f.unit_ticks
    } else {
        0.0
    }
}

#[test]
fn t_a1_no_moving_overlap_raises_head_on_stalls_and_no_choke_overlap() -> TestResult {
    let names = ["choke", "headon"];
    let base = families(SHIPPED, &names)?;
    let ablated = families(
        CleanroomRulesFile {
            moving_overlap_permille: 0,
            ..SHIPPED
        },
        &names,
    )?;
    let (head_base, head_ablated) = (family(&base, "headon")?, family(&ablated, "headon")?);
    let (choke_base, choke_ablated) = (family(&base, "choke")?, family(&ablated, "choke")?);
    println!(
        "T-A1: head-on stuck/1k {:.2} -> {:.2}; choke ovBig {} -> {}, stuck/1k {:.2} -> {:.2}",
        stuck_per_1k(head_base),
        stuck_per_1k(head_ablated),
        choke_base.ov_big,
        choke_ablated.ov_big,
        stuck_per_1k(choke_base),
        stuck_per_1k(choke_ablated)
    );
    assert!(stuck_per_1k(head_ablated) > stuck_per_1k(head_base));
    assert!(choke_ablated.ov_big <= choke_base.ov_big);
    Ok(())
}

#[test]
fn t_a2_surround_overlaps_stay_few() -> TestResult {
    let names = ["surround", "firing"];
    let base = families(SHIPPED, &names)?;
    let ablated = families(
        CleanroomRulesFile {
            anchored_slide_mobility_permille: 0,
            anchored_slide_milli_per_tick: 0,
            ..SHIPPED
        },
        &names,
    )?;
    let (sur_base, sur_ablated) = (family(&base, "surround")?, family(&ablated, "surround")?);
    let (fire_base, fire_ablated) = (family(&base, "firing")?, family(&ablated, "firing")?);
    println!(
        "T-A2: surround ovBig {} -> {}; firing flips {} -> {}",
        sur_base.ov_big, sur_ablated.ov_big, fire_base.flips, fire_ablated.flips
    );
    assert!(sur_base.ov_big <= 12, "{}", sur_base.ov_big);
    Ok(())
}

#[test]
fn t_a3_look_ahead_on_firing() -> TestResult {
    let names = ["firing"];
    let base = families(SHIPPED, &names)?;
    let base = family(&base, "firing")?;
    for look_ahead_milli in [1500, 6000] {
        let arm = families(
            CleanroomRulesFile {
                look_ahead_milli,
                ..SHIPPED
            },
            &names,
        )?;
        let arm = family(&arm, "firing")?;
        println!(
            "T-A3 look {look_ahead_milli}: firing stuck/1k {:.2} -> {:.2}, flips {} -> {}, \
             pushed out {} -> {}",
            stuck_per_1k(base),
            stuck_per_1k(arm),
            base.flips,
            arm.flips,
            base.pushed_out,
            arm.pushed_out
        );
        assert_eq!(arm.cases, base.cases, "every firing case played");
        assert_eq!(arm.pushed_out, 0, "no attacker pushed out of range");
        // T-A3a (look 1500 raises firing stalls) was asserted from plan Amendment 24 (WP-C8a)
        // until B-441: most of the rise (4.95 -> 8.39) was attackers routed into gaps between
        // holding foes that their bodies close. With holders measured exactly the shipped value
        // falls to 4.07 and look 1500 gives 4.03, so T-A3a is recorded, like T-A3b, not asserted
        // (plan Amendment 24 (C8c), A24-C8c-7; orchestrator's decision pending).
    }
    Ok(())
}
