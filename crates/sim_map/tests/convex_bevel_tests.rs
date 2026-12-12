//! Convex bevels: the simulation's walkable high ground at every convex plateau corner stops at
//! the drawn 45° bevel (plan `docs/plans/2026-12-02-diagonal-cliff-walkability.md` Amendment 3,
//! A3.6; bug B-250; owner question Q0146 (b)).
//!
//! # Responsibility
//! These tests state, through `sim_map`'s public API, what bevelling each convex corner's open
//! triangle `T_V = {C, B, L}` (beyond the toe through the two edge midpoints beside `C`) means for
//! every ground rule that reads terrain:
//! - **T-BV2** (`bevels_match_the_plan`, a guard): `GameMap::convex_bevels` bevels exactly the
//!   corners the independent statement of the rule in `support/bevel.rs` bevels, and the census
//!   counts of A3.2 as re-measured by `WP4a`.
//! - **T-BW1** (`no_disc_stands_beyond_a_bevel_*`): no disc of a catalog terrain radius stands
//!   closer than its radius to a toe, and every disc that keeps its radius from every wall stands
//!   free.
//! - **T-BW2** (`no_route_lost_at_bevels_*`, a guard): whether a route exists between sample
//!   points round every bevel is the same as on the record's base
//!   (`fixtures/convex_bevel_reachability_<map>.ron`).
//! - **T-BW3** (`routes_and_contact_agree_on_bevels`): every route T-BW2 finds passes the segment
//!   predicate leg by leg, and the nearest reachable point to a goal in `T_V` lands at least the
//!   radius behind the toe.
//! - **T-BM1** (`bevels_are_walls_and_beyond_is_blocked`): the mesh walls every toe and foot and
//!   only those diagonals, blocks every triangle beyond a toe, and labels every other triangle as
//!   `main` does.
//! - **T-BM2** (`footprints_on_bevelled_cells_build_a_mesh`): every shipped footprint placed over
//!   a bevelled corner builds a mesh with T-BM1's labels; an outline crossing a toe is refused.
//! - **T-BL** (`lane_cuts_ignore_bevels`, a guard): the terrain lane cuts are the record's
//!   (`fixtures/convex_bevel_lanes.ron`).
//! - **T-BT1** (`segments_ending_beyond_a_bevel_are_not_connected`, and its guard half
//!   `segments_between_legal_points_at_bevels_answer_as_on_main`, recorded in
//!   `fixtures/convex_bevel_segments.ron`).
//! - **T-BP1** (`structures_and_nodes_may_cover_bevelled_cells`, a guard): placement and map
//!   validation admit footprints on bevelled cells (A3.10).
//!
//! The tests that need the clip are written red first (`WP4a`) and `#[ignore]`d until it lands
//! (`WP4b`); their red outputs are in the plan's evidence file, §10. T-BC1 lives in
//! `clearance_field_tests.rs`.
//!
//! # Records
//! The guards compare against files recorded on `main`'s behaviour. Setting
//! `SPACE_SCUFFLE_RECORD_BEVEL=1` writes them instead of comparing; it is never the default, and
//! a recorded file is reviewed like code. `WP4b` re-makes the reachability and segment records on
//! its own base, in their own commit, before the clip lands (A3.6, A3.9).
//!
//! # Radii
//! Every radius is a distinct terrain radius of a ground body in the shipped unit catalog, read
//! at run time as `diagonal_walkability_tests.rs` reads it (charter §3.3, §5).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "test maps are at most 256 cells a side; a broken law must fail the test loudly"
)]

#[path = "support/arena.rs"]
mod arena;
#[path = "support/bevel.rs"]
mod bevel;
#[path = "support/diagonal.rs"]
mod diagonal;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sim_map::MapError;
use sim_map::{
    ConvexBevel, EdgeKind, GameMap, LaneCuts, MapCell, NavMesh, PathRequestWithVision, Pathfinder,
    PlacementFailureReason, ResourceFootprint, ResourceFootprints, ResourceNode,
    StructureFootprint, TriangleKind,
};
use sim_types::{
    EntityId, FootprintShape, MoverType, QuarterOutline, ShapeKind, SimScalar, SimVec2,
};

use bevel::{
    at_least_behind_toe, bevel_corner, bevel_corner_point, bevel_fixture, bevel_triangle_sides,
    closer_than_behind_toe, in_bevel_triangle, in_corner_quadrant, in_some_bevel_triangle,
    independent_bevels, independent_bevels_of, ramp_excluded_corners, shipped_footprints,
    toe_segment, toe_side_raw, ShippedFootprint, FOOTPRINT_PLATEAUS,
};
use diagonal::{
    cell_centre, diagonal_fixture, in_outer_triangle, independent_cut_of, independent_cuts,
    raw_point, segment_distance, to_f64, usable, walls_after_clip, Segment,
};

/// Environment variable that switches the guards from comparing to recording.
const RECORD_ENV: &str = "SPACE_SCUFFLE_RECORD_BEVEL";

/// Raw units per world unit (Q32.32).
const UNIT: i64 = 1 << 32;

/// Steps per cell of the lattice of disc centres T-BW1 samples.
const DISC_LATTICE: i64 = 64;

/// The fields of one catalog unit that decide its terrain body.
#[derive(Deserialize)]
struct CatalogUnit {
    shape: ShapeKind,
    mover_type: MoverType,
    collision_radius: f32,
    terrain_radius: Option<f32>,
}

/// The shipped unit catalog's units.
#[derive(Deserialize)]
struct CatalogUnits {
    units: Vec<CatalogUnit>,
}

/// Every distinct terrain radius of a ground body (a mobile sphere that is not air) in the
/// shipped catalog, smallest first.
fn radii() -> Vec<SimScalar> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog/units.ron");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("the shipped catalog {} must read: {e}", path.display()));
    let catalog: CatalogUnits = ron::from_str(&text)
        .unwrap_or_else(|e| panic!("the shipped catalog {} must parse: {e}", path.display()));
    let mut radii = BTreeSet::new();
    for unit in catalog.units {
        if unit.mover_type != MoverType::Air && matches!(unit.shape, ShapeKind::UnitSphere) {
            let radius = unit.terrain_radius.unwrap_or(unit.collision_radius);
            radii.insert(SimScalar::from_num(radius).raw());
        }
    }
    assert!(!radii.is_empty(), "the catalog has ground bodies");
    radii.into_iter().map(SimScalar::from_raw).collect()
}

/// The showcase canyon, loaded from `assets/maps/showcase_canyon.scmap.ron`.
fn showcase_canyon() -> GameMap {
    arena::load_game_map(arena::SHOWCASE_CANYON_FILE)
}

/// The maps the bevel tests read, by name: the bevel fixture and both shipped maps.
fn maps() -> [(&'static str, GameMap); 3] {
    [
        ("bevel_fixture", bevel_fixture()),
        ("showcase_canyon", showcase_canyon()),
        ("default_arena", arena::default_arena()),
    ]
}

/// A request for a disc of `radius` standing at `p`, seeing every structure.
fn request(p: SimVec2, goal: SimVec2, radius: SimScalar) -> PathRequestWithVision<'static> {
    PathRequestWithVision {
        start: p,
        goal,
        radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: sim_map::TerrainClass::GROUND,
    }
}

/// Path of a record file under `tests/fixtures/`.
fn record_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Whether the guards record instead of comparing.
fn recording() -> bool {
    std::env::var_os(RECORD_ENV).is_some()
}

/// Compares `value` with the record `name`, or writes it there in record mode.
fn compare_or_record<T>(name: &str, value: &T)
where
    T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
{
    let path = record_path(name);
    if recording() {
        let text = ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default())
            .expect("a record serializes");
        std::fs::write(&path, text + "\n").expect("the record is writable");
        println!("recorded {}", path.display());
        return;
    }
    let recorded: T = load_record(name);
    assert_eq!(&recorded, value, "{name} differs from main's record");
}

