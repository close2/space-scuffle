//! The bevel fixture and an independent statement of the convex-bevel rule, for the `sim_map`,
//! `sim_core` and `client` tests of plan `docs/plans/2026-12-02-diagonal-cliff-walkability.md`
//! Amendment 3 (A3.6, "Support"; bug B-250, owner question Q0146 (b)).
//!
//! # Responsibility
//! - [`bevel_fixture`]: a map built cell by cell with every kind of convex plateau corner the
//!   amendment names: a one-cell pillar, a 2x2 plateau, a one-wide ridge with tips, a one-wide L
//!   turn and jog, a saddle, a two-level corner, void-side corners, the map's corners, a corner
//!   whose dual cell has a ramp corner (excluded), a staircase whose full cuts take their corners
//!   (no bevel there), and two large plateaus whose corner cells hold footprints.
//! - [`independent_bevels`]: Amendment 3's rule D-1′ re-implemented from the plan text, reading
//!   the map's cells directly and never calling `sim_map::diagonal` (the cut test is
//!   `support/diagonal.rs`'s independent statement of the cut rule), so a predicate that bevels the
//!   wrong corners fails against it instead of agreeing with itself.
//! - The geometry of a bevel `V`: its corner `C`, its toe `dx·x + dy·y = κ` with
//!   `κ = dx·Cx + dy·Cy − ½`, the open triangle `T_V = {C, B, L}` beyond it, and exact distances
//!   behind the toe.
//! - The shipped footprint shapes, read by property from `assets/catalog/structures.ron` and
//!   `assets/catalog/placement_rules.ron` (charter §3.3: no structure or node is named).
//!
//! # How tests use it
//! Include it with `#[path = "support/bevel.rs"]` beside `support/diagonal.rs` included as
//! `mod diagonal` at the crate root (from `sim_core`'s and `client`'s tests with
//! `#[path = "../../sim_map/tests/support/..."]`). Each binary uses a subset.
//!
//! # Coordinates
//! Grid cells and world units coincide: a cell `(x, y)` spans `[x, x + 1] x [y, y + 1]`.

#![allow(
    dead_code,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "test support: each binary uses a subset, and a broken fixture fails the test loudly"
)]

use std::path::PathBuf;

use serde::Deserialize;
use sim_map::{ConvexBevel, GameMap, RampDir, ResourceKind, TerrainKind};
use sim_types::{FootprintShape, QuarterOutline, SimScalar, SimVec2};

use crate::diagonal::{abyss, ground, independent_cut_of, ramp_cell};

/// Width of the bevel fixture in cells.
pub const BEVEL_FIXTURE_WIDTH: u32 = 48;

/// Height of the bevel fixture in cells.
pub const BEVEL_FIXTURE_HEIGHT: u32 = 36;

/// The cells of [`bevel_fixture`], row 0 (`y = 0`) first and column `x` at character `x`: `0` to
/// `2` a plateau of that level, `a` abyss, `n` a level-0 ramp cell ascending north.
///
/// The features, each on level-0 ground at least one cell from the next:
/// - `(3, 3)`: a one-cell pillar (four bevels, drawn as a diamond).
/// - `x 7..=8, y 3..=4`: a 2x2 plateau.
/// - `x 12..=17, y 3`: a one-wide ridge; each tip holds two bevels meeting at an edge midpoint.
/// - `x 21..=25, y 3` with `x 25, y 4..=7`: a one-wide L turn.
/// - `x 29..=32, y 3` with `x 32..=35, y 4`: a one-wide jog.
/// - `(3, 9)` and `(4, 10)`: a saddle, two bevels at the point `(4, 10)`.
/// - `x 8..=11, y 8..=10` at level 1 holding `x 8..=10, y 8..=10` at level 2: two-level corners
///   (`X` 2, `L₁` 1, `L₂` 0) at `(10, 10)` and `(10, 8)`.
/// - `x 16..=19, y 8..=11`: abyss round the level-1 plateau `x 17..=18, y 9..=10`, whose four
///   corners are bevelled towards the void.
/// - `x 22..=23, y 8..=9` with the ramp cell `n` at `(24, 10)`: the corner `(23, 9)` towards
///   `(1, 1)` has a ramp in its dual cell (excluded); the plateau's other corners are bevelled.
/// - `x 28..=34, y 8..=14`: a level-1 staircase `(x − 28) + (y − 8) <= 6`, whose step cells are
///   cut (no bevel at a cut's corner), with bevels at its two ends and its square corner.
/// - `x 3..=12, y 19..=28` and `x 17..=26, y 19..=28`: two 10x10 level-1 plateaus whose corner
///   cells take the shipped footprints (T-BM2, T-BP1).
/// - The map's four corner cells, bevelled towards the void off the map.
pub const BEVEL_FIXTURE_ROWS: [&str; 36] = [
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000100011000111111000111110001111000000000000000",
    "000000011000000000000000010000001111000000000000",
    "000000000000000000000000010000000000000000000000",
    "000000000000000000000000010000000000000000000000",
    "000000000000000000000000010000000000000000000000",
    "000000002221000044440011000011111110000000000000",
    "000100002221000041140011000011111100000000000000",
    "000010002221000041140000n00011111000000000000000",
    "000000000000000044440000000011110000000000000000",
    "000000000000000000000000000011100000000000000000",
    "000000000000000000000000000011000000000000000000",
    "000000000000000000000000000010000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000111111111100001111111111000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
    "000000000000000000000000000000000000000000000000",
];

