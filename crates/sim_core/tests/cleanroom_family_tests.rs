//! The clean-room movement families of WP-C5 and WP-C7 against their bars (plan
//! `2026-12-20-cleanroom-movement` §8.3, §9, Amendment 6 (a), Amendments 10 and 15).
//!
//! # Responsibility
//! Plays the development set (`run.js` `DEV`) and the adversarial list under
//! `MovementPipeline::Cleanroom` through the movement harness and asserts, per family, the rows
//! of Amendment 6 (a): blocked, choke, head-on, unreachable and fog (WP-C5), surround and
//! firing (WP-C7, the intent layer), plus the firm rules (no attacker pushed out of range, no
//! holder moved) in every family, and the adversarial completions. The validation seeds are
//! measured by the harness binary and recorded in the evidence file, not here (a test may not
//! tune on them).
//!
//! # How it fits
//! The scene builders, metrics and summaries are `sim_fixtures::harness::cleanroom`'s; the
//! prototype reference numbers are evidence `2026-12-20-cleanroom-movement` §P-R.
//!
//! # Invariants
//! - No test seed (9,700,001 and up) and no forbidden held-out seed is played.

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::cleanroom::run::{complete, summary, FamilySummary, SceneResult};
use sim_fixtures::harness::cleanroom::run_set;
use sim_fixtures::harness::cleanroom::sets::{dev, tricky};
use sim_fixtures::harness::RunOptions;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The prototype's surround attackers and fill seconds summed over the development set
/// (evidence §P-R dev: `att` 58, fill 9.3).
const PROTOTYPE_DEV_SURROUND: (f64, f64) = (58.0, 9.3);

/// The prototype's choke flow per development case (evidence §P-R dev: `flow=18.4,11.31,20.42`).
const PROTOTYPE_DEV_FLOWS: [f64; 3] = [18.4, 11.31, 20.42];

fn play(
    cases: &[sim_fixtures::harness::cleanroom::sets::Case],
) -> Result<Vec<SceneResult>, Box<dyn Error>> {
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    Ok(run_set(cases, 4, &options)?)
}

fn family<'a>(
    families: &'a [FamilySummary],
    name: &str,
) -> Result<&'a FamilySummary, Box<dyn Error>> {
    families
        .iter()
        .find(|f| f.family == name)
        .ok_or_else(|| format!("family {name} missing").into())
}

#[test]
fn the_development_set_meets_the_wp_c5_and_wp_c7_bars() -> TestResult {
    let results = play(&dev())?;
    let families = summary(&results);
    for r in &results {
        assert_eq!(
            r.row.pushed_out,
            0,
            "attacker pushed out of range: {}",
            r.line()
        );
    }
    for f in &families {
        assert_eq!(
            f.pushed_out, 0,
            "{}: attackers pushed out of range",
            f.family
        );
        assert!(f.hold_moved == 0.0, "{}: a holder moved", f.family);
        let allowed = match f.family.as_str() {
            "surround" => 1,
            "firing" => 2,
            _ => 0,
        };
        assert!(f.incomplete <= allowed, "{}: {:?}", f.family, f.notes);
    }
    surround_and_firing_bars(&families)?;
    let blocked = family(&families, "blocked")?;
    assert_eq!(
        (blocked.rev, blocked.flips),
        (0, 0),
        "blocked: reversals and side flips"
    );
    assert!(
        blocked.worst_detour <= 1.20,
        "blocked detour {}",
        blocked.worst_detour
    );
    assert!(
        blocked.friends_displaced <= 0.05,
        "blocked displaced {}",
        blocked.friends_displaced
    );
    let choke = family(&families, "choke")?;
    assert!(
        choke.rev_per_1k() <= 1.0,
        "choke rev/1k {}",
        choke.rev_per_1k()
    );
    assert!(
        choke.rev_max <= 5 && choke.max_ov <= 0.45,
        "choke worst {} maxOv {}",
        choke.rev_max,
        choke.max_ov
    );
    for (flow, reference) in choke.flows.iter().zip(PROTOTYPE_DEV_FLOWS) {
        assert!(
            *flow >= 0.85 * reference,
            "choke flow {flow} against {reference}"
        );
    }
    let headon = family(&families, "headon")?;
    assert!(
        headon.rev_per_1k() <= 1.2 && headon.rev_max <= 8,
        "head-on {headon:?}"
    );
    let unreach = family(&families, "unreach")?;
    assert_eq!(unreach.rev, 0, "unreachable: reversals");
    for r in results.iter().filter(|r| r.name == "unreach") {
        assert_eq!(r.check("driftAfterRest"), Some(0.0), "{}", r.line());
    }
    let fog = family(&families, "fog")?;
    assert!(fog.rev_per_1k() <= 0.8 && fog.rev_max <= 5, "fog {fog:?}");
    Ok(())
}

/// The surround and firing rows of Amendment 6 (a) on the development set (WP-C7).
fn surround_and_firing_bars(families: &[FamilySummary]) -> TestResult {
    let surround = family(families, "surround")?;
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
    let firing = family(families, "firing")?;
    assert!(
        firing.rev_per_1k() <= 1.2,
        "firing rev/1k {}",
        firing.rev_per_1k()
    );
    Ok(())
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
        assert_eq!(r.row.pushed_out, 0, "{}: attackers pushed out", r.name);
    }
    let plug = results
        .iter()
        .find(|r| r.name == "t_plug")
        .ok_or("t_plug is in the list")?;
    assert_eq!(plug.text("waiting"), Some("6/6"), "{}", plug.line());
    assert_eq!(plug.check("travelAfter16s"), Some(0.0), "{}", plug.line());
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
