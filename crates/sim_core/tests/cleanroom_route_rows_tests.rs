//! # Integration Test: the navmesh route rows re-measured on the clean-room route layer (WP-C8c)
//!
//! # Responsibility
//! Plan `2026-12-20-cleanroom-movement` Amendment 24 (c), "Superseded rows": a route row of
//! `DESIGN.md` §4 (B-141, B-146, B-149, B-154, B-255, B-258, B-259, B-267, B-397: funnel
//! fallbacks, free-vertex rounding, TA*'s budget and visit cap, the one-triangle shortcut, the
//! clamp's far exit, refused later legs, the split exact gate) closes for the default pipeline
//! when the tile route on the row's own layouts meets the row's bar, for example ≤ 1.01 of the
//! exact oracle. This file walks the partial-knowledge layout corpus those rows were measured on
//! (`sim_map/tests/support/layouts.rs`, whole structures known or not) with a point driven only
//! by `RouteLayer` answers, as a `Cleanroom` unit's layer 1 drives it, and compares each walked
//! length with the exact shortest route of the disc (`sim_map/tests/support/oracle.rs`) on the
//! believed map.
//!
//! # How it fits
//! The route layer is world-free (`movement::cleanroom::route`), so the walk needs no crowd and
//! measures layer 1 alone: no steer, contact or clamp moves the point. The rows' navmesh
//! instruments (the mesh route search, its fallbacks, TA*'s caps) are removed; `Cleanroom`'s
//! route is the tile portal graph with corridor cost fields and a string-pulled downhill aim; the
//! equivalent defects are a fitting request that is never reached, a walked step that leaves the
//! disc's clearance, and a walked route longer than the oracle's.
//!
//! # Invariants
//! - The belief is per structure (`BeliefPassability` reveals whole footprints), so only the
//!   corpus's whole-structure kinds apply; the per-cell kinds have no `Cleanroom` counterpart.
//! - The oracle treats a structure as its full cells, so it is exact for full squares only; the
//!   5.0.14 contours are checked for reach alone.
//! - Integer simulation, floats only in the oracle and the reported figures.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "measurement figures in f64 over small corpora"
)]

#[path = "../../sim_map/tests/support/arena.rs"]
#[allow(
    dead_code,
    reason = "shared test support: this binary uses the default arena only"
)]
mod arena;
#[path = "../../sim_map/tests/support/layouts.rs"]
#[allow(
    dead_code,
    reason = "shared test support: this binary uses the layouts only"
)]
mod layouts;
#[path = "../../sim_map/tests/support/oracle.rs"]
#[allow(
    dead_code,
    reason = "shared test support: this binary uses the oracle's length only"
)]
mod oracle;

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use layouts::LayoutKind;
use sim_core::movement::cleanroom::route::{
    RouteBudget, RouteError, RouteLayer, RouteMode, RouteQuery,
};
use sim_map::fields::{RadiusClass, RadiusClasses, WallMask, CLEARANCE_TOLERANCE, TRACE_TOLERANCE};
use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, PathRequestWithVision, Pathfinder, StructureFootprint,
    TerrainClass,
};
use sim_types::{EntityId, FootprintShape, SimScalar, SimVec2};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The walk's step, world units: one eighth, a little below a fast ground unit's speed per tick.
const STEP_RAW: i64 = 1 << 29;

/// Layouts of each kind walked: the 40 that the navigation mesh's partial-knowledge routes were
/// measured on, until the mesh search stopped taking player knowledge (2026-12-28, B-258).
const LAYOUTS: u64 = 40;

/// How far inside the disc's clearance the route itself may aim, world units: the class
/// tolerance ([`CLEARANCE_TOLERANCE`], 3/64) plus the sphere trace's ([`TRACE_TOLERANCE`],
/// 2/64). The body never goes there: layer 5's terrain clamp projects it out at its radius.
const ROUTE_SLACK: f64 = (CLEARANCE_TOLERANCE + TRACE_TOLERANCE) as f64 / 64.0;

/// The oracle runs a hair inside the radius (its float tolerance misses an exact `2r` passage;
/// `pathfinding_properties.rs`).
const ORACLE_SHRINK: f64 = 1e-5;

/// How one request's walk ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Walked {
    /// The point reached the goal after walking `length` world units.
    Reached { length: f64, field_ticks: u32 },
    /// The goal was snapped into another component (no route on the belief).
    Snapped,
    /// The step budget ran out before the goal.
    Lost,
}