/// The record `name` under `tests/fixtures/`.
fn load_record<T>(name: &str) -> T
where
    T: for<'de> Deserialize<'de>,
{
    let path = record_path(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("the record {} must read: {e}", path.display()));
    ron::from_str(&text).unwrap_or_else(|e| panic!("the record {} must parse: {e}", path.display()))
}

/// The first `n` failures, joined, for an assertion message.
fn sample(failures: &[String], n: usize) -> String {
    failures
        .iter()
        .take(n)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every wall within `reach` cells of cell `(x, y)` after the clip: `main`'s cell edges, every
/// cut's foot, and every bevel's toe (by the independent rules).
fn walls_after_bevels(map: &GameMap, x: u32, y: u32, reach: i64) -> Vec<Segment> {
    let mut walls = walls_after_clip(map, x, y, reach);
    for j in i64::from(y) - reach..=i64::from(y) + reach {
        for i in i64::from(x) - reach..=i64::from(x) + reach {
            if let (Ok(ui), Ok(uj)) = (u32::try_from(i), u32::try_from(j)) {
                if ui < map.width() && uj < map.height() {
                    walls.extend(independent_bevels_of(map, ui, uj).iter().map(toe_segment));
                }
            }
        }
    }
    walls
}

// -------------------------------------------------------------------------------------------------
// T-BV2
// -------------------------------------------------------------------------------------------------

/// The census counts of one map (A3.2, re-measured by `WP4a` with the production predicate).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct BevelCensus {
    /// Bevelled corners.
    bevels: usize,
    /// Of those, with a neighbour towards `C` off the map.
    border: usize,
    /// Of the rest, with a void (abyss) neighbour towards `C`.
    void: usize,
    /// Of the rest, with both neighbours towards `C` ground.
    ground: usize,
    /// Convex ramp-free corners excluded because their dual cell holds a ramp corner.
    ramp_excluded: usize,
    /// Full cuts: each takes its convex corner `C` (no bevel there).
    cut_corners: usize,
    /// Cut cells that also hold a bevel at another corner (a cut whose backing is lower than
    /// the cell).
    cut_cells_with_bevels: usize,
}

/// The census of `map`, from the production predicate.
fn census(map: &GameMap) -> BevelCensus {
    let mut c = BevelCensus::default();
    for y in 0..map.height() {
        for x in 0..map.width() {
            let corners = map.convex_bevels(x, y);
            for bevel in corners.bevels((x, y)) {
                c.bevels += 1;
                let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
                let neighbour = |a: i64, b: i64| {
                    let (i, j) = (i64::from(x) + a, i64::from(y) + b);
                    let on = i >= 0
                        && j >= 0
                        && i < i64::from(map.width())
                        && j < i64::from(map.height());
                    (on, on && !usable(map, i, j))
                };
                let (l1, l2) = (neighbour(dx, 0), neighbour(0, dy));
                if !l1.0 || !l2.0 {
                    c.border += 1;
                } else if l1.1 || l2.1 {
                    c.void += 1;
                } else {
                    c.ground += 1;
                }
            }
            if map.diagonal_cut(x, y).is_some() {
                c.cut_corners += 1;
                if !corners.is_empty() {
                    c.cut_cells_with_bevels += 1;
                }
            }
        }
    }
    c.ramp_excluded = ramp_excluded_corners(map).len();
    c
}

