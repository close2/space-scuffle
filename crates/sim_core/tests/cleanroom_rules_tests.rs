//! The `cleanroom` section of `movement_rules.ron` and the `Cleanroom` pipeline selector (plan
//! `2026-12-20-cleanroom-movement` §5.2, D-1, §8.3 `cleanroom_rules_tests.rs`, WP-C2).
//!
//! # Responsibility
//! Pins, through the public catalog API, that the shipped file parses with the section at the
//! values of plan §5.2; that `Cleanroom` is the shipped default pipeline (Q0274); that the
//! section is optional unless `Cleanroom` is selected; that `Cleanroom` is selected by the same
//! `contact.pipeline` field as the other pipelines; and that every out-of-range, unknown or
//! malformed section field is refused with a typed error naming it.
//!
//! # How it fits
//! The unit tests in `catalog/cleanroom_rules.rs` pin the bounds and conversions on the section
//! alone; these go through `MovementRules::from_ron_str`, the loader's entry.
//!
//! # Invariants
//! - Every refusal is a `SimCoreError` variant, never a panic or a silent default.

use sim_core::catalog::{CleanroomRules, ContactRules, MovementPipeline, MovementRules};
use sim_core::SimCoreError;
use sim_types::SimScalar;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SHIPPED: &str = include_str!("../../../assets/catalog/movement_rules.ron");

/// A whole rules file with the contact section's pipeline `pipeline` and the cleanroom section
/// `cleanroom` (`None` omits it).
fn text(pipeline: &str, cleanroom: Option<&str>) -> String {
    let section = cleanroom.map_or(String::new(), |body| format!("cleanroom: ({body}),"));
    format!(
        "(group_routing: (lane_tolerance_permille: 0), \
         pursuit: (acquire_leash_radius: 21, follow_range_slop: 1, follow_acquire_range: 6), \
         contact: (pipeline: {pipeline}, iterations: 21, dead_band_permille: 10, \
         moving_overlap_permille: 50, side_horizon_factor: 2, moving_friends_push: true), \
         {section})"
    )
}

const PROTOTYPE: &str = "moving_overlap_permille: 120, anchored_slide_mobility_permille: 300, \
                         anchored_slide_milli_per_tick: 40, look_ahead_milli: 3000, \
                         retarget_period_ticks: 8, retarget_margin_milli: 500, \
                         air_idle_spread_milli_per_tick: 100";

#[test]
fn the_shipped_file_selects_cleanroom_with_the_section_at_the_plan_values() -> TestResult {
    let rules = MovementRules::from_ron_str(SHIPPED)?;
    assert_eq!(rules.contact().pipeline, MovementPipeline::Cleanroom);
    let cleanroom = rules
        .cleanroom()
        .ok_or("the shipped file has the cleanroom section")?;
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
fn cleanroom_is_selected_by_the_pipeline_field() -> TestResult {
    let rules = MovementRules::from_ron_str(&text("Cleanroom", Some(PROTOTYPE)))?;
    let pipeline = rules.contact().pipeline;
    assert_eq!(pipeline, MovementPipeline::Cleanroom);
    assert!(pipeline.runs_cleanroom());
    assert!(
        !pipeline.runs_solver(),
        "Cleanroom runs neither the solver …"
    );
    assert!(!pipeline.runs_horizon(), "… nor the horizon pipeline");
    for other in [
        MovementPipeline::Legacy,
        MovementPipeline::Solver,
        MovementPipeline::Horizon,
    ] {
        assert!(!other.runs_cleanroom(), "{other:?}");
    }
    // The shipped rules switch between the pipelines in code, as tests do.
    let shipped = MovementRules::from_ron_str(SHIPPED)?;
    let horizon = shipped.with_contact(ContactRules {
        pipeline: MovementPipeline::Horizon,
        ..shipped.contact()
    })?;
    let back = horizon.with_contact(shipped.contact())?;
    assert!(horizon.contact().pipeline.runs_horizon());
    assert!(back.contact().pipeline.runs_cleanroom());
    Ok(())
}

#[test]
fn the_section_is_optional_unless_cleanroom_is_selected() -> TestResult {
    for pipeline in ["Legacy", "Solver", "Horizon"] {
        let rules = MovementRules::from_ron_str(&text(pipeline, None))?;
        assert_eq!(rules.cleanroom(), None, "{pipeline}");
        let rules = MovementRules::from_ron_str(&text(pipeline, Some(PROTOTYPE)))?;
        assert_eq!(
            rules.cleanroom(),
            Some(CleanroomRules::PROTOTYPE),
            "{pipeline}"
        );
    }
    let refused = MovementRules::from_ron_str(&text("Cleanroom", None));
    assert!(
        matches!(
            &refused,
            Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                if definition == "contact" && field == "pipeline"
        ),
        "{refused:?}"
    );
    // The same refusal in code: rules without the section cannot select the pipeline.
    let per_unit = MovementRules::PER_UNIT;
    let refused = per_unit.with_contact(ContactRules {
        pipeline: MovementPipeline::Cleanroom,
        ..per_unit.contact()
    });
    assert!(
        matches!(refused, Err(SimCoreError::CatalogInvalidValue { .. })),
        "{refused:?}"
    );
    let accepted = per_unit
        .with_cleanroom(CleanroomRules::PROTOTYPE)
        .with_contact(ContactRules {
            pipeline: MovementPipeline::Cleanroom,
            ..per_unit.contact()
        })?;
    assert_eq!(accepted.cleanroom(), Some(CleanroomRules::PROTOTYPE));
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
        for pipeline in ["Horizon", "Cleanroom"] {
            let result = MovementRules::from_ron_str(&text(pipeline, Some(&body)));
            assert!(
                matches!(
                    &result,
                    Err(SimCoreError::CatalogInvalidValue { definition, field, .. })
                        if definition == "cleanroom" && field == named
                ),
                "{pipeline} {replacement}: {result:?}"
            );
        }
    }
}

#[test]
fn unknown_missing_and_malformed_section_fields_are_refused() {
    let cases = [
        // Unknown field: the deleted prototype tunables are not accepted (P-0 Amendment 1).
        format!("{PROTOTYPE}, queue_gap_milli: 150"),
        format!("{PROTOTYPE}, close_up: false"),
        // Missing field.
        PROTOTYPE.replace(", retarget_margin_milli: 500", ""),
        // A float where a whole number is required (charter §3.1: no floats read).
        PROTOTYPE.replace("look_ahead_milli: 3000", "look_ahead_milli: 3.0"),
        // A negative value.
        PROTOTYPE.replace(
            "moving_overlap_permille: 120",
            "moving_overlap_permille: -1",
        ),
    ];
    for body in cases {
        let result = MovementRules::from_ron_str(&text("Cleanroom", Some(&body)));
        assert!(
            matches!(result, Err(SimCoreError::RonDeserializationError(_))),
            "{body}: {result:?}"
        );
    }
}
