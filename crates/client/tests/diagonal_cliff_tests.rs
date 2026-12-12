//! Straight diagonal cliffs: every 45° staircase draws as one straight chamfer through its low
//! cells' corners, wholly on the high side, and every void diagonal as a straight wall through
//! its edge midpoints (plan `docs/plans/2026-12-01-straight-diagonal-cliffs.md` §4.1, T-S1, T-S2,
//! T-S3, T-S4 and T-K, the last now as T-K′; owner question Q0136, answer (c)).
//!
//! # Responsibility
//! These tests mesh whole maps with the production mesher and read the triangles back. They find
//! the diagonals to check with `support/terrain_mesh.rs`, which re-implements the plan's full-cut
//! rule (D-1) from the plan and the map's cells, never through the mesher's predicate, so a
//! mesher that cuts the wrong cells fails here instead of agreeing with itself.
//! - **T-S1** (`diagonal_runs_are_straight_*`): the wall vertices along each run lie on the run's
//!   lines: the foot on the line through the low cells' corners, the rim top `s + RIM_WIDTH`
//!   behind it, the canonical rows `s` behind it within the jitter (`s` the shipped catalog's
//!   ground setback, `CliffShape`), and the foot leaves no gap wider than a column spacing. Void runs are checked against
//!   the midpoint line moved by the void setback.
//! - **T-S2**, the fixture half (`full_cut_holds_once_per_cell_and_never_through_a_saddle`): the
//!   production predicate cuts the cells the analysis cuts, one direction per cell, and no cut's
//!   foot ends at a saddle. The table of 3x3 blocks is the unit test of the same name in
//!   `mesher.rs`.
//! - **T-S3** (`chamfer_floors_and_walls_share_their_edges_*`): the high floor stops on each
//!   cut's rim-top line, every floor vertex on a cut's rim-top line or foot line is a wall vertex
//!   bit for bit (no T-junction), and no floor triangle of a dual cell a cut touches is turned
//!   over.
//! - **T-S4** (`chunk_seams_through_a_run_are_watertight`): the chunk-seam comparison of
//!   `terrain_tests.rs` on the diagonal fixture, whose runs cross the seam `x = 15.5`.
//! - **T-K′** (`brink_drop_where_the_simulation_admits_a_body_*`; plan
//!   `2026-12-02-diagonal-cliff-walkability` §6.3, B-251): for every ground archetype's terrain
//!   radius from the real catalog, how far the drawn terrain under a body's centre lies below the
//!   cell's surface, at every centre the simulation admits (`sim_map`'s wall contact and segment
//!   predicate for that radius report it free): at most `0.2` (the terrain plan's brink limit) in
//!   cut and uncut cells alike, now that the simulation is clipped to the drawn diagonal (owner
//!   question Q0139). The quadrants an uncut cell's convex 45° half cut draws are reported, not
//!   limited: a body at such a corner stands over the half cut's foot (B-250, owner question
//!   Q0146). It replaced this plan's T-K (`brink_drop_under_a_body_is_bounded_*`, the same measure
//!   at every centre clear of the cliff edges, with cut cells bounded by their cliff height) when
//!   the clip landed (that plan's WP2).
//!
//! - **T-BD** (`the_simulation_bevels_where_the_mesher_cuts_*`; plan
//!   `2026-12-02-diagonal-cliff-walkability` Amendment 3, A3.6; B-250, owner question Q0146 (b)):
//!   for every dual cell and every threshold of its run, the mesher draws a lone-high half cut at a
//!   corner, its bit not cleared by a full cut, exactly when `sim_map::GameMap::convex_bevels`
//!   reports a bevel there. Dual cells with a ramp corner are counted and printed, not compared
//!   (that amendment's A3.10), and so are full cuts' corners drawn as a half cut at a threshold
//!   above the cut's run (the cut's outer triangle, which the simulation clips, contains the
//!   bevel's). The drawing-side twin of `sim_map`'s T-BV2.
//!   Since Amendment 4 (B-299) every ground radius counts, the larva's and egg's 0.125 included,
//!   the meshes are drawn in the shipped catalog's cliff shape, and besides the `1/16` lattice it
//!   samples the analytic worst case (D-A5): centres `r + 2⁻¹²` from every cliff edge of the
//!   block, every `1/64` along it, and on the circle of that radius round every edge end.
//! - **T-K″** (`brink_drop_at_bevels_where_the_simulation_admits_a_body_*`): T-K′ with the convex
//!   half-cut quadrants held to the same `0.2` limit; only quadrants of dual cells with a ramp
//!   corner are still reported. It holds on `main` already (the deepest body at a bevel stands on
//!   its foot or rim, at most `0.16` down; evidence §10), so it is a guard the clip must keep.
//! - **T-K‴** (`brink_drop_holds_for_a_smaller_catalog_body`; Amendment 4): T-K″ on both
//!   fixtures drawn in `CliffShape::for_bodies(r)` for a body smaller than any shipped one.
//! - **T-A4** (`apex_floor_is_closed_for_any_setback`; Amendment 4, D-A4): the 90° apex has no
//!   hole and shares its vertices for setbacks from 0.22 down to 0.06.
//! - **T-C** (`wall_columns_agree_across_run_splits_*`; Amendment 4, B-302): at every edge
//!   midpoint that both of its dual cells draw from the midpoint's own profile, the wall vertices
//!   the two dual cells put on that column agree: a row at an altitude both draw is the same
//!   vertex bit for bit, and a vertex only one draws (a strip's sample at a row height of its
//!   other end) lies on the other's polyline. It generalises `terrain_tests`' chunk-seam
//!   comparison to every column.
//! - **T-H** (`no_hole_in_the_drawn_surface_*`; Amendment 4, B-302 and F3): every `1/64` lattice
//!   point of a non-abyss cell has a triangle under it, except within the void setback (and the
//!   simulation's fixed-point step) of a void cell or the map's border, and beyond the 45° cut of
//!   a convex corner above the void, which draws nothing by design.
//!
//! Altitudes are compared exactly (`clippy::float_cmp` is allowed): the mesher writes every row
//! at a level's height or a fixed offset from it, bit for bit.
//!
//! # Tolerance
//! A mesh coordinate is a few `f32` operations on values below `M = max(width, height)`, so a
//! vertex's projection onto a line carries at most `16·ulp(M)`, `ulp(v) = 2^(⌊log₂ v⌋ − 23)`: for
//! a 64-cell map `τ = 1.22e-4`. Each test asserts its premise that every vertex lies within `M`
//! of the origin horizontally. The lines' constants are exact in `f64`.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/terrain_mesh.rs"]
mod terrain_mesh;

#[path = "../../sim_map/tests/support/bevel.rs"]
mod bevel;
#[path = "../../sim_map/tests/support/diagonal.rs"]
mod diagonal;

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::Vec3;
use client::runtime_battle::{BattleDefinition, DEFAULT_BATTLE_SCENARIO};
use client::terrain::mesher::{
    cliff_level_height, dual_corner_levels, full_cut, CliffShape, ABYSS_WALL_BOTTOM_Y, FOOT_RISE,
    RIM_DROP, RIM_WIDTH, SETBACK_MARGIN, WALL_ROW_SPACING,
};
use sim_map::grid::GameMap;
use sim_map::{PathRequestWithVision, Pathfinder};
use sim_types::{MoverType, ShapeKind, SimScalar, SimVec2};
use terrain_mesh::{
    diagonal_cuts, diagonal_fixture, diagonal_runs, load_shipped_map, shipped_cliff_shape,
    void_runs, DiagonalCut, MapMesh,
};

/// Rounding steps one vertex's projection may carry, as a multiple of the unit in the last place.
const ROUNDING_ULPS: f64 = 16.0;

/// The terrain plan's brink limit (plan `2026-11-30-terrain-and-air-indicators` D-4): how far the
/// drawn terrain under a body's centre may lie below its cell's surface, world units.
const BRINK_LIMIT: f32 = 0.2;

/// Steps per cell of the lattice of body centres T-K′ samples.
const BRINK_LATTICE: u32 = 16;