/// The two large plateaus of [`bevel_fixture`] for footprints: `(x0, y0, side)` in cells.
pub const FOOTPRINT_PLATEAUS: [(u32, u32, u32); 2] = [(3, 19, 10), (17, 19, 10)];

/// The bevel fixture, built from [`BEVEL_FIXTURE_ROWS`]: `4` marks the abyss ring (written `4` in
/// the rows so the ring reads as a box) and `n` the ramp cell.
pub fn bevel_fixture() -> GameMap {
    let mut map = GameMap::new(BEVEL_FIXTURE_WIDTH, BEVEL_FIXTURE_HEIGHT, ground(0))
        .expect("the bevel fixture's size is valid");
    for (y, row) in (0_u32..).zip(BEVEL_FIXTURE_ROWS) {
        assert_eq!(
            row.len(),
            BEVEL_FIXTURE_WIDTH as usize,
            "row {y} has the map's width"
        );
        for (x, symbol) in (0_u32..).zip(row.chars()) {
            let cell = match symbol {
                '4' | 'a' => abyss(),
                'n' => ramp_cell(0, RampDir::North),
                digit => ground(
                    digit
                        .to_digit(10)
                        .and_then(|d| u8::try_from(d).ok())
                        .expect("a plateau level digit"),
                ),
            };
            *map.cell_mut(x, y).expect("the row lies on the map") = cell;
        }
    }
    map
}

// -------------------------------------------------------------------------------------------------
// The rule, independently (Amendment 3, D-1′)
// -------------------------------------------------------------------------------------------------

/// What the rule reads of a cell: its plateau level, -1 for the abyss or off the map, or `None`
/// for a ramp cell. Read from the cell's fields directly.
fn bevel_level(map: &GameMap, x: i64, y: i64) -> Option<i32> {
    let (Ok(ux), Ok(uy)) = (u32::try_from(x), u32::try_from(y)) else {
        return Some(-1);
    };
    let Ok(cell) = map.cell(ux, uy) else {
        return Some(-1);
    };
    if cell.ramp.is_some() {
        None
    } else if cell.terrain_kind == TerrainKind::Abyss {
        Some(-1)
    } else {
        Some(i32::from(cell.cliff_level.0))
    }
}

/// The corner directions in the predicate's order.
pub const BEVEL_DIRECTIONS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// The bevels of cell `(x, y)` by Amendment 3's D-1′, stated from the plan's text: for each corner
/// direction `(dx, dy)`, none of `X`, `L₁ = X + (dx, 0)`, `L₂ = X + (0, dy)`, `K = X + (dx, dy)`
/// is a ramp; `level(X) > max(level(L₁), level(L₂))`; and `X` has no full cut in direction
/// `(dx, dy)`. A void `X` is never higher than a neighbour that is at least the void.
pub fn independent_bevels_of(map: &GameMap, x: u32, y: u32) -> Vec<ConvexBevel> {
    let level = |a: i64, b: i64| bevel_level(map, i64::from(x) + a, i64::from(y) + b);
    let cut = independent_cut_of(map, x, y);
    let mut bevels = Vec::new();
    for (dx, dy) in BEVEL_DIRECTIONS {
        let (a, b) = (i64::from(dx), i64::from(dy));
        let (Some(lx), Some(l1), Some(l2), Some(_)) =
            (level(0, 0), level(a, 0), level(0, b), level(a, b))
        else {
            continue;
        };
        let cut_here = cut.is_some_and(|c| c.dir == (dx, dy));
        if lx >= 0 && lx > l1.max(l2) && !cut_here {
            bevels.push(ConvexBevel {
                cell: (x, y),
                dir: (dx, dy),
            });
        }
    }
    bevels
}