/// Walks a point from `start` to `goal` on `layer`'s belief of player 0, one [`STEP_RAW`] per
/// tick along the route direction, ticking the layer before each query. Every walked position
/// is passed to `visit`.
fn walk(
    layer: &mut RouteLayer,
    class: RadiusClass,
    start: SimVec2,
    goal: SimVec2,
    max_ticks: u32,
    mut visit: impl FnMut(SimVec2),
) -> Result<Walked, RouteError> {
    let step = SimScalar::from_raw(STEP_RAW);
    let mut at = start;
    let mut length = 0.0_f64;
    let mut field_ticks = 0_u32;
    for _ in 0..max_ticks {
        layer.tick()?;
        let answer = layer.route(
            0,
            &RouteQuery {
                position: at,
                class,
                goal,
                group: None,
                moving: false,
            },
        )?;
        if answer.snapped {
            return Ok(Walked::Snapped);
        }
        match answer.mode {
            RouteMode::Stopped => {
                return Ok(Walked::Reached {
                    length,
                    field_ticks,
                })
            }
            // Unlimited budget: the field is ready on the next tick; a point that waits adds
            // no length (a unit would walk straight meanwhile, CR-§3.1).
            RouteMode::NotReady => continue,
            RouteMode::Field => field_ticks += 1,
            RouteMode::Straight | RouteMode::Embedded => {}
        }
        let left = goal - at;
        let next = if answer.mode == RouteMode::Straight && left.length() <= step {
            goal
        } else {
            at + answer.direction * step
        };
        length += f64::from((next - at).length().to_f32());
        at = next;
        visit(at);
        if at == goal {
            return Ok(Walked::Reached {
                length,
                field_ticks,
            });
        }
    }
    Ok(Walked::Lost)
}

/// The figures of one corpus walk.
#[derive(Debug, Default)]
struct Tally {
    /// Requests whose endpoints both fit (the oracle has a route).
    fitting: u32,
    reached: u32,
    snapped: Vec<(u64, usize)>,
    /// Walks above 1.01 of the oracle: (layout, request, ratio, radius).
    long: Vec<(u64, usize, f64, f64)>,
    lost: Vec<(u64, usize)>,
    /// Walked positions closer to a believed wall than the radius (squares only).
    clearance_misses: Vec<(u64, usize, f64)>,
    /// Walks compared with the oracle.
    compared: u32,
    within_1pct: u32,
    within_5pct: u32,
    worst: f64,
    worst_case: (u64, usize),
    /// Walks that used the field at least once (not straight all the way).
    routed: u32,
    routed_within_1pct: u32,
    ratio_sum: f64,
}

impl Tally {
    fn line(&self, label: &str) -> String {
        format!(
            "{label}: fitting {}, reached {}, snapped {}, lost {}, clearance misses {}, \
             compared {}, within 1 % {}, within 5 % {}, worst {:.4} (layout {} q {}), \
             mean {:.4}; field-routed {} of which within 1 % {}",
            self.fitting,
            self.reached,
            self.snapped.len(),
            self.lost.len(),
            self.clearance_misses.len(),
            self.compared,
            self.within_1pct,
            self.within_5pct,
            self.worst,
            self.worst_case.0,
            self.worst_case.1,
            if self.compared == 0 {
                0.0
            } else {
                self.ratio_sum / f64::from(self.compared)
            },
            self.routed,
            self.routed_within_1pct,
        )
    }
}