/// `1/√2` in `f64`.
const INV_SQRT2: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Environment variable naming a directory: when set, T-S1 writes every measured wall vertex of
/// each map there as `<map>.csv` (kind, x, z, deviation), for the review capture's overlay.
const DEVIATIONS_VAR: &str = "SPACE_SCUFFLE_DIAGONAL_DEVIATIONS_OUT";

/// `τ` of `map`'s mesh, after asserting its premise: every vertex lies within `M` of the
/// origin horizontally, `M = max(width, height)` (the border dual cells reach half a cell past
/// the map, below `M`).
fn tolerance(map: &GameMap, mesh: &MapMesh) -> f64 {
    let m = map.width().max(map.height()) as f32;
    for p in mesh.tris.iter().flatten() {
        assert!(
            p.x.abs() <= m && p.z.abs() <= m,
            "premise: vertex {p} lies within {m} of the origin"
        );
    }
    ROUNDING_ULPS * 2.0_f64.powi(m.log2().floor() as i32 - 23)
}

/// The shipped maps and the fixture these tests read.
fn showcase_canyon() -> GameMap {
    load_shipped_map("showcase_canyon.scmap.ron")
}

fn default_arena() -> GameMap {
    load_shipped_map("default_arena.scmap.ron")
}

/// Whether triangle `t` is a floor: all three vertices at one altitude, bit for bit.
fn is_floor(t: &[Vec3; 3]) -> bool {
    t[0].y.to_bits() == t[1].y.to_bits() && t[1].y.to_bits() == t[2].y.to_bits()
}

// --- T-S1 ----------------------------------------------------------------------------------------

/// The lines one straight run must draw, in a frame along the run: `depth = n·x − line` (positive
/// towards the low side) and `along = u·x`.
#[derive(Debug, Clone, Copy)]
struct RunLines {
    /// What the run is, for failure messages.
    name: &'static str,
    /// Unit normal towards the low side.
    normal: (f64, f64),
    /// Unit vector along the run.
    along_axis: (f64, f64),
    /// The reference line's constant.
    line: f64,
    /// The interval of `along` the run covers.
    along: (f64, f64),
    /// Altitude of the wall's bottom rows, and of its top.
    y_foot: f32,
    y_top: f32,
    /// Whether the wall has a rim at `y_top`.
    rim: bool,
    /// Depth of the bottom rows and of the rim top.
    foot_depth: f64,
    rim_depth: f64,
    /// Depth around which canonical rows jitter, and by how much at most.
    row_depth: f64,
    row_jitter: f64,
    /// The widest gap between two foot vertices along the run.
    max_gap: f64,
}

impl RunLines {
    fn depth(&self, p: Vec3) -> f64 {
        self.normal.0 * f64::from(p.x) + self.normal.1 * f64::from(p.z) - self.line
    }

    fn along_of(&self, p: Vec3) -> f64 {
        self.along_axis.0 * f64::from(p.x) + self.along_axis.1 * f64::from(p.z)
    }

    /// Whether `p` lies in the corridor `K`: within the run's interval shrunk by half a cell at
    /// each end (the junctions are left out), from one cell behind the line to half a cell
    /// beyond it, and between the wall's bottom and top. Half a cell, not one, on the low side:
    /// a one-cell diagonal channel's opposite wall stands `1/√2` beyond the line.
    fn in_corridor(&self, p: Vec3) -> bool {
        let (a, d) = (self.along_of(p), self.depth(p));
        a >= self.along.0 + 0.5
            && a <= self.along.1 - 0.5
            && (-1.0..=0.5).contains(&d)
            && p.y >= self.y_foot
            && p.y <= self.y_top
    }
}

/// The lines of every ground run of `map` (D-1, D-3): foot through the low cells' corners, rim
/// top `FOOT_WIDTH + RIM_WIDTH` behind it, canonical rows `FOOT_WIDTH` behind it.
fn ground_run_lines(map: &GameMap, shape: CliffShape) -> Vec<RunLines> {
    diagonal_runs(map)
        .iter()
        .map(|run| {
            let cut = run.first();
            RunLines {
                name: "ground run",
                normal: cut.normal(),
                along_axis: cut.along_axis(),
                line: cut.foot(),
                along: run.along(),
                y_foot: cliff_level_height(cut.lb),
                y_top: cliff_level_height(cut.t_hi),
                rim: cut.rim(),
                foot_depth: 0.0,
                rim_depth: -f64::from(shape.ground_setback() + RIM_WIDTH),
                row_depth: -f64::from(shape.ground_setback()),
                row_jitter: f64::from(shape.jitter()),
                // The largest column spacing along a chamfer: a cut cell's centre column to the
                // dual cell's centre (D-4).
                max_gap: INV_SQRT2,
            }
        })
        .collect()
}

/// The lines of every void run of `map` (D-6): the 45° wall through the void cells' edge
/// midpoints, every profile set back along its axis by the jitter's amplitude, so the lines move
/// by that setback over `√2`.
fn void_run_lines(map: &GameMap, shape: CliffShape) -> Vec<RunLines> {
    let setback = f64::from(shape.jitter()) * INV_SQRT2;
    void_runs(map)
        .iter()
        .map(|run| RunLines {
            name: "void run",
            normal: run.normal(),
            along_axis: run.along_axis(),
            line: run.midpoint_line(),
            along: run.along(),
            y_foot: ABYSS_WALL_BOTTOM_Y,
            y_top: cliff_level_height(run.level),
            rim: true,
            foot_depth: -setback,
            rim_depth: -f64::from(shape.jitter() + RIM_WIDTH) * INV_SQRT2,
            row_depth: -setback,
            row_jitter: setback,
            // The two profiles of one 45° cut stand at its midpoints, each moved by the setback
            // along its own axis, so they are `√2·setback` closer than the midpoints' `1/√2` and
            // the gap across a corner as much wider.
            max_gap: INV_SQRT2 + std::f64::consts::SQRT_2 * f64::from(shape.jitter()),
        })
        .collect()
}

/// Whether `y` is the altitude of a canonical wall row of `lines`: a multiple of the row spacing
/// strictly between the foot's top (or the bottom) and the rim's bottom (or the top).
fn is_canonical_row(lines: &RunLines, y: f32) -> bool {
    let rows = y / WALL_ROW_SPACING;
    let foot_top = if lines.y_foot >= 0.0 {
        lines.y_foot + FOOT_RISE
    } else {
        lines.y_foot
    };
    let rim_bottom = if lines.rim {
        lines.y_top - RIM_DROP
    } else {
        lines.y_top
    };
    rows == rows.round() && y > foot_top && y < rim_bottom
}

/// T-S1's measure for one run: every failure, as text. Every vertex measured is appended to
/// `samples` as a CSV row `kind,x,z,deviation` (the deviation beyond its slack, world units).
fn chamfer_deviations(
    mesh: &MapMesh,
    lines: &RunLines,
    tau: f64,
    samples: &mut Vec<String>,
) -> Vec<String> {
    let mut failures = Vec::new();
    let mut foot_positions = Vec::new();
    let mut worst = 0.0_f64;
    for t in mesh.tris.iter().filter(|t| !is_floor(t)) {
        if !t.iter().all(|&p| lines.in_corridor(p)) {
            continue;
        }
        for &p in t {
            let depth = lines.depth(p);
            let (expected, slack, what) = if p.y == lines.y_foot {
                foot_positions.push(lines.along_of(p));
                (lines.foot_depth, 0.0, "foot")
            } else if p.y == lines.y_top && lines.rim {
                (lines.rim_depth, 0.0, "rim top")
            } else if is_canonical_row(lines, p.y) {
                (lines.row_depth, lines.row_jitter, "canonical row")
            } else {
                let mid = f64::midpoint(lines.rim_depth, lines.foot_depth.max(0.0));
                let half = 0.5 * (lines.foot_depth.max(0.0) - lines.rim_depth);
                (mid, half, "face")
            };
            let off = (depth - expected).abs() - slack;
            worst = worst.max(off.max(0.0));
            samples.push(format!("{},{},{},{}", lines.name, p.x, p.z, off.max(0.0)));
            if off > tau {
                failures.push(format!(
                    "{} along {:?}: {what} vertex {p} at depth {depth:.5}, expected {expected:.5} \
                     ± {slack:.5}",
                    lines.name, lines.along
                ));
            }
        }
    }
    // Continuity: the foot covers the corridor's interval without a gap wider than the largest
    // column spacing (D-4; for a void run, D-6's).
    foot_positions.push(lines.along.0 + 0.5);
    foot_positions.push(lines.along.1 - 0.5);
    foot_positions.sort_by(f64::total_cmp);
    let gap = foot_positions
        .windows(2)
        .map(|w| w[1] - w[0])
        .fold(0.0, f64::max);
    if gap > lines.max_gap + tau {
        failures.push(format!(
            "{} along {:?}: the foot leaves a gap of {gap:.5}",
            lines.name, lines.along
        ));
    }
    println!(
        "  {} along [{:.3}, {:.3}] at depth line {:.4}: largest chamfer deviation {worst:.3e}",
        lines.name, lines.along.0, lines.along.1, lines.line
    );
    failures
}