/// Every bevel of `map` by [`independent_bevels_of`], row by row.
pub fn independent_bevels(map: &GameMap) -> Vec<ConvexBevel> {
    let mut bevels = Vec::new();
    for y in 0..map.height() {
        for x in 0..map.width() {
            bevels.extend(independent_bevels_of(map, x, y));
        }
    }
    bevels
}

/// Every corner of `map` that is convex and free of ramps but whose dual cell holds a ramp corner:
/// the corners the rule excludes (Amendment 3, A3.10), as `(cell, dir)`.
pub fn ramp_excluded_corners(map: &GameMap) -> Vec<((u32, u32), (i8, i8))> {
    let mut corners = Vec::new();
    for y in 0..map.height() {
        for x in 0..map.width() {
            let level = |a: i64, b: i64| bevel_level(map, i64::from(x) + a, i64::from(y) + b);
            let Some(lx) = level(0, 0) else {
                continue;
            };
            for (dx, dy) in BEVEL_DIRECTIONS {
                let (a, b) = (i64::from(dx), i64::from(dy));
                let cells = [level(a, 0), level(0, b), level(a, b)];
                let low = |l: Option<i32>| l.is_none_or(|l| l < lx);
                if lx >= 0 && cells.contains(&None) && low(cells[0]) && low(cells[1]) {
                    corners.push(((x, y), (dx, dy)));
                }
            }
        }
    }
    corners
}

// -------------------------------------------------------------------------------------------------
// Geometry of a bevel
// -------------------------------------------------------------------------------------------------

/// Raw units per world unit (Q32.32).
pub const BEVEL_UNIT: i64 = 1 << 32;

/// The bevel's corner `C`, in world units: `X + ((dx > 0), (dy > 0))`.
pub fn bevel_corner(bevel: &ConvexBevel) -> (i64, i64) {
    (
        i64::from(bevel.cell.0) + i64::from(bevel.dir.0 > 0),
        i64::from(bevel.cell.1) + i64::from(bevel.dir.1 > 0),
    )
}

/// The corner `C` as a world point.
pub fn bevel_corner_point(bevel: &ConvexBevel) -> SimVec2 {
    let (cx, cy) = bevel_corner(bevel);
    SimVec2::new(SimScalar::from_raw(cx << 32), SimScalar::from_raw(cy << 32))
}

/// `2·(dx·x + dy·y) − 2κ` of point `p`, in raw units (2⁻³² world units), with
/// `2κ = 2·(dx·Cx + dy·Cy) − 1`: positive beyond the toe, zero on it. Its magnitude over `2√2` is
/// the distance from the toe.
pub fn toe_side_raw(bevel: &ConvexBevel, p: SimVec2) -> i128 {
    let (dx, dy) = (i128::from(bevel.dir.0), i128::from(bevel.dir.1));
    let (cx, cy) = bevel_corner(bevel);
    let doubled_kappa = 2 * (dx * i128::from(cx) + dy * i128::from(cy)) - 1;
    2 * (dx * i128::from(p.x.raw()) + dy * i128::from(p.y.raw())) - (doubled_kappa << 32)
}

/// Whether `p` lies at least `distance` behind the toe (towards the plateau), exactly:
/// `−side >= 2√2·distance`, compared on squares in raw units.
pub fn at_least_behind_toe(bevel: &ConvexBevel, p: SimVec2, distance: SimScalar) -> bool {
    let behind = -toe_side_raw(bevel, p);
    let d = i128::from(distance.raw());
    behind >= 0 && behind * behind >= 8 * d * d
}

/// Whether `p` lies strictly less than `distance` behind the toe, or beyond it.
pub fn closer_than_behind_toe(bevel: &ConvexBevel, p: SimVec2, distance: SimScalar) -> bool {
    !at_least_behind_toe(bevel, p, distance)
}