/// T-BV2 (guard): `GameMap::convex_bevels` equals the independent rule cell by cell on the bevel
/// fixture, the diagonal fixture and both shipped maps, with the census counts pinned.
#[test]
fn bevels_match_the_plan() {
    let pinned: [(&str, BevelCensus); 4] = [
        (
            "bevel_fixture",
            BevelCensus {
                bevels: 61,
                border: 4,
                void: 4,
                ground: 53,
                ramp_excluded: 1,
                cut_corners: 5,
                cut_cells_with_bevels: 0,
            },
        ),
        (
            "diagonal_fixture",
            BevelCensus {
                bevels: 131,
                border: 4,
                void: 30,
                ground: 97,
                ramp_excluded: 1,
                cut_corners: 105,
                cut_cells_with_bevels: 0,
            },
        ),
        (
            "showcase_canyon",
            BevelCensus {
                bevels: 110,
                border: 16,
                void: 86,
                ground: 8,
                ramp_excluded: 0,
                cut_corners: 24,
                cut_cells_with_bevels: 0,
            },
        ),
        (
            "default_arena",
            BevelCensus {
                bevels: 8,
                border: 8,
                void: 0,
                ground: 0,
                ramp_excluded: 0,
                cut_corners: 0,
                cut_cells_with_bevels: 0,
            },
        ),
    ];
    let mut all = maps().to_vec();
    all.insert(1, ("diagonal_fixture", diagonal_fixture()));
    let mut failures = Vec::new();
    for ((name, map), (pinned_name, want)) in all.iter().zip(pinned) {
        assert_eq!(*name, pinned_name, "premise: the pins follow the maps");
        for y in 0..map.height() {
            for x in 0..map.width() {
                let got: Vec<ConvexBevel> = map.convex_bevels(x, y).bevels((x, y)).collect();
                let expected = independent_bevels_of(map, x, y);
                if got != expected {
                    failures.push(format!("{name} ({x}, {y}): {got:?}, expected {expected:?}"));
                }
            }
        }
        let got = census(map);
        println!("{name}: {got:?}");
        if got != want {
            failures.push(format!("{name}: census {got:?}, pinned {want:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// -------------------------------------------------------------------------------------------------
// T-BW1
// -------------------------------------------------------------------------------------------------

/// T-BW1 on `map`: for every bevel and radius, every lattice centre in the interior of the
/// bevel's half-cell quadrant closer than `r` to the toe (on the high side or beyond it) is in
/// contact or not standable, and every centre at least `r + 1/64` behind the toe and `r + 1/64`
/// from every other wall is free.
fn assert_no_disc_beyond_a_bevel(name: &str, map: &GameMap) {
    let mut pathfinder = Pathfinder::new(map);
    let bevels = independent_bevels(map);
    assert!(!bevels.is_empty(), "premise: {name} has bevels");
    let margin = SimScalar::from_raw(UNIT / DISC_LATTICE);
    let half = DISC_LATTICE / 2;
    let step = UNIT / DISC_LATTICE;
    let mut failures = Vec::new();
    let (mut refused, mut admitted) = (0_usize, 0_usize);
    for bevel in &bevels {
        let walls = walls_after_bevels(map, bevel.cell.0, bevel.cell.1, 2);
        let (cx, cy) = bevel_corner(bevel);
        for r in radii() {
            let clear = r + margin;
            for j in 1..half {
                for i in 1..half {
                    let p = raw_point(
                        (cx << 32) - i64::from(bevel.dir.0) * i * step,
                        (cy << 32) - i64::from(bevel.dir.1) * j * step,
                    );
                    let req = request(p, p, r);
                    let contact = pathfinder.wall_contact(map, &req, p).is_some();
                    let standable = pathfinder.segment_is_passable(map, &req, p, p);
                    if closer_than_behind_toe(bevel, p, r) {
                        refused += 1;
                        if !contact && standable {
                            failures.push(format!(
                                "{name} bevel {:?} {:?} r {}: {:?} stands free, {} raw (doubled) \
                                 past the line r behind the toe",
                                bevel.cell,
                                bevel.dir,
                                r.to_f32(),
                                to_f64(p),
                                toe_side_raw(bevel, p)
                            ));
                        }
                    } else if at_least_behind_toe(bevel, p, clear)
                        && walls
                            .iter()
                            .all(|&w| segment_distance(to_f64(p), w) >= f64::from(clear.to_f32()))
                    {
                        admitted += 1;
                        if contact || !standable {
                            failures.push(format!(
                                "{name} bevel {:?} {:?} r {}: {:?} keeps its radius from every \
                                 wall but contact {contact}, standable {standable}",
                                bevel.cell,
                                bevel.dir,
                                r.to_f32(),
                                to_f64(p)
                            ));
                        }
                    }
                }
            }
        }
    }
    println!(
        "{name}: {} bevels, {} radii, {refused} centres that must be refused, {admitted} that \
         must stand free, {} failures",
        bevels.len(),
        radii().len(),
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{name}: {} failures, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}

#[test]
fn no_disc_stands_beyond_a_bevel_bevel_fixture() {
    assert_no_disc_beyond_a_bevel("bevel_fixture", &bevel_fixture());
}

#[test]
fn no_disc_stands_beyond_a_bevel_showcase_canyon() {
    assert_no_disc_beyond_a_bevel("showcase_canyon", &showcase_canyon());
}

#[test]
fn no_disc_stands_beyond_a_bevel_default_arena() {
    assert_no_disc_beyond_a_bevel("default_arena", &arena::default_arena());
}

// -------------------------------------------------------------------------------------------------
// T-BW2 and T-BW3
// -------------------------------------------------------------------------------------------------

/// The sample point of cell `(x, y)` for a disc of radius `r`: the cell's centre (a bevelled
/// cell's centre lies `1/(2√2)` behind each of its toes), or, for a cut cell, the nearest point on
/// the `1/64` lattice along the diagonal from its centre that lies at least `r + 1/64` behind the
/// foot (as T-W2 samples it).
fn sample_point(map: &GameMap, x: u32, y: u32, r: SimScalar) -> SimVec2 {
    let centre = cell_centre(x, y);
    let Some(cut) = independent_cut_of(map, x, y) else {
        return centre;
    };
    let need = i128::from(r.raw()) * i128::from(DISC_LATTICE) + i128::from(UNIT);
    let step = UNIT / DISC_LATTICE;
    let mut m = 0_i64;
    while 2 * i128::from(m * UNIT) * i128::from(m * UNIT) < need * need {
        m += 1;
    }
    raw_point(
        centre.x.raw() - i64::from(cut.dir.0) * m * step,
        centre.y.raw() - i64::from(cut.dir.1) * m * step,
    )
}

/// The cells T-BW2 samples on `map`: every usable cell within one cell of a bevel, row by row.
fn sample_cells(map: &GameMap) -> Vec<(u32, u32)> {
    let mut cells = BTreeSet::new();
    for bevel in independent_bevels(map) {
        let (cx, cy) = (i64::from(bevel.cell.0), i64::from(bevel.cell.1));
        for j in cy - 1..=cy + 1 {
            for i in cx - 1..=cx + 1 {
                if usable(map, i, j) {
                    cells.insert((j as u32, i as u32));
                }
            }
        }
    }
    cells.into_iter().map(|(y, x)| (x, y)).collect()
}

/// The reachability classes of one map and radius: sample `k` is in class `classes[k]`, and the
/// disc fits at it when `fits[k]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReachabilityRecord {
    map: String,
    radius_raw: i64,
    cells: Vec<(u32, u32)>,
    classes: Vec<u32>,
    fits: Vec<bool>,
}

/// Whether a disc of radius `r` fits at `p`: no wall within `r`, and the segment predicate lets
/// it stand.
fn disc_fits(map: &GameMap, pathfinder: &mut Pathfinder, p: SimVec2, r: SimScalar) -> bool {
    let req = request(p, p, r);
    pathfinder.wall_contact(map, &req, p).is_none()
        && pathfinder.segment_is_passable(map, &req, p, p)
}

/// T-BW2's classes on `map` for radius `r`, and every funnel route found on the way. Only a
/// funnel route joins a class (a portal-midpoint fallback makes no claim about its legs; T-W2's
/// reasoning), so the classes do not depend on the order of the representatives.
fn reachability(
    name: &str,
    map: &GameMap,
    pathfinder: &mut Pathfinder,
    r: SimScalar,
) -> (ReachabilityRecord, Vec<Vec<SimVec2>>) {
    let cells = sample_cells(map);
    let mut representatives: Vec<SimVec2> = Vec::new();
    let mut classes = Vec::with_capacity(cells.len());
    let mut fits = Vec::with_capacity(cells.len());
    let mut routes = Vec::new();
    for &(x, y) in &cells {
        let p = sample_point(map, x, y, r);
        fits.push(disc_fits(map, pathfinder, p, r));
        let mut class = None;
        for (k, &rep) in representatives.iter().enumerate() {
            let req = request(p, rep, r);
            let fallbacks = pathfinder.mesh_funnel_fallbacks();
            if let Ok(route) = pathfinder.find_path_with_vision(map, &req) {
                if pathfinder.mesh_funnel_fallbacks() == fallbacks {
                    routes.push(route.waypoints);
                    class = Some(k);
                    break;
                }
            }
        }
        let class = class.unwrap_or_else(|| {
            representatives.push(p);
            representatives.len() - 1
        });
        classes.push(u32::try_from(class).expect("invariant: few classes"));
    }
    (
        ReachabilityRecord {
            map: name.to_owned(),
            radius_raw: r.raw(),
            cells,
            classes,
            fits,
        },
        routes,
    )
}

#[expect(
    clippy::many_single_char_names,
    reason = "points, radii and cells keep the plan's names"
)]
/// Whether the open disc of radius `r` round `p` meets some bevel's open triangle `T_V`: `p`
/// lies in it, or nearer than `r` to one of its three sides.
fn disc_meets_a_bevel_triangle(map: &GameMap, p: SimVec2, r: SimScalar) -> bool {
    let (q, rf) = (to_f64(p), f64::from(r.to_f32()));
    let (x, y) = ((p.x.raw() >> 32) as u32, (p.y.raw() >> 32) as u32);
    let mut near = Vec::new();
    for j in i64::from(y) - 2..=i64::from(y) + 2 {
        for i in i64::from(x) - 2..=i64::from(x) + 2 {
            if let (Ok(ui), Ok(uj)) = (u32::try_from(i), u32::try_from(j)) {
                if ui < map.width() && uj < map.height() {
                    near.extend(independent_bevels_of(map, ui, uj));
                }
            }
        }
    }
    near.iter().any(|bevel| {
        in_bevel_triangle(bevel, p)
            || bevel_triangle_sides(bevel)
                .into_iter()
                .any(|side| segment_distance(q, side) < rf)
    })
}

/// T-BW2 on `map`: between every two samples whose disc fits on both trees, a route exists
/// exactly when the record says one existed; a sample whose disc no longer fits must overlap
/// some `T_V`; no sample may newly fit. In record mode the record is written as it is.
fn assert_no_route_lost(name: &str, map: &GameMap) {
    let mut pathfinder = Pathfinder::new(map);
    let records: Vec<ReachabilityRecord> = radii()
        .into_iter()
        .map(|r| reachability(name, map, &mut pathfinder, r).0)
        .collect();
    let file = format!("convex_bevel_reachability_{name}.ron");
    if recording() {
        compare_or_record(&file, &records);
        return;
    }
    let recorded: Vec<ReachabilityRecord> = load_record(&file);
    assert_eq!(
        recorded.len(),
        records.len(),
        "{file}: one record per radius"
    );
    let mut failures = Vec::new();
    for (base, now) in recorded.iter().zip(&records) {
        assert_eq!(
            (base.radius_raw, &base.cells),
            (now.radius_raw, &now.cells),
            "{file}: the same radius and samples"
        );
        let r = SimScalar::from_raw(now.radius_raw);
        let n = now.cells.len();
        let mut unseated = 0_usize;
        for (k, &(x, y)) in now.cells.iter().enumerate() {
            match (base.fits[k], now.fits[k]) {
                (true, false) => {
                    unseated += 1;
                    if !disc_meets_a_bevel_triangle(map, sample_point(map, x, y, r), r) {
                        failures.push(format!(
                            "{name} r {}: the disc at {:?} no longer fits, though it reaches no \
                             bevel triangle",
                            r.to_f32(),
                            (x, y)
                        ));
                    }
                }
                (false, true) => failures.push(format!(
                    "{name} r {}: the disc at {:?} fits now and did not on the record's base",
                    r.to_f32(),
                    (x, y)
                )),
                _ => {}
            }
        }
        let fits_on_both = |k: usize| base.fits[k] && now.fits[k];
        for i in 0..n {
            for j in i + 1..n {
                let (was, is) = (
                    base.classes[i] == base.classes[j],
                    now.classes[i] == now.classes[j],
                );
                if fits_on_both(i) && fits_on_both(j) && was != is {
                    failures.push(format!(
                        "{name} r {}: {:?} and {:?} {} a route",
                        r.to_f32(),
                        now.cells[i],
                        now.cells[j],
                        if was { "lost" } else { "gained" }
                    ));
                }
            }
        }
        println!(
            "{name} r {}: {} samples in {} classes, {} where the disc fits on both; {} whose disc \
             the bevels unseated",
            r.to_f32(),
            n,
            now.classes.iter().max().map_or(0, |m| m + 1),
            (0..n).filter(|&k| fits_on_both(k)).count(),
            unseated
        );
    }
    assert!(
        failures.is_empty(),
        "{} pairs differ from the record, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}

#[test]
fn no_route_lost_at_bevels_bevel_fixture() {
    assert_no_route_lost("bevel_fixture", &bevel_fixture());
}

#[test]
fn no_route_lost_at_bevels_showcase_canyon() {
    assert_no_route_lost("showcase_canyon", &showcase_canyon());
}

#[test]
fn no_route_lost_at_bevels_default_arena() {
    assert_no_route_lost("default_arena", &arena::default_arena());
}

/// T-BW3's goal in `T_V`: an eighth of a cell from `C` along the bevel's diagonal.
fn bevel_goal(bevel: &ConvexBevel) -> SimVec2 {
    let c = bevel_corner_point(bevel);
    let eighth = UNIT / 8;
    raw_point(
        c.x.raw() - i64::from(bevel.dir.0) * eighth,
        c.y.raw() - i64::from(bevel.dir.1) * eighth,
    )
}

/// A cell behind `bevel` on its level: the first of `X − (dx, dy)`, `X − (dx, 0)` and
/// `X − (0, dy)` that is usable, of `X`'s level and neither bevelled nor cut.
fn behind_cell(map: &GameMap, bevel: &ConvexBevel) -> Option<(u32, u32)> {
    let (x, y) = (i64::from(bevel.cell.0), i64::from(bevel.cell.1));
    let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
    let level = map.cell(bevel.cell.0, bevel.cell.1).ok()?.cliff_level;
    [(x - dx, y - dy), (x - dx, y), (x, y - dy)]
        .into_iter()
        .filter(|&(i, j)| usable(map, i, j))
        .map(|(i, j)| (i as u32, j as u32))
        .find(|&(i, j)| {
            map.cell(i, j).is_ok_and(|c| c.cliff_level == level)
                && map.convex_bevels(i, j).is_empty()
                && map.diagonal_cut(i, j).is_none()
        })
}

/// T-BW3: every funnel route T-BW2 finds passes `segment_is_passable` leg by leg (legs from a
/// point where the disc does not fit are exempt, as in T-W3), and the nearest reachable point to
/// a goal in `T_V`, from a cell behind the bevel, is no point of the bevel's quadrant closer
/// than the radius to the toe.
#[test]
fn routes_and_contact_agree_on_bevels() {
    let mut failures = Vec::new();
    for (name, map) in maps() {
        let mut pathfinder = Pathfinder::new(&map);
        let mut legs = 0_usize;
        for r in radii() {
            let (_, routes) = reachability(name, &map, &mut pathfinder, r);
            for route in routes {
                for leg in route.windows(2) {
                    if !disc_fits(&map, &mut pathfinder, leg[0], r) {
                        continue;
                    }
                    legs += 1;
                    let req = request(leg[0], leg[1], r);
                    if !pathfinder.segment_is_passable(&map, &req, leg[0], leg[1]) {
                        failures.push(format!(
                            "{name} r {}: leg {:?} -> {:?} is not passable",
                            r.to_f32(),
                            to_f64(leg[0]),
                            to_f64(leg[1])
                        ));
                    }
                }
            }
        }
        let mut goals = 0_usize;
        for bevel in independent_bevels(&map) {
            let goal = bevel_goal(&bevel);
            assert!(
                in_bevel_triangle(&bevel, goal),
                "premise: the goal lies in T_V"
            );
            // `nearest_reachable_point` answers `None` from the goal's own cell, so the start is
            // a cell behind the bevel on its level (a one-cell pillar has none and is skipped).
            let Some(start) = behind_cell(&map, &bevel) else {
                continue;
            };
            for r in radii() {
                goals += 1;
                let req = request(cell_centre(start.0, start.1), goal, r);
                match pathfinder.nearest_reachable_point(&map, &req) {
                    Ok(Some(p))
                        if in_corner_quadrant(&bevel, p)
                            && closer_than_behind_toe(&bevel, p, r) =>
                    {
                        failures.push(format!(
                            "{name} bevel {:?} {:?} r {}: the nearest reachable point {:?} is \
                             closer than r behind the toe",
                            bevel.cell,
                            bevel.dir,
                            r.to_f32(),
                            to_f64(p)
                        ));
                    }
                    Ok(_) => {}
                    Err(e) => failures.push(format!(
                        "{name} bevel {:?} r {}: nearest reachable point failed: {e}",
                        bevel.cell,
                        r.to_f32()
                    )),
                }
            }
        }
        println!("{name}: {legs} legs, {goals} goals in bevel triangles");
    }
    assert!(
        failures.is_empty(),
        "{} failures, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}

// -------------------------------------------------------------------------------------------------
// T-BM1, T-BM2 and T-BL
// -------------------------------------------------------------------------------------------------

/// The unit diagonal lattice edges (quarter cells) of every cut's foot and every bevel's toe on
/// `map`, by the independent rules.
fn diagonal_wall_edges(map: &GameMap) -> BTreeSet<((i32, i32), (i32, i32))> {
    let mut edges = BTreeSet::new();
    let mut chain = |a: (i32, i32), b: (i32, i32)| {
        let step = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let mut p = a;
        while p != b {
            let q = (p.0 + step.0, p.1 + step.1);
            edges.insert((p.min(q), p.max(q)));
            p = q;
        }
    };
    for cut in independent_cuts(map) {
        let c = (
            4 * (cut.cell.0 as i32 + i32::from(cut.dir.0 > 0)),
            4 * (cut.cell.1 as i32 + i32::from(cut.dir.1 > 0)),
        );
        chain(
            (c.0 - 4 * i32::from(cut.dir.0), c.1),
            (c.0, c.1 - 4 * i32::from(cut.dir.1)),
        );
    }
    for bevel in independent_bevels(map) {
        let (cx, cy) = bevel_corner(&bevel);
        let c = (4 * cx as i32, 4 * cy as i32);
        chain(
            (c.0, c.1 - 2 * i32::from(bevel.dir.1)),
            (c.0 - 2 * i32::from(bevel.dir.0), c.1),
        );
    }
    edges
}

/// The kind `main`'s rule gives a triangle whose centroid lies in cell `(cx, cy)` beyond no foot
/// and no toe, with `(sx, sy)` three times the centroid in lattice units: a node's or a
/// structure's cell carries its occupant where the centroid lies inside the occupant's shape (plan
/// `2026-11-18-contour-footprints` D-4; a chamfered corner of the cell is open ground), a usable
/// cell is open, any other is blocked. Compared by variant (the occupant's id is the mesh's
/// business).
fn expected_kind(map: &GameMap, (cx, cy): (u32, u32), (sx, sy): (i64, i64)) -> &'static str {
    let cell = map.cell(cx, cy).expect("the centroid lies on the map");
    let in_node = cell.occupying_resource.is_some_and(|node| {
        map.resources()
            .get(node.0 as usize)
            .and_then(|r| r.placed)
            .is_some_and(|placed| placed.footprint.contains_open_scaled(sx, sy, 3))
    });
    let in_structure = cell
        .occupying_structure
        .and_then(|id| map.structures().get(&id))
        .is_some_and(|placed| placed.footprint().contains_open_scaled(sx, sy, 3));
    if in_node {
        "Resource"
    } else if in_structure {
        "Structure"
    } else if usable(map, i64::from(cx), i64::from(cy)) {
        "Open"
    } else {
        "Blocked"
    }
}

/// The variant name of `kind`.
fn kind_name(kind: TriangleKind) -> &'static str {
    match kind {
        TriangleKind::Blocked => "Blocked",
        TriangleKind::Open => "Open",
        TriangleKind::Structure(_) => "Structure",
        TriangleKind::Resource(_) => "Resource",
    }
}

/// T-BM1's checks of `mesh` on `map`: diagonal wall runs are exactly the feet and toes, every
/// triangle beyond a foot or a toe is blocked, and every other triangle's label is `main`'s.
fn mesh_failures(name: &str, map: &GameMap, mesh: &NavMesh) -> Vec<String> {
    let walls = diagonal_wall_edges(map);
    let mut failures = Vec::new();
    let mut covered = BTreeSet::new();
    for run in mesh.constraint_runs() {
        let (from, to) = ((run.from.x, run.from.y), (run.to.x, run.to.y));
        if from.0 == to.0 || from.1 == to.1 || run.kind != EdgeKind::Wall {
            continue;
        }
        let step = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
        let mut p = from;
        while p != to {
            let q = (p.0 + step.0, p.1 + step.1);
            let edge = (p.min(q), p.max(q));
            if walls.contains(&edge) {
                covered.insert(edge);
            } else if !structure_edge(map, edge) {
                failures.push(format!(
                    "{name}: diagonal wall edge {edge:?} lies on no foot, toe or footprint"
                ));
            }
            p = q;
        }
    }
    for edge in walls.difference(&covered) {
        failures.push(format!("{name}: foot or toe edge {edge:?} is not a wall"));
    }
    let cuts: BTreeMap<(u32, u32), _> = independent_cuts(map)
        .into_iter()
        .map(|c| (c.cell, c))
        .collect();
    for t in 0..mesh.triangle_count() as u32 {
        let [a, b, c] = mesh.triangle_vertices(t).map(|v| mesh.vertex(v));
        let (sx, sy) = (i64::from(a.x + b.x + c.x), i64::from(a.y + b.y + c.y));
        let centroid = raw_point((sx << 30) / 3, (sy << 30) / 3);
        let (cx, cy) = (sx.div_euclid(12) as u32, sy.div_euclid(12) as u32);
        let beyond_foot = cuts
            .get(&(cx, cy))
            .is_some_and(|cut| in_outer_triangle(cut, centroid));
        let beyond_toe = in_some_bevel_triangle(map, centroid);
        let label = mesh.label(t);
        let want = if beyond_foot || beyond_toe {
            "Blocked"
        } else {
            expected_kind(map, (cx, cy), (sx, sy))
        };
        if kind_name(label.kind) != want {
            failures.push(format!(
                "{name}: triangle {t} (centroid {:?}, cell ({cx}, {cy})): {:?}, expected {want}{}",
                to_f64(centroid),
                label.kind,
                if beyond_toe { " (beyond a toe)" } else { "" }
            ));
        }
    }
    failures
}

/// Whether the unit lattice edge `edge` lies on the outline of a structure or node placed on
/// `map` (its cells are occupied on both sides' cell).
fn structure_edge(map: &GameMap, edge: ((i32, i32), (i32, i32))) -> bool {
    let (mx, my) = (edge.0 .0 + edge.1 .0, edge.0 .1 + edge.1 .1);
    let (x, y) = ((mx / 8) as u32, (my / 8) as u32);
    map.cell(x, y)
        .is_ok_and(|c| c.occupying_structure.is_some() || c.occupying_resource.is_some())
}

/// T-BM1 on the bevel fixture and both shipped maps.
#[test]
fn bevels_are_walls_and_beyond_is_blocked() {
    let mut failures = Vec::new();
    for (name, map) in maps() {
        let mesh = NavMesh::build(&map).expect("the map builds a mesh");
        let found = mesh_failures(name, &map, &mesh);
        println!(
            "{name}: {} bevels, {} triangles, {} failures",
            independent_bevels(&map).len(),
            mesh.triangle_count(),
            found.len()
        );
        failures.extend(found);
    }
    assert!(
        failures.is_empty(),
        "{} failures, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}

/// The four corner cells of a footprint plateau of the bevel fixture and their bevel directions.
fn plateau_corners((x0, y0, side): (u32, u32, u32)) -> [((u32, u32), (i8, i8)); 4] {
    let far = side - 1;
    [
        ((x0, y0), (-1, -1)),
        ((x0 + far, y0), (1, -1)),
        ((x0, y0 + far), (-1, 1)),
        ((x0 + far, y0 + far), (1, 1)),
    ]
}

/// The top-left cell of footprint `f`'s cells covering corner cell `cell` of the plateau, flush
/// with the plateau's two edges at that corner.
fn flush_site(f: &ShippedFootprint, cell: (u32, u32), dir: (i8, i8)) -> (u32, u32) {
    let x = if dir.0 > 0 {
        cell.0 + 1 - u32::from(f.width)
    } else {
        cell.0
    };
    let y = if dir.1 > 0 {
        cell.1 + 1 - u32::from(f.height)
    } else {
        cell.1
    };
    (x, y)
}

/// `map` with footprint `f` placed with its cells' minimum corner at `site`: a structure through
/// `GameMap::place_structure`, a node through `GameMap::place_resource_footprints`.
fn with_footprint(
    map: &GameMap,
    f: &ShippedFootprint,
    site: (u32, u32),
) -> Result<GameMap, MapError> {
    match f.resource {
        None => {
            let mut placed = map.clone();
            placed.place_structure(
                EntityId(9_000),
                site,
                StructureFootprint {
                    width: f.width,
                    height: f.height,
                    shape: f.shape,
                },
            )?;
            Ok(placed)
        }
        Some((kind, offset)) => {
            let anchor = (
                (i64::from(site.0) - i64::from(offset.0)) as u32,
                (i64::from(site.1) - i64::from(offset.1)) as u32,
            );
            let half = |v: u32| SimScalar::from_raw((i64::from(v) << 32) + (1 << 31));
            let node = ResourceNode {
                pos: SimVec2::new(half(anchor.0), half(anchor.1)),
                kind,
                remaining: 1_500,
                cell: anchor,
                placed: None,
            };
            let cells: Vec<MapCell> = (0..map.height())
                .flat_map(|j| (0..map.width()).map(move |i| (i, j)))
                .map(|(i, j)| map.cell(i, j).expect("the cell lies on the map").clone())
                .collect();
            let mut placed =
                GameMap::from_cells(map.width(), map.height(), cells, vec![node], Vec::new())?;
            let table = ResourceFootprints::new(vec![(
                kind,
                ResourceFootprint {
                    cells: (offset.0, offset.1, f.width, f.height),
                    shape: f.shape,
                    remove_when_empty: true,
                },
            )]);
            placed.place_resource_footprints(&table)?;
            Ok(placed)
        }
    }
}

/// One placement of T-BM2 and T-BP1: the footprint, the bevelled corner cell and its direction,
/// and the footprint's site (the minimum corner of its cells).
type Placement = (ShippedFootprint, (u32, u32), (i8, i8), (u32, u32));

/// Every placement T-BM2 and T-BP1 try: each shipped footprint flush in each corner of each
/// footprint plateau of the bevel fixture, over the bevelled corner cell.
fn footprint_placements() -> Vec<Placement> {
    let mut placements = Vec::new();
    for f in shipped_footprints() {
        for plateau in FOOTPRINT_PLATEAUS {
            for (cell, dir) in plateau_corners(plateau) {
                placements.push((f, cell, dir, flush_site(&f, cell, dir)));
            }
        }
    }
    placements
}

/// T-BM2: every shipped footprint shape placed over each corner orientation of a bevelled cell
/// builds a mesh whose labels are T-BM1's, and a constructed outline with a diagonal across a toe
/// is refused with `DiagonalCliff`.
#[test]
fn footprints_on_bevelled_cells_build_a_mesh() {
    let map = bevel_fixture();
    let mut failures = Vec::new();
    let mut built = 0_usize;
    for (f, cell, dir, site) in footprint_placements() {
        assert!(
            map.convex_bevels(cell.0, cell.1).contains(dir),
            "premise: the plateau corner {cell:?} is bevelled towards {dir:?}"
        );
        let placed = match with_footprint(&map, &f, site) {
            Ok(placed) => placed,
            Err(e) => {
                failures.push(format!("{f:?} at {site:?} over {cell:?}: refused: {e}"));
                continue;
            }
        };
        match NavMesh::build(&placed) {
            Ok(mesh) => {
                built += 1;
                failures.extend(mesh_failures(&format!("{f:?} at {site:?}"), &placed, &mesh));
            }
            Err(e) => failures.push(format!("{f:?} at {site:?}: the mesh fails: {e}")),
        }
    }
    // Two 1x1 outlines over the corner cell of the first plateau towards (-1, -1), in quarter
    // cells from the cell's centre. The first, the triangle (0, 0), (-2, -2), (0, -2), runs from
    // the cell's centre to C and meets the toe at its middle lattice point, which Lemma L-4 makes
    // a vertex: it is admitted and builds a mesh with T-BM1's labels. The second,
    // (0, 0), (-1, 0), (-2, -1), (-2, -2), (0, -2), has the unit edge (-1, 0) -> (-2, -1), the
    // perpendicular diagonal of the quarter square of the toe's edge from B: the one crossing the
    // mesh cannot take, refused with `DiagonalCliff`.
    let (cell, dir) = plateau_corners(FOOTPRINT_PLATEAUS[0])[0];
    assert_eq!(dir, (-1, -1), "premise: the first corner faces (-1, -1)");
    let outline = |vertices: &[(i16, i16)]| StructureFootprint {
        width: 1,
        height: 1,
        shape: FootprintShape::Outline(
            QuarterOutline::new(vertices).expect("invariant: the vertices fit"),
        ),
    };
    let mut through = map.clone();
    match through.place_structure(EntityId(9_001), cell, outline(&[(0, 0), (-2, -2), (0, -2)])) {
        Ok(()) => match NavMesh::build(&through) {
            Ok(mesh) => {
                built += 1;
                failures.extend(mesh_failures(
                    "outline through the toe's middle",
                    &through,
                    &mesh,
                ));
            }
            Err(e) => failures.push(format!("outline through the toe's middle: mesh fails: {e}")),
        },
        Err(e) => failures.push(format!("outline through the toe's middle: refused: {e}")),
    }
    let mut refused = map.clone();
    let outcome = refused.place_structure(
        EntityId(9_002),
        cell,
        outline(&[(0, 0), (-1, 0), (-2, -1), (-2, -2), (0, -2)]),
    );
    println!("an outline crossing the toe of {cell:?} {dir:?}: {outcome:?}");
    match outcome {
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::DiagonalCliff,
            ..
        }) => {}
        other => failures.push(format!(
            "an outline crossing the toe of {cell:?} {dir:?}: {other:?}, expected DiagonalCliff"
        )),
    }
    println!(
        "{built} placements built a mesh, {} failures",
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} failures, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}

/// The lane cuts of one map, as recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LaneRecord {
    map: String,
    /// `(obstacle, x, bottom, top, below)` of every cut, in order.
    cuts: Vec<(u32, i32, i32, i32, Option<u32>)>,
}

/// T-BL (guard): `LaneCuts::build` on the bevel fixture and both shipped maps equals the record.
#[test]
fn lane_cuts_ignore_bevels() {
    let records: Vec<LaneRecord> = maps()
        .into_iter()
        .map(|(name, map)| LaneRecord {
            map: name.to_owned(),
            cuts: LaneCuts::build(&map)
                .cuts()
                .iter()
                .map(|c| (c.obstacle, c.x, c.bottom, c.top, c.below))
                .collect(),
        })
        .collect();
    compare_or_record("convex_bevel_lanes.ron", &records);
}

// -------------------------------------------------------------------------------------------------
// T-BT1
// -------------------------------------------------------------------------------------------------

/// T-BT1: a segment from the bevelled cell's centre that ends in `T_V`, the reverse, and the
/// stationary segment in `T_V` are not connected.
#[test]
fn segments_ending_beyond_a_bevel_are_not_connected() {
    let mut failures = Vec::new();
    let mut tried = 0_usize;
    for (name, map) in maps() {
        for bevel in independent_bevels(&map) {
            let from = cell_centre(bevel.cell.0, bevel.cell.1);
            let inside = bevel_goal(&bevel);
            for (a, b) in [(from, inside), (inside, from), (inside, inside)] {
                tried += 1;
                if map.ground_segment_is_connected(a, b, |_, _| true) {
                    failures.push(format!(
                        "{name} bevel {:?} {:?}: {:?} -> {:?} ends in T_V but is connected",
                        bevel.cell,
                        bevel.dir,
                        to_f64(a),
                        to_f64(b)
                    ));
                }
            }
        }
    }
    println!("{tried} segments, {} connected", failures.len());
    assert!(
        failures.is_empty(),
        "{} failures, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}

/// The answers of `ground_segment_is_connected` on one map between legal points round its bevels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SegmentRecord {
    map: String,
    pairs: u64,
    connected: u64,
    /// FNV-1a over the answers in order, one byte each.
    digest: u64,
}

/// The legal points round `bevel` on the quarter lattice of its dual cell's 2x2 block (`C` ± one
/// cell): points on the map in no bevel triangle and no cut's outer triangle (a point on a toe or
/// a foot is legal).
fn legal_points(map: &GameMap, bevel: &ConvexBevel) -> Vec<SimVec2> {
    let quarter = UNIT / 4;
    let (cx, cy) = bevel_corner(bevel);
    let mut points = Vec::new();
    for j in -4..=4_i64 {
        for i in -4..=4_i64 {
            let (px, py) = ((cx << 32) + i * quarter, (cy << 32) + j * quarter);
            let off_map = px < 0
                || py < 0
                || px >= i64::from(map.width()) << 32
                || py >= i64::from(map.height()) << 32;
            if off_map {
                continue;
            }
            let p = raw_point(px, py);
            let in_a_cut = [-1_i64, 0]
                .into_iter()
                .flat_map(|b| [-1_i64, 0].map(move |a| (a, b)))
                .filter_map(|(a, b)| {
                    let x = u32::try_from((px >> 32) + a).ok()?;
                    let y = u32::try_from((py >> 32) + b).ok()?;
                    independent_cut_of(map, x, y)
                })
                .any(|cut| in_outer_triangle(&cut, p));
            if !in_a_cut && !in_some_bevel_triangle(map, p) {
                points.push(p);
            }
        }
    }
    points
}

/// T-BT1, the guard half: between legal points round every bevel, `ground_segment_is_connected`
/// answers as on `main`, by the record (L-1′: such a segment meets a bevel triangle only by
/// crossing a cliff edge or passing through `C`, which the cell rule refuses already).
#[test]
fn segments_between_legal_points_at_bevels_answer_as_on_main() {
    let mut records = Vec::new();
    for (name, map) in maps() {
        let (mut pairs, mut connected) = (0_u64, 0_u64);
        let mut digest = 0xcbf2_9ce4_8422_2325_u64;
        for bevel in independent_bevels(&map) {
            let points = legal_points(&map, &bevel);
            for &a in &points {
                for &b in &points {
                    let answer = map.ground_segment_is_connected(a, b, |_, _| true);
                    pairs += 1;
                    connected += u64::from(answer);
                    digest = (digest ^ u64::from(answer)).wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
        println!("{name}: {pairs} segments, {connected} connected");
        records.push(SegmentRecord {
            map: name.to_owned(),
            pairs,
            connected,
            digest,
        });
    }
    compare_or_record("convex_bevel_segments.ron", &records);
}

// -------------------------------------------------------------------------------------------------
// T-BP1
// -------------------------------------------------------------------------------------------------

/// T-BP1 (guard): structures and resource nodes may cover bevelled cells (A3.10). Every shipped
/// box footprint placed flush over a bevelled plateau corner of the bevel fixture is admitted, and
/// a canyon watchtower moved onto a bevelled ground cell adds no validation error; both shipped
/// maps validate clean.
#[test]
fn structures_and_nodes_may_cover_bevelled_cells() {
    let map = bevel_fixture();
    let mut failures = Vec::new();
    let mut admitted = 0_usize;
    for (f, cell, dir, site) in footprint_placements() {
        if !matches!(f.shape, FootprintShape::Box { .. }) {
            continue;
        }
        assert!(
            map.convex_bevels(cell.0, cell.1).contains(dir),
            "premise: the plateau corner {cell:?} is bevelled towards {dir:?}"
        );
        match with_footprint(&map, &f, site) {
            Ok(_) => admitted += 1,
            Err(e) => failures.push(format!("{f:?} at {site:?} over {cell:?}: refused: {e}")),
        }
    }
    for file in [arena::SHOWCASE_CANYON_FILE, arena::DEFAULT_ARENA_FILE] {
        let doc = arena::load_document(file);
        let errors = sim_map::validate_map(&doc).errors;
        if !errors.is_empty() {
            failures.push(format!("{file}: {} validation errors", errors.len()));
        }
    }
    let mut doc = arena::load_document(arena::SHOWCASE_CANYON_FILE);
    let canyon = doc.to_game_map().expect("the canyon converts");
    let base = sim_map::validate_map(&doc).errors.len();
    let tower_level = doc
        .watchtowers
        .first()
        .and_then(|t| canyon.cell(t.cell.0, t.cell.1).ok())
        .map(|c| c.cliff_level)
        .expect("premise: the canyon has a watchtower on the map");
    // A bevelled cell of the tower's level away from the map's border.
    let target = independent_bevels(&canyon)
        .into_iter()
        .map(|b| b.cell)
        .find(|&(x, y)| {
            x > 0
                && y > 0
                && x + 1 < canyon.width()
                && y + 1 < canyon.height()
                && canyon
                    .cell(x, y)
                    .is_ok_and(|c| c.cliff_level == tower_level)
                && usable(&canyon, i64::from(x), i64::from(y))
        })
        .expect("premise: the canyon has a bevelled cell at the tower's level");
    if let Some(tower) = doc.watchtowers.first_mut() {
        tower.cell = target;
    }
    let errors = sim_map::validate_map(&doc).errors;
    if errors.len() > base {
        failures.push(format!(
            "a watchtower on bevelled cell {target:?} adds validation errors: {errors:?}"
        ));
    }
    println!("{admitted} box footprints admitted over bevelled corners; watchtower at {target:?}");
    assert!(admitted > 0, "premise: some box footprint was tried");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The fixture's premise: it builds a navigation mesh, and the corner whose dual cell holds a
/// ramp corner is excluded.
#[test]
fn the_bevel_fixture_builds_a_mesh() {
    let map = bevel_fixture();
    assert!(
        NavMesh::build(&map).is_ok(),
        "the bevel fixture builds a mesh"
    );
    assert!(
        ramp_excluded_corners(&map).contains(&((23, 9), (1, 1))),
        "premise: the corner (23, 9) towards (1, 1) has a ramp in its dual cell"
    );
    assert!(!map.convex_bevels(23, 9).contains((1, 1)));
}

// -------------------------------------------------------------------------------------------------
// T-BM3 (Amendment 4, A4.2, Lemma L-6)
// -------------------------------------------------------------------------------------------------

/// One triangle of a recorded mesh: its vertices in the mesh's counter-clockwise order (lattice
/// units), the kinds of the edges opposite them, and its label's variant.
type RecordedTriangle = ([(i32, i32); 3], [String; 3], String);

/// The triangles of one map's mesh, as recorded on the base commit (`main`, before the bevels).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CavityRecord {
    map: String,
    triangles: Vec<RecordedTriangle>,
}

/// The maps T-BM3 covers: the bevel fixture, both shipped maps, a 48 × 48 open map, and the
/// 48 × 48 map of twelve seeded 5.0.14 contours of `sim_core`'s route-check property
/// (`movement::locomotion::tests::partly_known_contours`, rebuilt here from the same seed).
fn cavity_maps() -> Vec<(&'static str, GameMap)> {
    let open = GameMap::new(48, 48, MapCell::default_ground(sim_map::CliffLevel(0)))
        .expect("a 48 x 48 map");
    let mut maps: Vec<(&'static str, GameMap)> = maps().into_iter().collect();
    maps.push(("open_48", open));
    maps.push(("property_contours_48", property_contours()));
    maps
}

/// The 48 × 48 map of the route-check property of WP-K: twelve contour structures drawn from
/// `ChaCha8Rng` seeded `0x0B_0263`, in the property's order and ranges.
fn property_contours() -> GameMap {
    use rand::{Rng, SeedableRng};
    const CONTOURS: [(u8, u16, u16); 5] = [(5, 10, 6), (3, 6, 2), (3, 6, 3), (2, 4, 2), (2, 2, 1)];
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x0B_0263);
    let mut map = GameMap::new(48, 48, MapCell::default_ground(sim_map::CliffLevel(0)))
        .expect("a 48 x 48 map");
    let mut placed = 0_u32;
    for index in 0..12_u32 {
        let (size, half, chamfer) = CONTOURS[rng.gen_range::<u32, _>(0..5) as usize];
        let footprint = StructureFootprint {
            width: size,
            height: size,
            shape: FootprintShape::Box {
                half_width_q: half,
                half_height_q: half,
                chamfer_q: chamfer,
            },
        };
        let cell = (
            rng.gen_range::<u32, _>(2..40),
            rng.gen_range::<u32, _>(2..40),
        );
        placed += u32::from(
            map.place_structure(EntityId(9_400 + index), cell, footprint)
                .is_ok(),
        );
    }
    assert!(
        placed >= 8,
        "premise: the property's layout places {placed} structures"
    );
    map
}

/// The triangles of `mesh`, recorded.
fn recorded_triangles(mesh: &NavMesh) -> Vec<RecordedTriangle> {
    (0..mesh.triangle_count() as u32)
        .map(|t| {
            let v = mesh.triangle_vertices(t).map(|v| {
                let p = mesh.vertex(v);
                (p.x, p.y)
            });
            let kinds = mesh.edge_kinds(t).map(|k| format!("{k:?}"));
            (v, kinds, kind_name(mesh.label(t).kind).to_owned())
        })
        .collect()
}

/// A lattice edge by its two ends, the smaller first.
type LatticeEdge = ((i32, i32), (i32, i32));

/// A triangle's vertex set, sorted: the key two meshes share a triangle by.
fn triangle_key(t: &RecordedTriangle) -> [(i32, i32); 3] {
    let mut v = t.0;
    v.sort_unstable();
    v
}

/// Orientation of `c` against the line `a → b`, exact: positive for a left turn.
fn orient(a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> i64 {
    let (abx, aby) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
    let (acx, acy) = (i64::from(c.0 - a.0), i64::from(c.1 - a.1));
    abx * acy - aby * acx
}

/// Whether `d` lies strictly inside the circumcircle of the counter-clockwise triangle `t`.
fn in_circumcircle(t: [(i32, i32); 3], d: (i32, i32)) -> bool {
    let row = |p: (i32, i32)| {
        let (dx, dy) = (i128::from(p.0 - d.0), i128::from(p.1 - d.1));
        (dx, dy, dx * dx + dy * dy)
    };
    let ((ax, ay, aa), (bx, by, bb), (cx, cy, cc)) = (row(t[0]), row(t[1]), row(t[2]));
    aa * (bx * cy - by * cx) - bb * (ax * cy - ay * cx) + cc * (ax * by - ay * bx) > 0
}

/// Whether `p` lies in the closed counter-clockwise triangle `t`.
fn in_closed_triangle(t: [(i32, i32); 3], p: (i32, i32)) -> bool {
    (0..3).all(|k| orient(t[k], t[(k + 1) % 3], p) >= 0)
}

/// Whether the open segment `a → b` meets the open interior of the counter-clockwise triangle `t`:
/// no edge line of `t` has both ends on its outer closed side, and the segment's line does not
/// have all three vertices on one closed side.
fn segment_crosses_triangle(t: [(i32, i32); 3], a: (i32, i32), b: (i32, i32)) -> bool {
    let separated_by_edge = (0..3)
        .any(|k| orient(t[k], t[(k + 1) % 3], a) <= 0 && orient(t[k], t[(k + 1) % 3], b) <= 0);
    let sides = t.map(|v| orient(a, b, v));
    let separated_by_segment = sides.iter().all(|&s| s >= 0) || sides.iter().all(|&s| s <= 0);
    !separated_by_edge && !separated_by_segment
}

/// Twice the area of a counter-clockwise triangle, in squared lattice units.
fn twice_area(t: [(i32, i32); 3]) -> i64 {
    orient(t[0], t[1], t[2])
}

/// The set `R` of Lemma L-6 on the recorded mesh `m`: the triangles in the constrained cavity of
/// some toe end (reached from a triangle whose closure holds the point across `Free` edges only,
/// each with the point strictly inside its circumcircle), and the triangles some toe crosses.
fn cavity_set(m: &[RecordedTriangle], bevels: &[ConvexBevel]) -> BTreeSet<usize> {
    // Adjacency by shared edge.
    let mut by_edge: BTreeMap<LatticeEdge, Vec<(usize, usize)>> = BTreeMap::new();
    for (i, t) in m.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t.0[(k + 1) % 3], t.0[(k + 2) % 3]);
            by_edge
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push((i, k));
        }
    }
    let neighbour = |i: usize, k: usize| {
        let t = &m[i].0;
        let (a, b) = (t[(k + 1) % 3], t[(k + 2) % 3]);
        by_edge[&(a.min(b), a.max(b))]
            .iter()
            .find(|&&(j, _)| j != i)
            .map(|&(j, _)| j)
    };
    let mut set = BTreeSet::new();
    for bevel in bevels {
        let (cx, cy) = bevel.corner();
        let (cx, cy) = (4 * cx as i32, 4 * cy as i32);
        let (dx, dy) = (i32::from(bevel.dir.0), i32::from(bevel.dir.1));
        let (b, l) = ((cx, cy - 2 * dy), (cx - 2 * dx, cy));
        for p in [b, l] {
            let mut stack: Vec<usize> = (0..m.len())
                .filter(|&i| in_closed_triangle(m[i].0, p))
                .collect();
            let mut seen: BTreeSet<usize> = stack.iter().copied().collect();
            while let Some(i) = stack.pop() {
                set.insert(i);
                for k in 0..3 {
                    if m[i].1[k] != "Free" {
                        continue;
                    }
                    if let Some(j) = neighbour(i, k) {
                        if !seen.contains(&j) && in_circumcircle(m[j].0, p) {
                            seen.insert(j);
                            stack.push(j);
                        }
                    }
                }
            }
        }
        for (i, t) in m.iter().enumerate() {
            if segment_crosses_triangle(t.0, b, l) {
                set.insert(i);
            }
        }
    }
    set
}

/// T-BM3 (guard, A4.2 Lemma L-6): on every map it covers, the bevels change only their cavities.
/// Every triangle of `main`'s mesh outside `R` is a triangle of the bevelled mesh with the same
/// label, and the bevelled mesh's other triangles cover exactly `R`'s area.
#[test]
fn the_bevels_change_only_their_cavities() {
    let current: Vec<CavityRecord> = cavity_maps()
        .into_iter()
        .map(|(name, map)| CavityRecord {
            map: name.to_owned(),
            triangles: recorded_triangles(&NavMesh::build(&map).expect("the map builds a mesh")),
        })
        .collect();
    if recording() {
        compare_or_record("convex_bevel_cavities.ron", &current);
        return;
    }
    let recorded: Vec<CavityRecord> = load_record("convex_bevel_cavities.ron");
    let mut failures = Vec::new();
    for ((name, map), (main, now)) in cavity_maps().into_iter().zip(recorded.iter().zip(&current)) {
        assert_eq!(main.map, name, "the record's maps in order");
        let bevels = independent_bevels(&map);
        let r = cavity_set(&main.triangles, &bevels);
        let now_keys: BTreeMap<[(i32, i32); 3], &RecordedTriangle> =
            now.triangles.iter().map(|t| (triangle_key(t), t)).collect();
        let mut kept = BTreeSet::new();
        for (i, t) in main.triangles.iter().enumerate() {
            if r.contains(&i) {
                continue;
            }
            match now_keys.get(&triangle_key(t)) {
                Some(n) if n.2 == t.2 => {
                    kept.insert(triangle_key(t));
                }
                Some(n) => failures.push(format!(
                    "{name}: triangle {:?} outside R relabelled {} -> {}",
                    t.0, t.2, n.2
                )),
                None => failures.push(format!("{name}: triangle {:?} outside R is gone", t.0)),
            }
        }
        let r_area: i64 = r.iter().map(|&i| twice_area(main.triangles[i].0)).sum();
        let new_area: i64 = now
            .triangles
            .iter()
            .filter(|t| !kept.contains(&triangle_key(t)))
            .map(|t| twice_area(t.0))
            .sum();
        if r_area != new_area {
            failures.push(format!(
                "{name}: the re-triangulated area {new_area} is not R's {r_area} (twice, lattice)"
            ));
        }
        println!(
            "{name}: {} bevels, |R| = {} of {} triangles, {} triangles after",
            bevels.len(),
            r.len(),
            main.triangles.len(),
            now.triangles.len()
        );
    }
    assert!(
        failures.is_empty(),
        "{} failures, e.g.:\n{}",
        failures.len(),
        sample(&failures, 12)
    );
}