/// T-S1 on `map`: every ground and void run is straight; `expect_ground_runs` states whether the
/// map has ground runs at all.
fn assert_runs_are_straight(name: &str, map: &GameMap, expect_ground_runs: bool) {
    let shape = shipped_cliff_shape();
    let mesh = MapMesh::build_with(map, shape);
    let tau = tolerance(map, &mesh);
    let ground = ground_run_lines(map, shape);
    let void = void_run_lines(map, shape);
    println!(
        "{name}: {} ground runs, {} void runs, tau {tau:e}",
        ground.len(),
        void.len()
    );
    assert_eq!(
        !ground.is_empty(),
        expect_ground_runs,
        "{name}: ground runs {}",
        ground.len()
    );
    let mut samples = vec!["kind,x,z,deviation".to_owned()];
    let failures: Vec<String> = ground
        .iter()
        .chain(&void)
        .flat_map(|lines| chamfer_deviations(&mesh, lines, tau, &mut samples))
        .collect();
    if let Some(directory) = std::env::var_os(DEVIATIONS_VAR).map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&directory).expect("the export directory is created");
        std::fs::write(directory.join(format!("{name}.csv")), samples.join("\n"))
            .expect("the export is written");
    }
    assert!(
        failures.is_empty(),
        "{name}: {} vertices off their run's lines, e.g.:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn diagonal_runs_are_straight_showcase_canyon() {
    assert_runs_are_straight("showcase_canyon", &showcase_canyon(), true);
}

#[test]
fn diagonal_runs_are_straight_default_arena() {
    assert_runs_are_straight("default_arena", &default_arena(), false);
}

#[test]
fn diagonal_runs_are_straight_diagonal_fixture() {
    assert_runs_are_straight("diagonal_fixture", &diagonal_fixture(), true);
}

// --- T-S2, the fixture half ----------------------------------------------------------------------

/// T-S2 (plan §4.1), on the fixture: the production predicate holds exactly where the
/// independent analysis finds a cut, in one direction per cell; and each cut's foot ends at
/// corners whose two cells on the cut's high side (`X` and the backing cell) are high and whose
/// third (`L`) is low, so no cut passes through a saddle.
#[test]
fn full_cut_holds_once_per_cell_and_never_through_a_saddle() {
    let map = diagonal_fixture();
    let expected: BTreeMap<(i32, i32), DiagonalCut> = diagonal_cuts(&map)
        .into_iter()
        .map(|c| (c.cell, c))
        .collect();
    let mut failures = Vec::new();
    for y in 0..map.height() as i32 {
        for x in 0..map.width() as i32 {
            let mut found = BTreeSet::new();
            for dir in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                for t in 0..=4 {
                    if full_cut(&map, (x, y), dir, t) {
                        found.insert((dir, t));
                    }
                }
            }
            let wanted: BTreeSet<((i32, i32), i32)> =
                expected.get(&(x, y)).map_or_else(BTreeSet::new, |c| {
                    ((c.lb + 1)..=c.t_hi).map(|t| (c.dir, t)).collect()
                });
            if found != wanted {
                failures.push(format!(
                    "cell ({x}, {y}): cut at {found:?}, expected {wanted:?}"
                ));
            }
            let directions: BTreeSet<(i32, i32)> = found.iter().map(|&(d, _)| d).collect();
            if directions.len() > 1 {
                failures.push(format!("cell ({x}, {y}) has cuts in {directions:?}"));
            }
        }
    }
    let level = |x: i32, y: i32| {
        u32::try_from(x)
            .ok()
            .zip(u32::try_from(y).ok())
            .and_then(|(ux, uy)| map.cell(ux, uy).ok())
            .map_or(-1, |c| i32::from(c.cliff_level.0))
    };
    for cut in expected.values() {
        let (x, y) = cut.cell;
        let (dx, dy) = cut.dir;
        let t = cut.lb + 1;
        // At P1 the backing cell is X - (0, dy) and L is X + (dx, 0); at P2, X - (dx, 0) and
        // X + (0, dy).
        for (backing, low) in [((x, y - dy), (x + dx, y)), ((x - dx, y), (x, y + dy))] {
            if level(x, y) < t || level(backing.0, backing.1) < t || level(low.0, low.1) >= t {
                failures.push(format!(
                    "cut {cut:?}: a foot end is a saddle or not a corner"
                ));
            }
        }
    }
    println!("diagonal_fixture: {} cut cells", expected.len());
    assert!(!expected.is_empty(), "the fixture has cuts");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// --- T-S3 ----------------------------------------------------------------------------------------

/// Bit patterns of a vertex, for exact comparison.
fn bits(p: Vec3) -> [u32; 3] {
    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
}

/// The dual cells a cut touches, by their centres (grid points): the ones at its corner `C`, at
/// both ends of its foot, and at the corner opposite `C`.
fn touched_dual_cells(cut: &DiagonalCut) -> [(i32, i32); 4] {
    let (cx, cy) = cut.corner();
    let [p2, p1] = cut.foot_ends();
    [(cx, cy), p1, p2, (cx - cut.dir.0, cy - cut.dir.1)]
}

/// T-S3 on `map`: every failure, as text.
fn shared_edge_failures(map: &GameMap, shape: CliffShape) -> Vec<String> {
    let mesh = MapMesh::build_with(map, shape);
    let tau = tolerance(map, &mesh);
    let walls: BTreeSet<[u32; 3]> = mesh
        .tris
        .iter()
        .filter(|t| !is_floor(t))
        .flatten()
        .map(|&p| bits(p))
        .collect();
    let floors: Vec<&[Vec3; 3]> = mesh.tris.iter().filter(|t| is_floor(t)).collect();
    let rim = f64::from(shape.ground_setback() + RIM_WIDTH);
    let mut failures = Vec::new();
    let mut checked = 0_usize;
    for cut in diagonal_cuts(map) {
        let (n, u, c) = (cut.normal(), cut.along_axis(), cut.foot());
        let along = |p: Vec3| u.0 * f64::from(p.x) + u.1 * f64::from(p.z);
        let depth = |p: Vec3| n.0 * f64::from(p.x) + n.1 * f64::from(p.z) - c;
        let [p2, p1] = cut.foot_ends();
        let (a0, a1) = (
            u.0 * f64::from(p2.0) + u.1 * f64::from(p2.1),
            u.0 * f64::from(p1.0) + u.1 * f64::from(p1.1),
        );
        let (y_foot, y_rim) = (cliff_level_height(cut.lb), cliff_level_height(cut.t_hi));
        let mut rim_vertices = 0_usize;
        for &p in floors.iter().copied().flatten() {
            if along(p) < a0 - tau || along(p) > a1 + tau {
                continue;
            }
            let on_foot = p.y == y_foot && depth(p).abs() <= tau;
            let on_rim = cut.rim() && p.y == y_rim && (depth(p) + rim).abs() <= tau;
            rim_vertices += usize::from(on_rim);
            if on_foot || on_rim {
                checked += 1;
                if !walls.contains(&bits(p)) {
                    let line = if on_foot { "foot" } else { "rim-top" };
                    failures.push(format!(
                        "cut {:?}: floor vertex {p} on the {line} line is no wall vertex",
                        cut.cell
                    ));
                }
            }
        }
        // The high floor stops at the chamfer's rim top, so the rim-top line carries floor
        // vertices: at least the anchor behind the cut cell's centre.
        if cut.rim() && rim_vertices == 0 {
            failures.push(format!(
                "cut {:?}: no floor vertex on its rim-top line",
                cut.cell
            ));
        }
        for (gx, gy) in touched_dual_cells(&cut) {
            let (signed, total) = floors
                .iter()
                .filter(|t| {
                    let centroid = (t[0] + t[1] + t[2]) / 3.0;
                    (centroid.x - gx as f32).abs() < 0.5 && (centroid.z - gy as f32).abs() < 0.5
                })
                .map(|t| (t[1] - t[0]).cross(t[2] - t[0]).y * 0.5)
                .fold((0.0_f32, 0.0_f32), |(s, a), area| {
                    (s + area, a + area.abs())
                });
            if f64::from(total - signed) > tau * 4.0 {
                failures.push(format!(
                    "cut {:?}: dual cell ({gx}, {gy}) has floor turned over ({signed} of {total})",
                    cut.cell
                ));
            }
        }
    }
    println!("  {checked} floor vertices on a cut's lines checked");
    failures
}