/// Whether `p` lies in the closed half-cell box of the bevelled cell at `C`: `x` between
/// `Cx − dx/2` and `Cx`, `y` between `Cy − dy/2` and `Cy`.
pub fn in_corner_quadrant(bevel: &ConvexBevel, p: SimVec2) -> bool {
    let (cx, cy) = bevel_corner(bevel);
    let half = BEVEL_UNIT / 2;
    let between = |v: i64, c: i64, d: i8| {
        let (a, b) = (c << 32, (c << 32) - i64::from(d) * half);
        (a.min(b)..=a.max(b)).contains(&v)
    };
    between(p.x.raw(), cx, bevel.dir.0) && between(p.y.raw(), cy, bevel.dir.1)
}

/// Whether `p` lies in the open triangle `T_V = {C, B, L}`: strictly inside the corner's
/// half-cell box on its two cell-edge sides and beyond the toe.
pub fn in_bevel_triangle(bevel: &ConvexBevel, p: SimVec2) -> bool {
    let (cx, cy) = bevel_corner(bevel);
    let inside =
        |v: i64, c: i64, d: i8| i128::from(d) * (i128::from(v) - (i128::from(c) << 32)) < 0;
    inside(p.x.raw(), cx, bevel.dir.0)
        && inside(p.y.raw(), cy, bevel.dir.1)
        && toe_side_raw(bevel, p) > 0
}

/// The toe's two ends in world units `f64`: `B = C − (0, dy/2)` and `L = C − (dx/2, 0)`.
pub fn toe_segment(bevel: &ConvexBevel) -> ((f64, f64), (f64, f64)) {
    let (cx, cy) = bevel_corner(bevel);
    let (cx, cy) = (cx as f64, cy as f64);
    (
        (cx, cy - f64::from(bevel.dir.1) / 2.0),
        (cx - f64::from(bevel.dir.0) / 2.0, cy),
    )
}

/// The three sides of the closed `T_V` in world units `f64`: the toe `B → L`, and the two legs on
/// the cell edges, `L → C` and `C → B`.
pub fn bevel_triangle_sides(bevel: &ConvexBevel) -> [((f64, f64), (f64, f64)); 3] {
    let (b, l) = toe_segment(bevel);
    let (cx, cy) = bevel_corner(bevel);
    let c = (cx as f64, cy as f64);
    [(b, l), (l, c), (c, b)]
}

/// The bevels of `map` whose cell is `(x, y)` or one of its eight neighbours, by the independent
/// rule.
pub fn bevels_near(map: &GameMap, x: u32, y: u32) -> Vec<ConvexBevel> {
    let mut bevels = Vec::new();
    for j in i64::from(y) - 1..=i64::from(y) + 1 {
        for i in i64::from(x) - 1..=i64::from(x) + 1 {
            if let (Ok(ui), Ok(uj)) = (u32::try_from(i), u32::try_from(j)) {
                if ui < map.width() && uj < map.height() {
                    bevels.extend(independent_bevels_of(map, ui, uj));
                }
            }
        }
    }
    bevels
}

/// Whether `p` lies in some bevel triangle of `map` (by the independent rule) of the cells round
/// it.
pub fn in_some_bevel_triangle(map: &GameMap, p: SimVec2) -> bool {
    let (x, y) = (p.x.raw() >> 32, p.y.raw() >> 32);
    let (Ok(ux), Ok(uy)) = (u32::try_from(x.max(0)), u32::try_from(y.max(0))) else {
        return false;
    };
    bevels_near(map, ux, uy)
        .iter()
        .any(|bevel| in_bevel_triangle(bevel, p))
}

// -------------------------------------------------------------------------------------------------
// The shipped footprint shapes, by property
// -------------------------------------------------------------------------------------------------

/// A structure's footprint as `structures.ron` authors it.
#[derive(Deserialize)]
struct AuthoredStructure {
    footprint: (u8, u8),
    footprint_shape: AuthoredBox,
}

/// A box shape in world units.
#[derive(Deserialize, Clone, Copy)]
struct AuthoredBox {
    half_width: f32,
    half_height: f32,
    chamfer: f32,
}

/// The structures file's structures.
#[derive(Deserialize)]
struct AuthoredStructures {
    structures: Vec<AuthoredStructure>,
}

/// A resource shape as `placement_rules.ron` authors it.
#[derive(Deserialize)]
enum AuthoredShape {
    Box {
        half_width: f32,
        half_height: f32,
        chamfer: f32,
    },
    Outline(Vec<(f32, f32)>),
}