fn to_f64(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

/// Walks every request of `LAYOUTS` layouts of `kind`, on the believed map (`known_map`, the
/// layout's known structures) when `partial`, else on the full map (every structure known).
fn walk_corpus(kind: LayoutKind, partial: bool) -> Result<Tally, Box<dyn std::error::Error>> {
    let mut tally = Tally {
        worst: 1.0,
        ..Tally::default()
    };
    for number in 0..LAYOUTS {
        let layout = layouts::layout(number, kind);
        let believed: &GameMap = if partial {
            &layout.known_map
        } else {
            &layout.map
        };
        let mask = WallMask::from_map(believed)?;
        // One layer per radius: a layer holds a bounded number of classes and the corpus draws nine
        // radii; a layer per radius also keeps each request's fields apart.
        let mut layers: BTreeMap<i64, RouteLayer> = BTreeMap::new();
        let walls = oracle::walls_of(believed);
        let mut pathfinder = Pathfinder::new(&layout.map);
        for (q, drawn) in layout.requests.iter().enumerate() {
            // A request counts as the rows counted it: the disc fits at both ends under the
            // layout's knowledge.
            let request = PathRequestWithVision {
                start: drawn.start,
                goal: drawn.goal,
                radius: drawn.radius,
                vision: None,
                block_unexplored_ramps: false,
                known_structures: partial.then_some(layout.known.as_slice()),
                class: TerrainClass::GROUND,
            };
            let fits = |p: SimVec2, pathfinder: &mut Pathfinder| {
                pathfinder.segment_is_passable(&layout.map, &request, p, p)
            };
            if !fits(drawn.start, &mut pathfinder) || !fits(drawn.goal, &mut pathfinder) {
                continue;
            }
            let radius = f64::from(drawn.radius.to_f32());
            let exact = oracle::Oracle::new(walls.clone(), radius - ORACLE_SHRINK);
            let Some(reference) = exact.shortest(to_f64(drawn.start), to_f64(drawn.goal)) else {
                continue;
            };
            if reference <= 0.0 {
                continue;
            }
            tally.fitting += 1;
            let class = RadiusClass::from_terrain_radius(drawn.radius)?;
            let max_ticks = (reference * 8.0 * 3.0) as u32 + 400;
            let mut worst_clearance = f64::INFINITY;
            let layer = match layers.entry(drawn.radius.raw()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(RouteLayer::new(
                    &mask,
                    RadiusClasses::from_radii([drawn.radius])?,
                    1,
                    RouteBudget::Unlimited,
                )),
            };
            let walked = walk(layer, class, drawn.start, drawn.goal, max_ticks, |p| {
                worst_clearance = worst_clearance.min(exact.clearance(to_f64(p)));
            })?;
            match walked {
                Walked::Snapped => tally.snapped.push((number, q)),
                Walked::Lost => tally.lost.push((number, q)),
                Walked::Reached {
                    length,
                    field_ticks,
                } => {
                    tally.reached += 1;
                    if !kind.contours && worst_clearance < radius - 1e-3 {
                        tally
                            .clearance_misses
                            .push((number, q, radius - worst_clearance));
                    }
                    if kind.contours {
                        continue;
                    }
                    let ratio = length / reference;
                    tally.compared += 1;
                    tally.ratio_sum += ratio;
                    tally.within_1pct += u32::from(ratio <= 1.01);
                    if ratio > 1.01 {
                        tally.long.push((number, q, ratio, radius));
                    }
                    tally.within_5pct += u32::from(ratio <= 1.05);
                    if field_ticks > 0 {
                        tally.routed += 1;
                        tally.routed_within_1pct += u32::from(ratio <= 1.01);
                    }
                    if ratio > tally.worst {
                        tally.worst = ratio;
                        tally.worst_case = (number, q);
                    }
                }
            }
        }
    }
    Ok(tally)
}

/// The corpus of B-149 / B-154 (partial knowledge, whole full squares) and of B-141 (every
/// structure known): every request whose disc fits is reached, and every walked position keeps
/// the disc's clearance from the believed walls, less the route's own slack ([`ROUTE_SLACK`]). The ratios against the oracle are printed for
/// the evidence (plan Amendment 24 (e), WP-C8c); they are the rows' figures, not bars of this
/// test.
#[test]
fn the_tile_route_reaches_every_fitting_request_of_the_square_corpus() -> TestResult {
    for partial in [true, false] {
        let tally = walk_corpus(LayoutKind::WHOLE_SQUARES, partial)?;
        let label = if partial {
            "squares, partial knowledge"
        } else {
            "squares, all known"
        };
        eprintln!("{}", tally.line(label));
        eprintln!("  lost {:?}, snapped {:?}", tally.lost, tally.snapped);
        eprintln!("  above 1.01 {:?}", tally.long);
        let deepest = tally
            .clearance_misses
            .iter()
            .map(|m| m.2)
            .fold(0.0_f64, f64::max);
        eprintln!("  deepest clearance miss {deepest:.4}");
        assert!(
            tally.fitting >= 300,
            "{label}: only {} requests fit",
            tally.fitting
        );
        assert!(tally.lost.is_empty(), "{label}: lost {:?}", tally.lost);
        assert!(
            tally.snapped.is_empty(),
            "{label}: snapped {:?}",
            tally.snapped
        );
        assert!(
            deepest <= ROUTE_SLACK,
            "{label}: a walked point {deepest:.4} inside the disc's clearance"
        );
    }
    Ok(())
}

/// The same walk over the 5.0.14 contours (B-141's contour corpus, B-146's and B-255's free
/// vertices): every fitting request is reached. The oracle's full-cell structures make it
/// conservative there, so no ratio is compared.
#[test]
fn the_tile_route_reaches_every_fitting_request_of_the_contour_corpus() -> TestResult {
    for partial in [true, false] {
        let tally = walk_corpus(LayoutKind::WHOLE_CONTOURS, partial)?;
        let label = if partial {
            "contours, partial knowledge"
        } else {
            "contours, all known"
        };
        eprintln!("{}", tally.line(label));
        eprintln!("  lost {:?}", tally.lost);
        assert!(
            tally.fitting >= 300,
            "{label}: only {} requests fit",
            tally.fitting
        );
        assert!(tally.lost.is_empty(), "{label}: lost {:?}", tally.lost);
        assert!(
            tally.snapped.is_empty(),
            "{label}: snapped {:?}",
            tally.snapped
        );
    }
    Ok(())
}

/// Side, in cells, of the constructed map of the B-255 and B-258 rows (the layout of the
/// navigation mesh's property `free_vertices_beside_a_wall_stay_points`, removed with its
/// partial-knowledge routes on 2026-12-28).
const BESIDE_SIDE: i32 = 16;
/// Row of the passage's entrance there.
const BESIDE_ENTRANCE: i32 = 9;
/// The canonical wall's west face there, in cells.
const BESIDE_WALL: i32 = 12;

/// The square map's eight symmetries, as in the removed `funnel_tests.rs`: the mirror `x -> side - x` when
/// bit 2 is set, then a quarter turn counter-clockwise per unit of the low two bits; `unit`ths
/// of a cell.
fn beside_symmetry(symmetry: u8, unit: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let n = unit * BESIDE_SIDE;
    let (x, y) = if symmetry & 4 == 0 {
        (x, y)
    } else {
        (n - x, y)
    };
    match symmetry & 3 {
        0 => (x, y),
        1 => (n - y, x),
        2 => (n - x, n - y),
        _ => (y, n - x),
    }
}

/// The cell rectangle at `cell` of `size` cells under `symmetry`: its lowest cell and size.
fn beside_rect(symmetry: u8, cell: (i32, i32), size: (i32, i32)) -> ((u32, u32), (u32, u32)) {
    let a = beside_symmetry(symmetry, 1, cell);
    let b = beside_symmetry(symmetry, 1, (cell.0 + size.0, cell.1 + size.1));
    (
        (a.0.min(b.0).unsigned_abs(), a.1.min(b.1).unsigned_abs()),
        ((a.0 - b.0).unsigned_abs(), (a.1 - b.1).unsigned_abs()),
    )
}

/// The believed map of that property's cases (`beside_map` with no unknown structure: a
/// `Cleanroom` belief holds no unknown structure at all): a straight wall at `x >= 12`, and north
/// of row 9 a known block whose 2-wide contour face stands `diameter_q` quarter cells from the
/// wall, so the passage is an exact fit for the disc.
fn beside_belief(symmetry: u8, diameter_q: i32) -> Result<GameMap, Box<dyn std::error::Error>> {
    let side = BESIDE_SIDE.unsigned_abs();
    let mut map = GameMap::new(side, side, MapCell::default_ground(CliffLevel(1)))?;
    let face_q = 4 * BESIDE_WALL - diameter_q;
    let east_cell = (face_q + 3) / 4;
    let rock = [
        ((BESIDE_WALL, 0), (BESIDE_SIDE - BESIDE_WALL, BESIDE_SIDE)),
        (
            (0, BESIDE_ENTRANCE),
            (east_cell - 2, BESIDE_SIDE - BESIDE_ENTRANCE),
        ),
    ];
    for (cell, size) in rock {
        let ((x0, y0), (w, h)) = beside_rect(symmetry, cell, size);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                map.cell_mut(x, y)?.flags = CellFlags::empty();
            }
        }
    }
    let height = BESIDE_SIDE - BESIDE_ENTRANCE;
    let ((x0, y0), (w, h)) = beside_rect(symmetry, (east_cell - 2, BESIDE_ENTRANCE), (2, height));
    let half_across = u16::try_from(face_q - 4 * (east_cell - 1))?;
    let half_along = u16::try_from(2 * height)?;
    let (half_width_q, half_height_q) = if symmetry & 1 == 0 {
        (half_across, half_along)
    } else {
        (half_along, half_across)
    };
    let contour = StructureFootprint {
        width: u8::try_from(w)?,
        height: u8::try_from(h)?,
        shape: FootprintShape::Box {
            half_width_q,
            half_height_q,
            chamfer_q: 0,
        },
    };
    map.place_structure(EntityId(42_000), (x0, y0), contour)?;
    Ok(map)
}

