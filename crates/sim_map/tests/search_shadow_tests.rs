//! The shadow search instrument (plan `2026-12-17-b154-visit-cap-cost` §3.5, Q0244 (c)) through
//! `Pathfinder`'s public API.
//!
//! # Responsibility
//! Checks the instrument's contract on the layout corpus of plan `2026-11-20-tastar-budget`:
//! the shadow is off by default; with it set, every route (unrestricted and lane-restricted),
//! every error and every funnel diagnostic is the one a pathfinder without it returns; and its
//! tally accounts for every TA* pass, reports nothing different when the candidate is
//! production's own cap, and finds the shorter channels of the lifted cap (B-154).
//!
//! # How it fits
//! The simulation-level check (a golden battle's checksums with the shadow on) is
//! `golden_replays_reproduce_every_checkpoint_under_the_search_shadow` in
//! `sim_core/tests/golden_replay_tests.rs`; this file holds the search to the same promise on
//! many more requests, cheaply.
//!
//! # Invariants
//! The corpus slice is fixed (the first layouts of each kind), so the test is deterministic.

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/arena.rs"]
mod arena;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/layouts.rs"]
mod layouts;

use layouts::LayoutKind;
use sim_map::{
    GameMap, MapError, MeshRoute, PathRequestWithVision, Pathfinder, SearchShadow, ShadowError,
    ShadowReport,
};

/// Layouts of each kind routed by the comparison tests.
const LAYOUTS_PER_KIND: u64 = 10;

/// The lifted cap of the plan's oracle (§3.2).
const LIFTED_CAP: u8 = 255;

/// Production's visit cap, `NAV_TA_STAR_TRIANGLE_VISITS`: the instrument's baseline arm.
const PRODUCTION_CAP: u8 = sim_map::navmesh::search::NAV_TA_STAR_TRIANGLE_VISITS;

const KINDS: [LayoutKind; 4] = [
    LayoutKind::WHOLE_SQUARES,
    LayoutKind::WHOLE_CONTOURS,
    LayoutKind::PER_CELL_SQUARES,
    LayoutKind::PER_CELL_CONTOURS,
];

type Outcome = Result<MeshRoute, MapError>;

fn request<'a>(
    layout: &'a layouts::Layout,
    drawn: &layouts::LayoutRequest,
) -> PathRequestWithVision<'a> {
    PathRequestWithVision {
        start: drawn.start,
        goal: drawn.goal,
        radius: drawn.radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: Some(&layout.known),
        class: sim_map::TerrainClass::GROUND,
    }
}

/// Every route of one layout: per request, the unrestricted route and, when there is one, the
/// route restricted to its own lane word.
fn routes(map: &GameMap, layout: &layouts::Layout, pathfinder: &mut Pathfinder) -> Vec<Outcome> {
    let mut outcomes = Vec::new();
    for drawn in &layout.requests {
        let request = request(layout, drawn);
        let route = pathfinder.find_route_mesh(map, &request);
        if let Ok(found) = &route {
            let word = pathfinder.lane_word(&found.waypoints);
            outcomes.push(pathfinder.find_route_mesh_in_lane(map, &request, &word));
        }
        outcomes.push(route);
    }
    outcomes
}

/// The funnel diagnostics a shadow must leave as they are.
fn diagnostics(pathfinder: &Pathfinder) -> [u64; 3] {
    [
        pathfinder.mesh_funnel_fallbacks(),
        pathfinder.mesh_refine_bound_hits(),
        pathfinder.mesh_refine_closures(),
    ]
}

/// Routes the corpus slice with a plain pathfinder and with one shadowed by `cap`; asserts
/// that routes and diagnostics agree and returns the summed tally.
fn shadowed_corpus(cap: u8) -> Result<ShadowReport, ShadowError> {
    let shadow = SearchShadow::new(cap)?;
    let mut total = ShadowReport::default();
    for kind in KINDS {
        for number in 0..LAYOUTS_PER_KIND {
            let layout = layouts::layout(number, kind);
            let map = &layout.map;
            let mut plain = Pathfinder::new(map);
            let mut shadowed = Pathfinder::new(map);
            shadowed.set_search_shadow(Some(shadow));
            assert_eq!(
                routes(map, &layout, &mut plain),
                routes(map, &layout, &mut shadowed),
                "layout {number} {kind:?}: a shadow changed a route"
            );
            assert_eq!(
                diagnostics(&plain),
                diagnostics(&shadowed),
                "layout {number} {kind:?}: a shadow changed a funnel diagnostic"
            );
            assert_eq!(shadowed.search_shadow(), Some(shadow));
            let report = shadowed.search_shadow_report().copied().unwrap_or_default();
            total.passes += report.passes;
            total.production_expansions += report.production_expansions;
            total.shadow_expansions += report.shadow_expansions;
            total.equal += report.equal;
            total.shorter += report.shorter;
            total.longer += report.longer;
            total.shadow_only += report.shadow_only;
            total.production_only += report.production_only;
            total.neither += report.neither;
            total.largest_saving = total.largest_saving.max(report.largest_saving);
            total.largest_excess = total.largest_excess.max(report.largest_excess);
        }
    }
    Ok(total)
}

#[test]
fn the_shadow_is_off_by_default_and_clears() -> Result<(), ShadowError> {
    let map = arena::default_arena();
    let mut pathfinder = Pathfinder::new(&map);
    assert_eq!(pathfinder.search_shadow(), None);
    assert_eq!(pathfinder.search_shadow_report(), None);
    let shadow = SearchShadow::new(LIFTED_CAP)?;
    pathfinder.set_search_shadow(Some(shadow));
    assert_eq!(pathfinder.search_shadow(), Some(shadow));
    assert_eq!(
        pathfinder.search_shadow_report(),
        Some(&ShadowReport::default())
    );
    pathfinder.set_search_shadow(None);
    assert_eq!(pathfinder.search_shadow(), None);
    assert_eq!(pathfinder.search_shadow_report(), None);
    Ok(())
}

#[test]
fn a_zero_cap_shadow_is_a_typed_error() {
    assert_eq!(SearchShadow::new(0), Err(ShadowError::ZeroVisitCap));
}

#[test]
fn production_s_own_cap_as_the_candidate_measures_no_difference() -> Result<(), ShadowError> {
    let report = shadowed_corpus(PRODUCTION_CAP)?;
    assert!(report.passes > 0, "the corpus ran no TA* pass");
    assert_eq!(
        report.passes,
        report.equal + report.neither,
        "the same search found a different route: {report:?}"
    );
    assert_eq!(report.shadow_expansions, report.production_expansions);
    Ok(())
}

#[test]
fn the_lifted_cap_finds_shorter_channels_without_moving_a_route() -> Result<(), ShadowError> {
    let report = shadowed_corpus(LIFTED_CAP)?;
    assert_eq!(
        report.passes,
        report.equal
            + report.shorter
            + report.longer
            + report.shadow_only
            + report.production_only
            + report.neither,
        "a pass is missing from the tally: {report:?}"
    );
    assert!(
        report.shorter > 0,
        "the lifted cap found no shorter channel (B-154): {report:?}"
    );
    assert!(
        report.shadow_expansions > report.production_expansions,
        "the lifted cap expanded no more than the cap: {report:?}"
    );
    Ok(())
}