/// A resource footprint row of `placement_rules.ron`: the `x` cells and the shape.
#[derive(Deserialize)]
struct AuthoredResource {
    kind: ResourceKind,
    anchor: (i32, i32),
    rows: Vec<String>,
    shape: AuthoredShape,
}

/// The placement rules' resource footprints.
#[derive(Deserialize)]
struct AuthoredPlacement {
    resource_footprints: Vec<AuthoredResource>,
}

/// One shipped footprint shape: its cells and its pathing shape, and where it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShippedFootprint {
    /// Footprint width in cells.
    pub width: u8,
    /// Footprint height in cells.
    pub height: u8,
    /// The pathing shape, in quarter cells.
    pub shape: FootprintShape,
    /// The resource kind and the `x` cells' minimum corner relative to the node's anchor cell,
    /// for a resource node's footprint; `None` for a structure's.
    pub resource: Option<(ResourceKind, (i8, i8))>,
}

/// Quarter cells of a world length authored on the quarter lattice.
fn quarters(v: f32) -> u16 {
    let q = (v * 4.0).round();
    assert!(
        (q - v * 4.0).abs() < 1e-6 && q >= 0.0,
        "{v} is on the quarter lattice"
    );
    q as u16
}

/// A signed quarter coordinate.
fn signed_quarters(v: f32) -> i16 {
    let q = (v * 4.0).round();
    assert!((q - v * 4.0).abs() < 1e-6, "{v} is on the quarter lattice");
    q as i16
}

/// Reads an asset file under `assets/catalog/`.
fn catalog_text(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/catalog")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("the shipped catalog {} must read: {e}", path.display()))
}

/// Every distinct shipped footprint: each structure's cells and authored shape, and each resource
/// kind's `x` cells and shape.
pub fn shipped_footprints() -> Vec<ShippedFootprint> {
    let structures: AuthoredStructures =
        ron::from_str(&catalog_text("structures.ron")).expect("structures.ron parses");
    let placement: AuthoredPlacement =
        ron::from_str(&catalog_text("placement_rules.ron")).expect("placement_rules.ron parses");
    let mut out: Vec<ShippedFootprint> = Vec::new();
    let mut push = |f: ShippedFootprint| {
        if !out.contains(&f) {
            out.push(f);
        }
    };
    for s in structures.structures {
        let (width, height) = s.footprint;
        let b = s.footprint_shape;
        let shape = FootprintShape::Box {
            half_width_q: quarters(b.half_width),
            half_height_q: quarters(b.half_height),
            chamfer_q: quarters(b.chamfer),
        };
        push(ShippedFootprint {
            width,
            height,
            shape,
            resource: None,
        });
    }
    for r in placement.resource_footprints {
        let cells: Vec<(usize, usize)> = r
            .rows
            .iter()
            .enumerate()
            .flat_map(|(j, row)| {
                row.chars()
                    .enumerate()
                    .filter(|&(_, c)| c == 'x')
                    .map(move |(i, _)| (i, j))
            })
            .collect();
        let (min_x, min_y) = (
            cells.iter().map(|c| c.0).min().expect("x cells"),
            cells.iter().map(|c| c.1).min().expect("x cells"),
        );
        let width = cells.iter().map(|c| c.0).max().expect("x cells") + 1 - min_x;
        let height = cells.iter().map(|c| c.1).max().expect("x cells") + 1 - min_y;
        let offset = (
            i8::try_from(min_x as i32 - r.anchor.0).expect("a small offset"),
            i8::try_from(min_y as i32 - r.anchor.1).expect("a small offset"),
        );
        let shape = match r.shape {
            AuthoredShape::Box {
                half_width,
                half_height,
                chamfer,
            } => FootprintShape::Box {
                half_width_q: quarters(half_width),
                half_height_q: quarters(half_height),
                chamfer_q: quarters(chamfer),
            },
            AuthoredShape::Outline(vertices) => {
                let q: Vec<(i16, i16)> = vertices
                    .iter()
                    .map(|&(x, y)| (signed_quarters(x), signed_quarters(y)))
                    .collect();
                FootprintShape::Outline(QuarterOutline::new(&q).expect("an outline fits"))
            }
        };
        push(ShippedFootprint {
            width: u8::try_from(width).expect("a small footprint"),
            height: u8::try_from(height).expect("a small footprint"),
            shape,
            resource: Some((r.kind, offset)),
        });
    }
    out
}