/// B-141 class E (a zero-room pinch), B-255 and B-258 (free vertices beside a wall, the clamp's
/// far exit) and B-397 (an exact-fit gate split by a free vertex), on their own constructed
/// layout: every start of that removed property (eight symmetries, radii
/// 3/8, 5/8 and 1, unknown squares of side 2 to 4 at every row below the passage) walks through
/// the exact-fit passage to its far end, at most 1.01 times the exact shortest route of the disc
/// ([`exact_passage_length`]; the navigation mesh's route was the reference until the mesh route
/// search was removed). Radii 3/8 and 5/8 make a passage an odd number of quarter cells wide (0.75,
/// 1.25), whose midline lies between lattice points: the route passes it through its crest
/// edges (B-439, fixed; plan Amendment 24 (C8c)). Under `Cleanroom` the unknown square is not
/// part of the belief, so no free vertex exists; the passage is what the rows' routes failed at.
#[test]
fn the_exact_fit_passage_beside_a_wall_is_walked_through() -> TestResult {
    let (mut cases, mut worst) = (0_u32, 0.0_f64);
    let (mut passed, mut refused) = (Vec::new(), Vec::new());
    for symmetry in 0..8 {
        for eighths in [3_i32, 5, 8] {
            let eighth = |v: i32| SimScalar::from_raw(i64::from(v) << 29);
            let point = |p: (i32, i32)| {
                let (x, y) = beside_symmetry(symmetry, 8, p);
                SimVec2::new(eighth(x), eighth(y))
            };
            let radius = eighth(eighths);
            let map = beside_belief(symmetry, eighths)?;
            let goal = point((8 * BESIDE_WALL - eighths, 8 * BESIDE_SIDE - 8));
            let class = RadiusClass::from_terrain_radius(radius)?;
            let mut layer = RouteLayer::new(
                &WallMask::from_map(&map)?,
                RadiusClasses::from_radii([radius])?,
                1,
                RouteBudget::Unlimited,
            );
            let mut pathfinder = Pathfinder::new(&map);
            for size in 2..=4 {
                for row in 0..=BESIDE_ENTRANCE - size {
                    let start = point((8 * BESIDE_WALL - 4 * size, 8 * row + 4 * size));
                    let request = PathRequestWithVision {
                        start,
                        goal,
                        radius,
                        vision: None,
                        block_unexplored_ramps: false,
                        known_structures: None,
                        class: TerrainClass::GROUND,
                    };
                    if !pathfinder.segment_is_passable(&map, &request, start, start) {
                        continue;
                    }
                    let reference = exact_passage_length(eighths, size, row);
                    let label =
                        format!("symmetry {symmetry}, r {eighths}/8, side {size}, row {row}");
                    let walked = walk(&mut layer, class, start, goal, 2000, |_| {})?;
                    cases += 1;
                    match walked {
                        Walked::Reached { length, .. } => {
                            let ratio = length / reference;
                            assert!(ratio <= 1.01, "{label}: {ratio:.4} of the exact route");
                            worst = worst.max(ratio);
                            passed.push(eighths);
                        }
                        Walked::Snapped => refused.push(eighths),
                        Walked::Lost => return Err(format!("{label}: lost").into()),
                    }
                }
            }
        }
    }
    let count = |list: &[i32], e: i32| list.iter().filter(|&&x| x == e).count();
    for e in [3, 5, 8] {
        eprintln!(
            "exact-fit passage, r {e}/8: {} walked through, {} refused (goal snapped)",
            count(&passed, e),
            count(&refused, e)
        );
    }
    eprintln!("exact-fit passage: {cases} cases, worst {worst:.4} of the exact route");
    assert!(cases >= 8 * 3 * 10, "only {cases} cases fit at the start");
    // B-439 (fixed): no radius is refused, the odd-quarter exact fits included.
    assert!(refused.is_empty(), "exact fits refused: {refused:?}");
    Ok(())
}

