//! The `orders` scenes of plan `2026-12-20-cleanroom-movement` Amendment 19 (e) under
//! `Cleanroom` against `Horizon` (WP-C7b, criteria O-1 to O-6).
//!
//! # Responsibility
//! Plays each scene of `sim_fixtures::harness::cleanroom::orders` under both pipelines on the
//! shipped catalog and asserts the verdict of `orders::judge`: no unsupported order (O-1);
//! economy parity — resources within ±3 %, no unreachable task, structures begun and unloads
//! ended within 1.15× Horizon's tick (O-2); casts and switches in time, a refused switch dropped
//! (O-3); a locked walker still, a swing held, larva kept on creep (O-4); fog-lost orders ended
//! (O-5); an embedded unit walked free or reported (O-6, B-419). The transport's flight needs
//! the air movers of WP-C6b (Amendment 18); until both packages are merged, only its ground
//! parts (passengers walking aboard, the standing carrier's unload) are compared here.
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

#[test]
fn fog_lost_orders_walk_to_the_last_seen_point_and_end() -> TestResult {
    passes("o_fog")
}

#[test]
fn an_embedded_unit_walks_free_or_is_reported() -> TestResult {
    passes("o_embedded")
}

/// The ground parts of `o_transport`: passengers walk aboard (task legs) and the standing
/// carrier unloads all, in the same ticks as under `Horizon`. Its flight is WP-C6b's.
#[test]
fn passengers_walk_aboard_and_unload_as_under_horizon() -> TestResult {
    let (cleanroom, horizon) = both("o_transport")?;
    for key in ["loaded1", "unload2", "aboard"] {
        assert_eq!(cleanroom.get(key), horizon.get(key), "{key}");
    }
    Ok(())
}