#[test]
fn chamfer_floors_and_walls_share_their_edges_showcase_canyon() {
    let failures = shared_edge_failures(&showcase_canyon(), shipped_cliff_shape());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn chamfer_floors_and_walls_share_their_edges_diagonal_fixture() {
    let failures = shared_edge_failures(&diagonal_fixture(), shipped_cliff_shape());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// --- T-S4 ----------------------------------------------------------------------------------------

/// T-S4 (plan §4.1, a guard): the fixture's chunk seams are watertight; its runs 11 and 14 put
/// cut centres on the seam `x = 15.5`, run 11 at two stacked levels.
#[test]
fn chunk_seams_through_a_run_are_watertight() {
    let map = diagonal_fixture();
    let on_seam: Vec<(i32, i32)> = diagonal_cuts(&map)
        .iter()
        .map(|c| c.cell)
        .filter(|&(x, _)| x == 15)
        .collect();
    assert!(
        on_seam.len() >= 3,
        "premise: cut centres on the seam x = 15.5, found {on_seam:?}"
    );
    let leaks = terrain_mesh::leaky_chunk_seams(&map);
    assert!(leaks.is_empty(), "{}", leaks.join("\n"));
}

// --- T-K′ ----------------------------------------------------------------------------------------

/// Every distinct terrain radius of a ground unit archetype (a mobile `UnitSphere`, not a
/// structure's dome) in the shipped catalog, read through the runtime loader (charter §3.3: no
/// archetype is named), with how many archetypes have it: the filter `CliffShape::for_units`
/// derives the mesher's setback from, larva and eggs included (Amendment 4, B-299).
fn ground_radii() -> BTreeMap<u32, usize> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let definition = BattleDefinition::load(&assets, DEFAULT_BATTLE_SCENARIO.as_ref())
        .expect("the shipped battle loads");
    let catalog = &definition.catalogs.units;
    let mut radii = BTreeMap::new();
    for archetype in catalog.archetypes() {
        if archetype.default_locomotion.mover_type != MoverType::Air
            && matches!(archetype.shape, ShapeKind::UnitSphere)
        {
            *radii
                .entry(
                    archetype
                        .default_locomotion
                        .terrain_radius
                        .to_f32()
                        .to_bits(),
                )
                .or_insert(0) += 1;
        }
    }
    radii
}

/// The cliff edges around cell `(x, y)`: every cell edge in its 3x3 block between two cells of
/// different marching levels where neither is a ramp, as segments `(a, b)` in world XZ. A body
/// whose disc reaches none of them stands clear of every cliff (the simulation's walls are the
/// cells' edges, `sim_map::pathfinding`).
fn cliff_edges_around(map: &GameMap, x: i32, y: i32) -> Vec<((f32, f32), (f32, f32))> {
    let level = |cx: i32, cy: i32| -> Option<i32> {
        let (Ok(ux), Ok(uy)) = (u32::try_from(cx), u32::try_from(cy)) else {
            return Some(-1);
        };
        let Ok(cell) = map.cell(ux, uy) else {
            return Some(-1);
        };
        if map.ramp_profile(ux, uy).is_some() {
            None
        } else if cell.terrain_kind == sim_map::grid::TerrainKind::Abyss {
            Some(-1)
        } else {
            Some(i32::from(cell.cliff_level.0))
        }
    };
    let cliff = |a: (i32, i32), b: (i32, i32)| match (level(a.0, a.1), level(b.0, b.1)) {
        (Some(la), Some(lb)) => la != lb,
        _ => false,
    };
    let mut edges = Vec::new();
    for cy in y - 1..=y + 1 {
        for cx in x - 1..=x + 1 {
            let (fx, fy) = (cx as f32, cy as f32);
            if cx < x + 1 && cliff((cx, cy), (cx + 1, cy)) {
                edges.push(((fx + 1.0, fy), (fx + 1.0, fy + 1.0)));
            }
            if cy < y + 1 && cliff((cx, cy), (cx, cy + 1)) {
                edges.push(((fx, fy + 1.0), (fx + 1.0, fy + 1.0)));
            }
        }
    }
    edges
}

/// Distance from point `p` to segment `(a, b)`.
fn segment_distance(p: (f32, f32), (a, b): ((f32, f32), (f32, f32))) -> f32 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let s = (((p.0 - a.0) * ex + (p.1 - a.1) * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
    let (qx, qy) = (a.0 + s * ex - p.0, a.1 + s * ey - p.1);
    (qx * qx + qy * qy).sqrt()
}

/// The largest drop under a body of each radius (by its bits) and where: in uncut cells, in cut
/// cells, and in the quadrants of uncut cells that the mesher draws with a convex 45° half cut.
#[derive(Debug, Default)]
struct BrinkDrops {
    uncut: BTreeMap<u32, (f32, (f32, f32))>,
    cut: BTreeMap<u32, (f32, (f32, f32))>,
    convex: BTreeMap<u32, (f32, (f32, f32))>,
}

/// Which quadrants of cell `(x, y)` (bottom-left, bottom-right, top-right, top-left) are a lone
/// high corner of their dual cell at some threshold: corners the mesher draws with the convex
/// 45° cut through the two edge midpoints, which removes solid below the plateau's floor (module
/// documentation of `mesher.rs`, W1). That cut is the same before and after this plan wherever no
/// full cut replaces it, and a body at the corner stands over its foot: the terrain plan's brink
/// limit was set for straight walls, so T-K′ reports these quadrants beside the limit instead of
/// holding them to it.
///
/// Each quadrant also says whether its dual cell holds a ramp corner (`Some(true)`), the one case
/// the simulation's bevel does not clip (plan `2026-12-02-diagonal-cliff-walkability` A3.10).
fn convex_quadrants(map: &GameMap, x: i32, y: i32) -> [Option<bool>; 4] {
    // Quadrant q of the cell lies in the dual cell centred on the cell's corner q, where the cell
    // is corner (q + 2) % 4.
    let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
    let mut convex = [None; 4];
    for (q, &(di, dj)) in corners.iter().enumerate() {
        let (levels, ramp_mask) = dual_corner_levels(map, di as u32, dj as u32);
        let k = (q + 2) % 4;
        convex[q] =
            (levels[k] > levels[(k + 1) % 4].max(levels[(k + 3) % 4])).then_some(ramp_mask != 0);
    }
    convex
}

/// The quadrant (bottom-left, bottom-right, top-right, top-left) of cell `(x, y)` that point `p`
/// lies in; a point on a quadrant boundary is in every quadrant it touches.
fn quadrants_of(x: i32, y: i32, p: (f32, f32)) -> [bool; 4] {
    let (fx, fy) = (p.0 - x as f32, p.1 - y as f32);
    let (left, right, bottom, top) = (fx <= 0.5, fx >= 0.5, fy <= 0.5, fy >= 0.5);
    [left && bottom, right && bottom, right && top, left && top]
}

/// Whether the simulation admits a body of terrain radius `r` with its centre at `p` (world XZ):
/// `sim_map`'s wall contact finds no wall within `r` and the segment predicate lets it stand.
fn simulation_admits(map: &GameMap, pathfinder: &mut Pathfinder, p: (f32, f32), r: f32) -> bool {
    let at = SimVec2::new(SimScalar::from_num(p.0), SimScalar::from_num(p.1));
    let request = PathRequestWithVision {
        start: at,
        goal: at,
        radius: SimScalar::from_num(r),
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: sim_map::TerrainClass::GROUND,
    };
    pathfinder.wall_contact(map, &request, at).is_none()
        && pathfinder.segment_is_passable(map, &request, at, at)
}

/// A segment `(a, b)` in world XZ.
type Segment = ((f32, f32), (f32, f32));

/// The simulation's fixed-point step, world units: brink samples stand this far beyond a body's
/// radius from the nearest wall, the closest centre the simulation can admit.
const FIXED_POINT_STEP: f32 = 1.0 / 4096.0;

/// Steps per cell along each cliff edge, and per half turn round each edge end, of T-K′'s brink
/// samples (Amendment 4, D-A5).
const BRINK_SAMPLES: u32 = 64;

/// T-K′'s candidate centres for a body of radius `r` in cell `(x, y)` whose block has cliff edges
/// `edges`: the `1/16` lattice of the cell (its interior), and the brink samples of D-A5, the
/// analytic worst case: every `1/64` along each edge, `r + 2⁻¹²` from it on both sides, and every
/// `π/64` on the circle of that radius round each edge end (the concave corners and junction
/// vertices). Only candidates inside the cell are returned.
fn candidate_centres(x: i32, y: i32, r: f32, edges: &[Segment]) -> Vec<(f32, f32)> {
    let step = 1.0 / BRINK_LATTICE as f32;
    let mut centres = Vec::new();
    for j in 0..=BRINK_LATTICE {
        for i in 0..=BRINK_LATTICE {
            centres.push((x as f32 + i as f32 * step, y as f32 + j as f32 * step));
        }
    }
    let reach = r + FIXED_POINT_STEP;
    for &(a, b) in edges {
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let (nx, ny) = (-ey, ex);
        for k in 0..=BRINK_SAMPLES {
            let t = k as f32 / BRINK_SAMPLES as f32;
            let (px, py) = (a.0 + ex * t, a.1 + ey * t);
            centres.push((px + nx * reach, py + ny * reach));
            centres.push((px - nx * reach, py - ny * reach));
        }
        for end in [a, b] {
            for k in 0..2 * BRINK_SAMPLES {
                let angle = std::f32::consts::PI * k as f32 / BRINK_SAMPLES as f32;
                centres.push((end.0 + reach * angle.cos(), end.1 + reach * angle.sin()));
            }
        }
    }
    let inside = |p: &(f32, f32)| {
        p.0 >= x as f32 && p.0 <= x as f32 + 1.0 && p.1 >= y as f32 && p.1 <= y as f32 + 1.0
    };
    centres.retain(inside);
    centres
}

/// T-K′'s measure on `mesh`, the drawing of `map`: every walkable plateau cell near a cliff,
/// every candidate centre ([`candidate_centres`]) that the simulation admits for each terrain
/// radius. The cliff edges of the cell's block are a first, cheaper filter: the simulation's
/// walls include them, so a centre within `r` of one is never admitted.
///
/// With `limit_bevels` (T-K″) a convex quadrant is held to the limit too, unless its dual cell
/// holds a ramp corner.
fn brink_drops(
    map: &GameMap,
    mesh: &MapMesh,
    radii: &BTreeMap<u32, usize>,
    limit_bevels: bool,
) -> (BrinkDrops, Vec<String>) {
    let mut pathfinder = Pathfinder::new(map);
    let cuts: BTreeMap<(i32, i32), DiagonalCut> = diagonal_cuts(map)
        .into_iter()
        .map(|c| (c.cell, c))
        .collect();
    let mut drops = BrinkDrops::default();
    let mut failures = Vec::new();
    for y in 0..map.height() as i32 {
        for x in 0..map.width() as i32 {
            let (ux, uy) = (x as u32, y as u32);
            let cell = map.cell(ux, uy).expect("the cell lies on the map");
            if cell.terrain_kind == sim_map::grid::TerrainKind::Abyss
                || map.ramp_profile(ux, uy).is_some()
            {
                continue;
            }
            let edges = cliff_edges_around(map, x, y);
            if edges.is_empty() {
                // No cliff edge within a cell: the drawn floor is the cell's own (a cut's band
                // reaches 0.523 from its cell's centre, inside the block of every cell it covers).
                continue;
            }
            let surface = cliff_level_height(i32::from(cell.cliff_level.0));
            let cut = cuts.get(&(x, y));
            let convex = convex_quadrants(map, x, y);
            for &radius_bits in radii.keys() {
                let r = f32::from_bits(radius_bits);
                for p in candidate_centres(x, y, r, &edges) {
                    if edges.iter().any(|&e| segment_distance(p, e) < r)
                        || !simulation_admits(map, &mut pathfinder, p, r)
                    {
                        continue;
                    }
                    let Some(top) = mesh.top_at(ux, uy, p.0, p.1) else {
                        failures.push(format!("no terrain under {p:?} in cell ({x}, {y})"));
                        continue;
                    };
                    let drop = surface - top;
                    let quadrants = quadrants_of(x, y, p);
                    let convex_here = || quadrants.iter().zip(convex).filter(|(&inside, _)| inside);
                    let in_convex = convex_here().any(|(_, c)| c.is_some());
                    let beside_ramp = convex_here().any(|(_, c)| c == Some(true));
                    let convex_bound = if limit_bevels && !beside_ramp {
                        BRINK_LIMIT
                    } else {
                        f32::INFINITY
                    };
                    let (bound, slot) = match cut {
                        Some(_) => (BRINK_LIMIT, &mut drops.cut),
                        None if in_convex => (convex_bound, &mut drops.convex),
                        None => (BRINK_LIMIT, &mut drops.uncut),
                    };
                    let entry = slot.entry(radius_bits).or_insert((0.0, p));
                    if drop > entry.0 {
                        *entry = (drop, p);
                    }
                    if drop > bound {
                        failures.push(format!(
                            "radius {r}: the terrain under {p:?} in {} cell ({x}, {y}) lies \
                             {drop:.4} below the surface (bound {bound})",
                            if cut.is_some() { "cut" } else { "uncut" }
                        ));
                    }
                }
            }
        }
    }
    (drops, failures)
}

/// T-K′ on `map` drawn in `shape`, for bodies of the radii `radii`: prints the per-radius maxima
/// and fails on a drop beyond its bound.
fn assert_brink_drops_with(
    name: &str,
    map: &GameMap,
    shape: CliffShape,
    radii: &BTreeMap<u32, usize>,
    limit_bevels: bool,
) {
    let archetypes: usize = radii.values().sum();
    let mesh = MapMesh::build_with(map, shape);
    let (drops, failures) = brink_drops(map, &mesh, radii, limit_bevels);
    println!(
        "{name}: {archetypes} ground archetypes, {} radii, ground setback {}, jitter {}",
        radii.len(),
        shape.ground_setback(),
        shape.jitter()
    );
    for (&bits, &count) in radii {
        let show = |slot: &BTreeMap<u32, (f32, (f32, f32))>| {
            slot.get(&bits).map_or("none".to_owned(), |(d, p)| {
                format!("{d:.4} at ({:.4}, {:.4})", p.0, p.1)
            })
        };
        println!(
            "  radius {:.4} ({count} archetypes): uncut cells {}, cut cells {}, convex half \
             cuts {}",
            f32::from_bits(bits),
            show(&drops.uncut),
            show(&drops.cut),
            show(&drops.convex)
        );
    }
    assert!(
        failures.is_empty(),
        "{name}: {} body centres over a drop beyond its bound, e.g.:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// T-K′ on `map` in the shipped catalog's shape, for every ground radius of the catalog.
fn assert_brink_drops(name: &str, map: &GameMap, limit_bevels: bool) {
    assert_brink_drops_with(
        name,
        map,
        shipped_cliff_shape(),
        &ground_radii(),
        limit_bevels,
    );
}

#[test]
fn brink_drop_where_the_simulation_admits_a_body_showcase_canyon() {
    assert_brink_drops("showcase_canyon", &showcase_canyon(), false);
}

#[test]
fn brink_drop_where_the_simulation_admits_a_body_diagonal_fixture() {
    assert_brink_drops("diagonal_fixture", &diagonal_fixture(), false);
}

#[test]
fn brink_drop_at_bevels_where_the_simulation_admits_a_body_showcase_canyon() {
    assert_brink_drops("showcase_canyon", &showcase_canyon(), true);
}

#[test]
fn brink_drop_at_bevels_where_the_simulation_admits_a_body_diagonal_fixture() {
    assert_brink_drops("diagonal_fixture", &diagonal_fixture(), true);
}

#[test]
fn brink_drop_at_bevels_where_the_simulation_admits_a_body_bevel_fixture() {
    assert_brink_drops("bevel_fixture", &bevel::bevel_fixture(), true);
}

// -------------------------------------------------------------------------------------------------
// T-C (Amendment 4, B-302)
// -------------------------------------------------------------------------------------------------

/// The marching level of cell `(x, y)` as the tests read it: `None` for a ramp, -1 for the abyss
/// and every cell off the map.
fn test_level(map: &GameMap, x: i32, y: i32) -> Option<i32> {
    let (Ok(ux), Ok(uy)) = (u32::try_from(x), u32::try_from(y)) else {
        return Some(-1);
    };
    let Ok(cell) = map.cell(ux, uy) else {
        return Some(-1);
    };
    if map.ramp_profile(ux, uy).is_some() {
        None
    } else if cell.terrain_kind == sim_map::grid::TerrainKind::Abyss {
        Some(-1)
    } else {
        Some(i32::from(cell.cliff_level.0))
    }
}

/// One wall column of T-C: the cell edge between two cells of different levels, neither a ramp,
/// as its midpoint and whether the dual edge it lies on runs along X (`along_x`, the two cells
/// side by side in X).
#[derive(Debug, Clone, Copy)]
struct Column {
    midpoint: (f32, f32),
    along_x: bool,
}

/// Every wall column of `map` that both of its dual cells draw from the midpoint's profile: the
/// cell edges between two non-ramp cells of different levels (the map's border included), except
/// where a corner cell of either dual cell has a full cut, whose chamfer replaces the midpoint
/// (D-2).
fn wall_columns(map: &GameMap) -> Vec<Column> {
    let cut_cells: BTreeSet<(i32, i32)> = diagonal_cuts(map).iter().map(|c| c.cell).collect();
    let near_cut = |x0: i32, y0: i32, x1: i32, y1: i32| {
        (x0..=x1).any(|x| (y0..=y1).any(|y| cut_cells.contains(&(x, y))))
    };
    let mut columns = Vec::new();
    let (w, h) = (map.width() as i32, map.height() as i32);
    for y in -1..=h {
        for x in -1..=w {
            let here = test_level(map, x, y);
            // The edge x + 1 between (x, y) and (x + 1, y): dual cells (x + 1, y) and (x + 1, y + 1).
            if let (Some(a), Some(b)) = (here, test_level(map, x + 1, y)) {
                if a != b && (a >= 0 || b >= 0) && !near_cut(x - 1, y - 1, x + 2, y + 1) {
                    columns.push(Column {
                        midpoint: (x as f32 + 1.0, y as f32 + 0.5),
                        along_x: true,
                    });
                }
            }
            if let (Some(a), Some(b)) = (here, test_level(map, x, y + 1)) {
                if a != b && (a >= 0 || b >= 0) && !near_cut(x - 1, y - 1, x + 1, y + 2) {
                    columns.push(Column {
                        midpoint: (x as f32 + 0.5, y as f32 + 1.0),
                        along_x: false,
                    });
                }
            }
        }
    }
    columns
}

/// T-C on `map`: every failure, as text, and the number of columns compared.
fn column_failures(map: &GameMap) -> (Vec<String>, usize) {
    let mesh = MapMesh::build_with(map, shipped_cliff_shape());
    // Wall vertices bucketed by the bits of their coordinate across the dual edge's line.
    let mut by_line: BTreeMap<(bool, u32), Vec<(usize, usize)>> = BTreeMap::new();
    let walls: Vec<&[Vec3; 3]> = mesh.tris.iter().filter(|t| !is_floor(t)).collect();
    for (ti, t) in walls.iter().enumerate() {
        for (vi, p) in t.iter().enumerate() {
            by_line
                .entry((true, p.z.to_bits()))
                .or_default()
                .push((ti, vi));
            by_line
                .entry((false, p.x.to_bits()))
                .or_default()
                .push((ti, vi));
        }
    }
    let mut failures = Vec::new();
    let columns = wall_columns(map);
    for column in &columns {
        let (mx, mz) = column.midpoint;
        // A column on a dual edge along X lies on the line z = mz; its rows stand within half a
        // cell of the midpoint along the line.
        let (line, key, centre) = if column.along_x {
            (mz, (true, mz.to_bits()), mx)
        } else {
            (mx, (false, mx.to_bits()), mz)
        };
        let across = |p: Vec3| if column.along_x { p.z } else { p.x };
        let along = |p: Vec3| if column.along_x { p.x } else { p.z };
        let mut sides: [BTreeSet<[u32; 3]>; 2] = [BTreeSet::new(), BTreeSet::new()];
        for &(ti, vi) in by_line.get(&key).map_or(&[][..], Vec::as_slice) {
            let t = walls[ti];
            let p = t[vi];
            if (along(p) - centre).abs() > 0.5 {
                continue;
            }
            let off = t.iter().map(|&q| across(q) - line).find(|d| d.abs() > 1e-6);
            let Some(off) = off else {
                continue;
            };
            sides[usize::from(off > 0.0)].insert(bits(p));
        }
        let polyline = |side: &BTreeSet<[u32; 3]>| -> BTreeMap<u32, (f32, f32)> {
            side.iter()
                .map(|v| (v[1], (f32::from_bits(v[0]), f32::from_bits(v[2]))))
                .collect()
        };
        let (a, b) = (polyline(&sides[0]), polyline(&sides[1]));
        if let Some(problem) = column_mismatch(&a, &b).or_else(|| column_mismatch(&b, &a)) {
            failures.push(format!("column at ({mx}, {mz}): {problem}"));
        }
    }
    (failures, columns.len())
}

/// How the vertices `a` of one dual cell's strips on a column (by altitude bits, then world
/// XZ) disagree with `b`, the other dual cell's: a row at an altitude both draw must be the same
/// vertex bit for bit (D-A2), and a vertex at an altitude only `a` draws must lie on `b`'s
/// polyline. Such a vertex is a strip's sample of its column at a row height of the strip's
/// other end (`emit_wall_strip` adds one per distinct height of either profile), the linear
/// interpolation of the column's own rows, so it opens no crack; it may carry the rounding of
/// one interpolation, `1e-5` world units.
fn column_mismatch(a: &BTreeMap<u32, (f32, f32)>, b: &BTreeMap<u32, (f32, f32)>) -> Option<String> {
    let mut b_rows: Vec<(f32, (f32, f32))> =
        b.iter().map(|(&y, &xz)| (f32::from_bits(y), xz)).collect();
    b_rows.sort_by(|p, q| p.0.total_cmp(&q.0));
    for (&y_bits, &xz) in a {
        let y = f32::from_bits(y_bits);
        if let Some(&other) = b.get(&y_bits) {
            if (other.0.to_bits(), other.1.to_bits()) != (xz.0.to_bits(), xz.1.to_bits()) {
                return Some(format!("row at y {y}: {xz:?} against {other:?}"));
            }
            continue;
        }
        let above = b_rows.iter().find(|r| r.0 > y);
        let below = b_rows.iter().rev().find(|r| r.0 < y);
        let (Some(&(y1, p1)), Some(&(y0, p0))) = (above, below) else {
            return Some(format!(
                "vertex at y {y} {xz:?} beyond the other side's rows"
            ));
        };
        let t = (y - y0) / (y1 - y0);
        let expected = (p0.0 + (p1.0 - p0.0) * t, p0.1 + (p1.1 - p0.1) * t);
        if (expected.0 - xz.0).abs() > 1e-5 || (expected.1 - xz.1).abs() > 1e-5 {
            return Some(format!(
                "vertex at y {y} {xz:?} off the other side's polyline ({expected:?})"
            ));
        }
    }
    None
}

fn assert_columns_agree(name: &str, map: &GameMap) {
    let (failures, columns) = column_failures(map);
    println!("{name}: {columns} wall columns, {} differ", failures.len());
    assert!(columns > 0, "{name}: premise: the map has wall columns");
    assert!(
        failures.is_empty(),
        "{name}: {} wall columns differ between their dual cells, e.g.:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn wall_columns_agree_across_run_splits_showcase_canyon() {
    assert_columns_agree("showcase_canyon", &showcase_canyon());
}

#[test]
fn wall_columns_agree_across_run_splits_default_arena() {
    assert_columns_agree("default_arena", &default_arena());
}

#[test]
fn wall_columns_agree_across_run_splits_diagonal_fixture() {
    assert_columns_agree("diagonal_fixture", &diagonal_fixture());
}

#[test]
fn wall_columns_agree_across_run_splits_bevel_fixture() {
    assert_columns_agree("bevel_fixture", &bevel::bevel_fixture());
}

// -------------------------------------------------------------------------------------------------
// T-H (Amendment 4, B-302 and F3)
// -------------------------------------------------------------------------------------------------

/// Lattice steps per cell of T-H.
const HOLE_LATTICE: u32 = 64;

/// T-H on `map`: the lattice points of non-abyss cells that no triangle covers, beyond the band
/// `band` beside every void cell (the abyss and the map's border), grouped by cell.
fn uncovered_points(
    map: &GameMap,
    mesh: &MapMesh,
    band: f32,
) -> BTreeMap<(i32, i32), (usize, (f32, f32))> {
    let per_cell = HOLE_LATTICE as usize;
    let (width, height) = (map.width() as usize, map.height() as usize);
    let stride = width * per_cell + 1;
    let mut covered = vec![false; stride * (height * per_cell + 1)];
    let step = 1.0 / HOLE_LATTICE as f32;
    // PERFORMANCE RATIONALE:
    // Why: one `top_at` query per lattice point is 17 million queries of a few dozen triangles.
    // What: each triangle marks the lattice points of its bounding box that it covers, with the
    // predicate `top_at` uses.
    // Trade-off: a map-sized bitmap in the test, against a test that runs in seconds.
    for t in &mesh.tris {
        let (min_x, max_x) = t
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| {
                (a.min(p.x), b.max(p.x))
            });
        let (min_z, max_z) = t
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| {
                (a.min(p.z), b.max(p.z))
            });
        let i0 = ((min_x * HOLE_LATTICE as f32).floor().max(0.0)) as usize;
        let i1 = ((max_x * HOLE_LATTICE as f32).ceil().max(0.0) as usize).min(stride - 1);
        let j0 = ((min_z * HOLE_LATTICE as f32).floor().max(0.0)) as usize;
        let j1 = ((max_z * HOLE_LATTICE as f32).ceil().max(0.0) as usize).min(height * per_cell);
        for j in j0..=j1 {
            for i in i0..=i1 {
                let slot = &mut covered[j * stride + i];
                if !*slot
                    && terrain_mesh::vertical_hit(i as f32 * step, j as f32 * step, t).is_some()
                {
                    *slot = true;
                }
            }
        }
    }
    let mut holes: BTreeMap<(i32, i32), (usize, (f32, f32))> = BTreeMap::new();
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            if test_level(map, x, y) == Some(-1) {
                continue;
            }
            let mut void_edges = Vec::new();
            for cy in y - 1..=y + 1 {
                for cx in x - 1..=x + 1 {
                    if test_level(map, cx, cy) == Some(-1) {
                        let (fx, fy) = (cx as f32, cy as f32);
                        void_edges.extend([
                            ((fx, fy), (fx + 1.0, fy)),
                            ((fx + 1.0, fy), (fx + 1.0, fy + 1.0)),
                            ((fx, fy + 1.0), (fx + 1.0, fy + 1.0)),
                            ((fx, fy), (fx, fy + 1.0)),
                        ]);
                    }
                }
            }
            // The corners the mesher cuts at 45° above the void: a lone high corner whose two
            // edge neighbours in its dual cell are void draws nothing beyond the cut (the abyss
            // canyon's convex corner), and its wall stands the void setback behind the line
            // through the two edge midpoints, along each axis.
            let void_corners: Vec<(f32, f32)> = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)]
                .iter()
                .enumerate()
                .filter_map(|(q, &(di, dj))| {
                    let (levels, _) = dual_corner_levels(map, di as u32, dj as u32);
                    let k = (q + 2) % 4;
                    let neighbours = levels[(k + 1) % 4].max(levels[(k + 3) % 4]);
                    (neighbours < 0 && levels[k] > neighbours).then(|| {
                        let o = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][q];
                        (o.0, o.1)
                    })
                })
                .collect();
            for j in 0..=per_cell {
                for i in 0..=per_cell {
                    let (gi, gj) = (x as usize * per_cell + i, y as usize * per_cell + j);
                    if covered[gj * stride + gi] {
                        continue;
                    }
                    let p = (gi as f32 * step, gj as f32 * step);
                    if void_edges.iter().any(|&e| segment_distance(p, e) <= band) {
                        continue;
                    }
                    let (u, v) = (p.0 - x as f32 - 0.5, p.1 - y as f32 - 0.5);
                    if void_corners
                        .iter()
                        .any(|&(ox, oy)| ox * u + oy * v >= 0.5 - band)
                    {
                        continue;
                    }
                    let entry = holes.entry((x, y)).or_insert((0, p));
                    entry.0 += 1;
                }
            }
        }
    }
    holes
}

