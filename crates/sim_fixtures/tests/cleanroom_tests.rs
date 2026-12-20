//! Behaviour of the clean-room scenes of plan `2026-12-20-cleanroom-movement` (WP-C0).
//!
//! # Responsibility
//! Pins, through the public harness API, what the clean-room acceptance input rests on: the
//! development set and the validation draws are the prototype's cases; every builder's world is
//! built from the test type fixture with its obstacles on the quarter-cell lattice; a scene plays
//! end to end under a built pipeline and reports the CR-§9 columns and its own; a scene plays the
//! same twice; and the command line accepts `--pipeline cleanroom` only to refuse it loudly, and
//! refuses the test tier and the forbidden held-out seeds.
//!
//! # How it fits
//! The unit tests next to each module pin the definitions on hand-built inputs; these play real
//! worlds through [`sim_fixtures::harness::cleanroom`] and the command line.
//!
//! # Invariants
//! - No test runs a test-tier seed (9,700,001 and up) or a forbidden held-out seed.

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::cleanroom::run::{run_scene, summary};
use sim_fixtures::harness::cleanroom::scenes::{build, Params};
use sim_fixtures::harness::cleanroom::sets::{dev, held, tricky, VALIDATION_SEED};
use sim_fixtures::harness::cleanroom::types::TypeTable;
use sim_fixtures::harness::cli::{execute, parse, CleanSet, Command, PipelineArg};
use sim_fixtures::harness::{HarnessError, RunOptions, CLEANROOM_NOT_BUILT};
use std::error::Error;

fn args(text: &str) -> Vec<String> {
    text.split(' ').map(str::to_owned).collect()
}

#[test]
fn every_set_case_builds_its_scene() -> Result<(), Box<dyn Error>> {
    let types = TypeTable::load()?;
    let cases = dev()
        .into_iter()
        .chain(tricky())
        .chain(held(VALIDATION_SEED, 8));
    for (name, params) in cases {
        let scene = build(name, &params, &types)?;
        assert!(!scene.units.is_empty(), "{name} {}", params.to_json());
    }
    Ok(())
}

#[test]
fn a_blocked_case_plays_under_horizon_and_reports_every_column() -> Result<(), Box<dyn Error>> {
    let types = TypeTable::load()?;
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon)?;
    let scene = build("blocked", &Params::none().text("state", "hold"), &types)?;
    let first = run_scene(&scene, &options)?;
    let again = run_scene(&scene, &options)?;
    assert_eq!(first, again, "a scene plays the same twice");
    // Three posts on Hold Position and the walker: holders never move by themselves.
    assert_eq!(first.units, 4);
    assert!(
        first.row.still_hold < 1e-9,
        "holders moved {}",
        first.row.still_hold
    );
    let line = first.line();
    for column in [
        "rev=",
        "flips=",
        "wallTicks=",
        "maxOv=",
        "enemyOv=",
        "wallPen=",
        "detour=",
    ] {
        assert!(line.contains(column), "{column} missing from {line}");
    }
    let lines = summary(&[first]);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].line().starts_with("blocked"));
    Ok(())
}

#[test]
fn a_fractional_choke_and_a_dropped_structure_play() -> Result<(), Box<dyn Error>> {
    let types = TypeTable::load()?;
    let options = RunOptions::default();
    // `t_drop` places its structure after tick 95, so the play must pass that tick.
    let drop = run_scene(
        &build("t_drop", &Params::none().num("n", 5.0), &types)?,
        &options,
    )?;
    assert!(drop.ticks > 95 || !drop.timed_out);
    assert!(drop.text("arrived").is_some());
    let choke = run_scene(
        &build(
            "choke",
            &Params::none().num("n", 6.0).num("gapW", 1.75),
            &types,
        )?,
        &options,
    )?;
    assert!(choke.text("through").is_some() && choke.text("flow").is_some());
    Ok(())
}

#[test]
fn the_cleanroom_pipeline_is_accepted_and_refused_loudly() -> Result<(), Box<dyn Error>> {
    let command = parse(&args("--family gap --pipeline cleanroom --out x.csv"))?;
    let Command::Play { pipeline, .. } = &command else {
        return Err("a play command".into());
    };
    assert_eq!(*pipeline, Some(PipelineArg::Cleanroom));
    match execute(&command, &RunOptions::default()) {
        Err(HarnessError::NotBuilt(message)) => assert_eq!(message, CLEANROOM_NOT_BUILT),
        other => return Err(format!("expected the not-built refusal, got {other:?}").into()),
    }
    let clean = parse(&args("--cleanroom dev --pipeline cleanroom --out x.txt"))?;
    assert!(matches!(
        execute(&clean, &RunOptions::default()),
        Err(HarnessError::NotBuilt(_))
    ));
    assert!(!std::path::Path::new("x.txt").exists(), "nothing written");
    Ok(())
}

#[test]
fn cleanroom_sets_parse_and_the_test_tier_is_refused() -> Result<(), Box<dyn Error>> {
    match parse(&args(
        "--cleanroom held --seed 9600001 --jobs 2 --out v.txt",
    ))? {
        Command::Cleanroom { set, jobs, .. } => {
            assert_eq!((set, jobs), (CleanSet::Held(9_600_001), 2));
        }
        _ => return Err("a cleanroom command".into()),
    }
    match parse(&args("--cleanroom tricky --out t.txt"))? {
        Command::Cleanroom { set, .. } => assert_eq!(set, CleanSet::Tricky),
        _ => return Err("a cleanroom command".into()),
    }
    assert!(parse(&args("--cleanroom held --seed 9700001 --out v.txt")).is_err());
    assert!(parse(&args("--cleanroom held --seed 500003 --out v.txt")).is_err());
    assert!(parse(&args("--cleanroom nope --out v.txt")).is_err());
    assert!(
        parse(&args("--cleanroom dev")).is_err(),
        "--out is required"
    );
    Ok(())
}