/// The exact length of the shortest route of a disc of radius `eighths / 8` through the passage
/// of [`beside_belief`], from the start of a square of side `size` at `row` to the passage's far
/// end, in world units and in the canonical frame (a symmetry keeps lengths).
///
/// The passage is exactly as wide as the disc, so the centre walks the line `x = wall - r` from
/// the entrance row on. Below it the centre rounds the square corner `C = (wall - 2r, entrance)`
/// of the block's face on the circle of radius `r`: a tangent from the start to that circle, the
/// arc from the tangent point to the circle's east point, then straight up. The start lies at
/// least `r` below the entrance row and no further east than `wall - r`, so the tangent point
/// lies on the circle's lower right quarter and the tangent meets nothing else.
fn exact_passage_length(eighths: i32, size: i32, row: i32) -> f64 {
    let r = f64::from(eighths) / 8.0;
    let wall = f64::from(BESIDE_WALL);
    let entrance = f64::from(BESIDE_ENTRANCE);
    let half = f64::from(size) / 2.0;
    let (dx, dy) = (
        (wall - half) - (wall - 2.0 * r),
        (f64::from(row) + half) - entrance,
    );
    let distance = dx.hypot(dy);
    let tangent = (distance * distance - r * r).max(0.0).sqrt();
    // The tangent point's angle round `C`, counter-clockwise from east; never above zero here.
    let angle = dy.atan2(dx) + (r / distance).clamp(-1.0, 1.0).acos();
    tangent + r * (-angle).max(0.0) + (f64::from(BESIDE_SIDE) - 1.0 - entrance)
}

