//! The `orders` scenes of plan `2026-12-20-cleanroom-movement` Amendment 19 (e) under
//! `Cleanroom` against `Horizon` (WP-C7b, criteria O-1 to O-6).
//!
//! # Responsibility
//! Plays each scene of `sim_fixtures::harness::cleanroom::orders` under both pipelines on the
//! shipped catalog and asserts the verdict of `orders::judge`: no unsupported order (O-1);
//! economy parity — resources within ±3 %, no unreachable task, structures begun and unloads
//! ended within 1.15× Horizon's tick (O-2); casts and switches in time, a refused switch dropped
//! (O-3); a locked walker still, a swing held, larva kept on creep (O-4); fog-lost orders ended
//! (O-5), with each lost target moved far away leaving the pursuers' trajectories unchanged; an
//! embedded unit walked free or reported, and a unit in a remembered dead structure's footprint
//! walked out once its belief updated (O-6, B-419). The transport is compared whole, flight
//! included (WP-C8a, Amendment 24 (e)).
//!
//! # How it fits
//! The harness's `--cleanroom orders` prints the same scenes with their measures; this file
//! makes their verdicts a test. Units are chosen by capability inside the scenes.
//!
//! # Invariants
//! - Orders go through `PlayerCommand` only (the scenes' rule).

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::cleanroom::orders::{judge, run_scene, OrdersResult};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn both(scene: &str) -> Result<(OrdersResult, OrdersResult), Box<dyn std::error::Error>> {
    Ok((
        run_scene(scene, MovementPipeline::Cleanroom)?,
        run_scene(scene, MovementPipeline::Horizon)?,
    ))
}

fn passes(scene: &str) -> TestResult {
    let (cleanroom, horizon) = both(scene)?;
    assert_eq!(
        judge(&cleanroom, &horizon),
        None,
        "{}\n{}",
        cleanroom.line(),
        horizon.line()
    );
    Ok(())
}

#[test]
fn harvesters_deliver_as_under_horizon() -> TestResult {
    passes("o_harvest")
}

#[test]
fn a_builder_lays_its_structures_in_time() -> TestResult {
    passes("o_build")
}

#[test]
fn casts_happen_in_time_and_alike() -> TestResult {
    passes("o_cast")
}

#[test]
fn switches_queued_behind_an_attack_run_and_a_refused_one_is_dropped() -> TestResult {
    passes("o_switch")
}

#[test]
fn a_locked_walker_stands_and_keeps_its_order() -> TestResult {
    passes("o_stun")
}

#[test]
fn a_wind_up_holds_the_unit_through_its_swing() -> TestResult {
    passes("o_windup")
}

#[test]
fn larva_stay_on_creep() -> TestResult {
    passes("o_larva")
}

/// O-5: both orders end, and moving each target far away on the tick it is lost leaves the
/// pursuers' trajectories unchanged (no decision reads an unseen target's position).
#[test]
fn fog_lost_orders_end_without_reading_the_unseen_target() -> TestResult {
    passes("o_fog")?;
    let cleanroom = run_scene("o_fog", MovementPipeline::Cleanroom)?;
    assert_eq!(
        cleanroom.get("relocated"),
        Some("2"),
        "both targets lost and moved"
    );
    assert_eq!(cleanroom.get("trajectory_kept"), Some("true"));
    Ok(())
}

/// O-6 (B-419): the rock unit walks free or reports, and the unit inside a remembered dead
/// structure's footprint walks out and arrives once its own sight clears the memory.
#[test]
fn an_embedded_unit_walks_free_or_is_reported() -> TestResult {
    passes("o_embedded")?;
    let cleanroom = run_scene("o_embedded", MovementPipeline::Cleanroom)?;
    assert_eq!(cleanroom.get("belief_remembered"), Some("true"));
    assert_eq!(cleanroom.get("belief"), Some("arrived"));
    Ok(())
}

/// `o_transport` whole (WP-C8a, now that the air movers of WP-C6b are merged): passengers walk
/// aboard, the carrier flies and unloads at a point within 1.15× Horizon's tick, and the standing
/// carrier unloads all, each load and unload within 1.15× Horizon's tick, with as many aboard.
#[test]
fn a_transport_loads_flies_and_unloads_as_under_horizon() -> TestResult {
    passes("o_transport")?;
    let (cleanroom, horizon) = both("o_transport")?;
    for key in ["loaded1", "unload1", "loaded2", "unload2", "aboard"] {
        assert!(
            cleanroom.get(key).is_some_and(|v| v != "-"),
            "{key} happened"
        );
    }
    assert_eq!(cleanroom.get("aboard"), horizon.get("aboard"));
    for key in ["loaded1", "loaded2"] {
        let (ours, theirs) = (cleanroom.number(key), horizon.number(key));
        let (ours, theirs) = (ours.ok_or("a tick")?, theirs.ok_or("a tick")?);
        assert!(ours * 100 <= theirs * 115, "{key}: {ours} vs {theirs}");
    }
    Ok(())
}
