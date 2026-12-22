//! The `orders` scenes of plan `2026-12-20-cleanroom-movement` Amendment 19 (e) (criteria O-2 to O-6).
//!
//! # Responsibility
//! Plays each scene of `sim_fixtures::harness::cleanroom::orders` on the shipped catalog and
//! asserts the verdict of `orders::judge`: resources within 5 % of the recorded reference, no
//! unreachable task, structures begun and passengers loaded and unloaded within 1.15× the
//! reference's ticks (O-2); casts and switches in time, a refused switch dropped (O-3); a locked
//! walker still, a swing held, larva kept on creep (O-4); fog-lost orders ended (O-5), with each lost
//! target moved far away leaving the pursuers' trajectories unchanged; an embedded unit walked free
//! or reported, and a unit in a remembered dead structure's footprint walked out once its belief
//! updated (O-6, B-419).
//!
//! # How it fits
//! The harness's `--cleanroom orders` prints the same scenes with their measures; this file
//! makes their verdicts a test. Units are chosen by capability inside the scenes.
//!
//! # Invariants
//! - Orders go through `PlayerCommand` only (the scenes' rule).

use sim_fixtures::harness::cleanroom::orders::{judge, run_scene, OrdersResult};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn passes(scene: &str) -> Result<OrdersResult, Box<dyn std::error::Error>> {
    let result = run_scene(scene)?;
    assert_eq!(judge(&result), None, "{}", result.line());
    Ok(result)
}

#[test]
fn harvesters_deliver_the_reference_income() -> TestResult {
    passes("o_harvest").map(|_| ())
}

#[test]
fn a_builder_lays_its_structures_in_time() -> TestResult {
    passes("o_build").map(|_| ())
}

/// Passengers walk aboard, the carrier flies and unloads at a point, and the standing carrier
/// unloads all.
#[test]
fn a_transport_loads_flies_and_unloads_in_time() -> TestResult {
    passes("o_transport").map(|_| ())
}

#[test]
fn casts_happen_in_time() -> TestResult {
    passes("o_cast").map(|_| ())
}

#[test]
fn switches_queued_behind_an_attack_run_and_a_refused_one_is_dropped() -> TestResult {
    passes("o_switch").map(|_| ())
}

#[test]
fn a_locked_walker_stands_and_keeps_its_order() -> TestResult {
    passes("o_stun").map(|_| ())
}

#[test]
fn a_wind_up_holds_the_unit_through_its_swing() -> TestResult {
    passes("o_windup").map(|_| ())
}

#[test]
fn larva_stay_on_creep() -> TestResult {
    passes("o_larva").map(|_| ())
}

/// O-5: both orders end, and moving each target far away on the tick it is lost leaves the
/// pursuers' trajectories unchanged (no decision reads an unseen target's position).
#[test]
fn fog_lost_orders_end_without_reading_the_unseen_target() -> TestResult {
    let result = passes("o_fog")?;
    assert_eq!(
        result.get("relocated"),
        Some("2"),
        "both targets lost and moved"
    );
    Ok(())
}

/// O-6 (B-419): the rock unit walks free or reports, and the unit inside a remembered dead
/// structure's footprint walks out and arrives once its own sight clears the memory.
#[test]
fn an_embedded_unit_walks_free_or_is_reported() -> TestResult {
    passes("o_embedded").map(|_| ())
}