/// Radii of B-439's regression, in eighths: 0.375, 0.5, 0.625, 0.75 and 1.0. Their exact-fit
/// gaps are 3, 4, 5, 6 and 8 quarter cells wide, odd and even.
const EXACT_FIT_EIGHTHS: [i32; 5] = [3, 4, 5, 6, 8];

/// A 41×41-point lattice (10 world units) split by a wall line of points at row 20, open for
/// `gap` quarter cells: wall points up to column 16 and from column `16 + gap`.
fn gap_line(gap: u32) -> Result<WallMask, Box<dyn std::error::Error>> {
    let lattice = sim_map::fields::FineLattice::with_points(41, 41)?;
    let mut mask = WallMask::open(lattice);
    for x in (0..=16).chain(16 + gap..41) {
        mask.set(20 * 41 + x);
    }
    Ok(mask)
}

/// Walks a point of terrain radius `eighths`/8 from below the wall line of [`gap_line`] to the
/// point above it on the gap's midline.
fn walk_gap(gap: u32, eighths: i32) -> Result<Walked, Box<dyn std::error::Error>> {
    let radius = SimScalar::from_raw(i64::from(eighths) << 29);
    let class = RadiusClass::from_terrain_radius(radius)?;
    let mut layer = RouteLayer::new(
        &gap_line(gap)?,
        RadiusClasses::from_radii([radius])?,
        1,
        RouteBudget::Unlimited,
    );
    // The midline, in eighths of a unit: column 16 is 4 units, a quarter cell is two eighths.
    let mid = 32 + i64::from(gap);
    let eighth = |v: i64| SimScalar::from_raw(v << 29);
    let start = SimVec2::new(eighth(mid - 9), eighth(16));
    let goal = SimVec2::new(eighth(mid), eighth(64));
    Ok(walk(&mut layer, class, start, goal, 2000, |_| {})?)
}

/// B-439 regression (fixed; plan Amendment 24 (C8c)): at every radius of
/// [`EXACT_FIT_EIGHTHS`], a gap exactly `2r` wide is walked through, whether its width is an
/// odd or an even number of quarter cells; a gap one quarter cell narrower (the next narrower
/// gap the lattice can hold) is refused: the goal snaps to the near side.
#[test]
fn exact_fit_gaps_pass_at_every_radius_and_a_narrower_gap_is_refused() -> TestResult {
    for eighths in EXACT_FIT_EIGHTHS {
        let gap = eighths.unsigned_abs();
        let walked = walk_gap(gap, eighths)?;
        assert!(
            matches!(walked, Walked::Reached { .. }),
            "r {eighths}/8: the exact-fit gap of {gap} quarter cells is not walked: {walked:?}"
        );
        let narrower = walk_gap(gap - 1, eighths)?;
        assert_eq!(
            narrower,
            Walked::Snapped,
            "r {eighths}/8: a gap of {} quarter cells is admitted",
            gap - 1
        );
    }
    Ok(())
}