/// The band beside a void edge that T-H leaves open: the void setback, and the simulation's
/// fixed-point step.
fn void_band(shape: CliffShape) -> f32 {
    shape.jitter() + 2.0_f32.powi(-12)
}

fn assert_no_holes(name: &str, map: &GameMap) {
    let shape = shipped_cliff_shape();
    let holes = uncovered_points(map, &MapMesh::build_with(map, shape), void_band(shape));
    println!(
        "{name}: {} cells with uncovered lattice points",
        holes.len()
    );
    let failures: Vec<String> = holes
        .iter()
        .map(|((x, y), (count, p))| {
            format!(
                "cell ({x}, {y}): {count} points, e.g. ({:.4}, {:.4})",
                p.0, p.1
            )
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{name}: {} cells with a hole in the drawn surface, e.g.:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn no_hole_in_the_drawn_surface_showcase_canyon() {
    assert_no_holes("showcase_canyon", &showcase_canyon());
}

#[test]
fn no_hole_in_the_drawn_surface_default_arena() {
    assert_no_holes("default_arena", &default_arena());
}

#[test]
fn no_hole_in_the_drawn_surface_diagonal_fixture() {
    assert_no_holes("diagonal_fixture", &diagonal_fixture());
}

#[test]
fn no_hole_in_the_drawn_surface_bevel_fixture() {
    assert_no_holes("bevel_fixture", &bevel::bevel_fixture());
}

// -------------------------------------------------------------------------------------------------
// T-K‴ and T-A4 (Amendment 4, B-299)
// -------------------------------------------------------------------------------------------------

/// The catalog's ground radii and one more body of radius `r`.
fn radii_with(r: f32) -> BTreeMap<u32, usize> {
    let mut radii = ground_radii();
    *radii.entry(r.to_bits()).or_insert(0) += 1;
    radii
}

/// T-K‴ (Amendment 4, D-A1): a catalog with a body smaller than any shipped one needs no code
/// change. The fixtures meshed with `CliffShape::for_bodies(r)` hold every admitted centre of a
/// body of radius `r` within the brink limit, convex bevels included; `r = 0.085` puts the
/// jitter's cap at work (`s = 0.0596 < 0.06`) and the 90° apex's floor (D-A4) inside its dual
/// cell, `r = 0.06` both further (`s = 0.0419`).
#[test]
fn brink_drop_holds_for_a_smaller_catalog_body() {
    for r in [0.085_f32, 0.06] {
        let shape = CliffShape::for_bodies(r);
        assert!(
            shape.jitter() < 0.06 || shape.ground_setback() < 0.06,
            "premise: radius {r} caps the jitter ({shape:?})"
        );
        let radii = radii_with(r);
        assert_brink_drops_with("diagonal_fixture", &diagonal_fixture(), shape, &radii, true);
        assert_brink_drops_with(
            "bevel_fixture",
            &bevel::bevel_fixture(),
            shape,
            &radii,
            true,
        );
    }
}

/// T-A4 (Amendment 4, D-A4, F3): the diagonal fixture's 90° apex is closed for every setback
/// from the terrain plan's to the smallest a catalog could ask for. With `w = s + RIM_WIDTH`,
/// the rim-top lines meet `√2·w` from the apex's dual cell's centre: outside that dual cell for
/// `s = 0.22` (today's drawing), inside it for `s ∈ {0.2, 0.088, 0.06}`, where the apex floor
/// closes it. The whole fixture has no hole (T-H's measure), and every floor vertex on a cut's
/// rim-top line, the apex included, is a wall vertex (T-S3's).
#[test]
fn apex_floor_is_closed_for_any_setback() {
    let mut inside = 0;
    for s in [0.22_f32, 0.2, 0.088, 0.06] {
        let shape = CliffShape::for_bodies(std::f32::consts::SQRT_2 * (s + SETBACK_MARGIN));
        assert!(
            (shape.ground_setback() - s).abs() < 1e-5,
            "premise: setback {s} ({shape:?})"
        );
        inside += usize::from(std::f32::consts::SQRT_2 * (s + RIM_WIDTH) < 0.5);
        let map = diagonal_fixture();
        let holes = uncovered_points(&map, &MapMesh::build_with(&map, shape), void_band(shape));
        assert!(
            holes.is_empty(),
            "setback {s}: holes in {:?}",
            holes.keys().take(12).collect::<Vec<_>>()
        );
        let failures = shared_edge_failures(&map, shape);
        assert!(failures.is_empty(), "setback {s}: {}", failures.join("\n"));
    }
    assert_eq!(inside, 3, "premise: both branches of D-A4 are reached");
}

// -------------------------------------------------------------------------------------------------
// T-BD
// -------------------------------------------------------------------------------------------------

/// The direction `(dx, dy)` from corner `k` (bottom-left, bottom-right, top-right, top-left) of a
/// dual cell towards the dual cell's centre `C`.
fn towards_centre(k: usize) -> (i8, i8) {
    [(1, 1), (-1, 1), (-1, -1), (1, -1)][k % 4]
}

/// What T-BD found on one map.
#[derive(Debug, Default)]
struct BevelAgreement {
    /// Corners drawn as a lone-high half cut at some threshold, and bevelled by the simulation.
    agreed: usize,
    /// Half cuts drawn in dual cells with a ramp corner (not compared).
    ramp_dual_cells: usize,
    /// Full cuts' corners `C` drawn as a half cut at a threshold above the cut's run.
    above_a_cut: usize,
    /// Disagreements.
    failures: Vec<String>,
}

/// T-BD's comparison on `map`: every dual cell, every corner, every threshold of the dual cell's
/// run, the drawing's lone-high half cut against `sim_map`'s bevel.
fn bevel_agreement(map: &GameMap) -> BevelAgreement {
    let mut found = BevelAgreement::default();
    for dj in 0..=map.height() {
        for di in 0..=map.width() {
            let (levels, ramp_mask) = dual_corner_levels(map, di, dj);
            let cells = [
                (di as i32 - 1, dj as i32 - 1),
                (di as i32, dj as i32 - 1),
                (di as i32, dj as i32),
                (di as i32 - 1, dj as i32),
            ];
            for (k, &(cx, cy)) in cells.iter().enumerate() {
                let dir = towards_centre(k);
                let (Ok(ux), Ok(uy)) = (u32::try_from(cx), u32::try_from(cy)) else {
                    continue;
                };
                if ux >= map.width() || uy >= map.height() {
                    continue;
                }
                let neighbours = levels[(k + 1) % 4].max(levels[(k + 3) % 4]);
                let lone_high = (neighbours + 1..=levels[k]).collect::<Vec<i32>>();
                let wide = (i32::from(dir.0), i32::from(dir.1));
                let drawn = lone_high.iter().any(|&t| !full_cut(map, (cx, cy), wide, t));
                let cut_corner = !lone_high.is_empty()
                    && lone_high.iter().any(|&t| full_cut(map, (cx, cy), wide, t));
                let simulated = map.convex_bevels(ux, uy).contains(dir);
                if ramp_mask != 0 {
                    found.ramp_dual_cells += usize::from(drawn);
                    if simulated && ramp_mask & (1 << k) == 0 {
                        found.failures.push(format!(
                            "dual cell ({di}, {dj}): the simulation bevels ({cx}, {cy}) {dir:?} \
                             beside a ramp corner"
                        ));
                    }
                    continue;
                }
                match (drawn, simulated) {
                    (true, true) => found.agreed += 1,
                    (false, false) => {}
                    (true, false) if cut_corner => found.above_a_cut += 1,
                    (true, false) => found.failures.push(format!(
                        "dual cell ({di}, {dj}): the mesher draws a half cut at ({cx}, {cy}) \
                         {dir:?}, the simulation has no bevel (levels {levels:?})"
                    )),
                    (false, true) => found.failures.push(format!(
                        "dual cell ({di}, {dj}): the simulation bevels ({cx}, {cy}) {dir:?}, the \
                         mesher draws no half cut (levels {levels:?})"
                    )),
                }
            }
        }
    }
    found
}

/// T-BD on `map`: prints the counts and fails on a disagreement; on a shipped map no dual cell
/// with a ramp corner draws a half cut and no cut's corner draws one above its run (stop rule
/// S-4 of the amendment).
fn assert_bevels_agree(name: &str, map: &GameMap, shipped: bool) {
    let found = bevel_agreement(map);
    let bevels: usize = (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| (x, y)))
        .map(|(x, y)| map.convex_bevels(x, y).len())
        .sum();
    println!(
        "{name}: {bevels} bevels, {} drawn half cuts agree, {} in dual cells with a ramp corner, \
         {} at a cut's corner above its run, {} disagreements",
        found.agreed,
        found.ramp_dual_cells,
        found.above_a_cut,
        found.failures.len()
    );
    assert_eq!(found.agreed, bevels, "{name}: every bevel is drawn");
    if shipped {
        assert_eq!(
            (found.ramp_dual_cells, found.above_a_cut),
            (0, 0),
            "{name}: a shipped map has no ramp-corner half cut and no half cut above a cut's run"
        );
    }
    assert!(
        found.failures.is_empty(),
        "{name}: {} disagreements, e.g.:\n{}",
        found.failures.len(),
        found
            .failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn the_simulation_bevels_where_the_mesher_cuts_showcase_canyon() {
    assert_bevels_agree("showcase_canyon", &showcase_canyon(), true);
}

#[test]
fn the_simulation_bevels_where_the_mesher_cuts_default_arena() {
    assert_bevels_agree("default_arena", &default_arena(), true);
}

#[test]
fn the_simulation_bevels_where_the_mesher_cuts_diagonal_fixture() {
    assert_bevels_agree("diagonal_fixture", &diagonal_fixture(), false);
}

#[test]
fn the_simulation_bevels_where_the_mesher_cuts_bevel_fixture() {
    assert_bevels_agree("bevel_fixture", &bevel::bevel_fixture(), false);
}
