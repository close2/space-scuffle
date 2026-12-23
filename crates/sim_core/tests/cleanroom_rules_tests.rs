//! The `cleanroom` section of `movement_rules.ron` (plan `2026-12-20-cleanroom-movement` §5.2, §8.3).
//!
//! # Responsibility
//! Pins, through the public catalog API, that the shipped file parses with the section at the
//! values of plan §5.2, that the section is required, and that every out-of-range, unknown or
//! malformed section field is refused with a typed error naming it.
//!
//! # How it fits
//! The unit tests in `catalog/cleanroom_rules.rs` pin the bounds and conversions on the section
//! alone; these go through `MovementRules::from_ron_str`, the loader's entry.
//!
//! # Invariants
//! - Every refusal is a `SimCoreError` variant, never a panic or a silent default.

use sim_core::catalog::{CleanroomRules, MovementRules};
use sim_core::SimCoreError;
use sim_types::SimScalar;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SHIPPED: &str = include_str!("../../../assets/catalog/movement_rules.ron");

/// A whole rules file with the cleanroom section `cleanroom` (`None` omits it).
fn text(cleanroom: Option<&str>) -> String {
    let section = cleanroom.map_or(String::new(), |body| format!(", cleanroom: ({body})"));
    format!(
        "(pursuit: (acquire_leash_radius: 21, follow_range_slop: 1, follow_acquire_range: 6)\
         {section})"
    )
}

const PROTOTYPE: &str = "moving_overlap_permille: 120, anchored_slide_mobility_permille: 300, \
                         anchored_slide_milli_per_tick: 40, look_ahead_milli: 3000, \
                         retarget_period_ticks: 8, retarget_margin_milli: 2000, \
                         air_idle_spread_milli_per_tick: 100, \
                         give_way_side_permille: 1000, give_way_chain: 3, \
                         give_way_ticks: 25, give_way_rest_ticks: 50, \
                         give_way_ahead_ticks: 8, give_way_quiet_ticks: 25, \
                         crossing_least_degrees: 26, crossing_ahead_milli: 750, \
                         crossing_least_ticks: 6, crossing_lean_permille: 1000, \
                         hull_turn_way_permille: 1000, hull_slack_degrees: 8, \
                         waiting_turn_permille: 150";

#[test]
fn the_shipped_file_authors_the_plan_values() -> TestResult {
    let cleanroom = MovementRules::from_ron_str(SHIPPED)?.cleanroom();
    assert_eq!(cleanroom, CleanroomRules::PROTOTYPE);
    assert_eq!(cleanroom.moving_overlap_permille(), 120);
    assert_eq!(cleanroom.anchored_slide_mobility_permille(), 300);
    assert_eq!(cleanroom.look_ahead(), SimScalar::from_i32(3));
    assert_eq!(
        cleanroom.anchored_slide_per_tick(),
        SimScalar::from_raw((40_i64 << 32) / 1000)
    );
    Ok(())
}

#[test]
fn the_section_is_required() -> TestResult {
    let rules = MovementRules::from_ron_str(&text(Some(PROTOTYPE)))?;
    assert_eq!(rules.cleanroom(), CleanroomRules::PROTOTYPE);
    assert!(matches!(
        MovementRules::from_ron_str(&text(None)),
        Err(SimCoreError::RonDeserializationError(_))
    ));
    Ok(())
}

#[test]
fn out_of_range_section_fields_are_refused_by_name() {
    let cases = [
        ("moving_overlap_permille", "moving_overlap_permille: 1000"),
        (
            "anchored_slide_mobility_permille",
            "anchored_slide_mobility_permille: 1001",
        ),
        (
            "anchored_slide_milli_per_tick",
            "anchored_slide_milli_per_tick: 251",
        ),
        ("look_ahead_milli", "look_ahead_milli: 0"),
        ("look_ahead_milli", "look_ahead_milli: 65536"),
        ("retarget_period_ticks", "retarget_period_ticks: 0"),
        ("retarget_period_ticks", "retarget_period_ticks: 251"),
        ("retarget_margin_milli", "retarget_margin_milli: 65536"),
    ];
    for (named, replacement) in cases {
        let original = PROTOTYPE
            .split(", ")
            .find(|field| field.starts_with(named))
            .unwrap_or_default();
        let body = PROTOTYPE.replace(original, replacement);
        let result = MovementRules::from_ron_str(&text(Some(&body)));
        assert!(
            matches!(
                &result,
                Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                    if definition == "cleanroom" && field == named
            ),
            "{replacement}: {result:?}"
        );
    }
}

#[test]
fn unknown_missing_and_malformed_section_fields_are_refused() {
    let cases = [
        // Unknown field: the deleted prototype tunables are not accepted (P-0 Amendment 1).
        format!("{PROTOTYPE}, queue_gap_milli: 150"),
        format!("{PROTOTYPE}, close_up: false"),
        // Missing field.
        PROTOTYPE.replace(", retarget_margin_milli: 2000", ""),
        // A float where a whole number is required (charter §3.1: no floats read).
        PROTOTYPE.replace("look_ahead_milli: 3000", "look_ahead_milli: 3.0"),
        // A negative value.
        PROTOTYPE.replace(
            "moving_overlap_permille: 120",
            "moving_overlap_permille: -1",
        ),
    ];
    for body in cases {
        let result = MovementRules::from_ron_str(&text(Some(&body)));
        assert!(
            matches!(result, Err(SimCoreError::RonDeserializationError(_))),
            "{body}: {result:?}"
        );
    }
}
