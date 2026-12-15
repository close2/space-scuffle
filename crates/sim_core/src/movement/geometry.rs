//! Exact conservative ground footprint geometry shared by placement and production.
//!
//! A ground body swept along a segment is checked against terrain by the open square envelope of
//! half-side `t` (its terrain radius) and against each structure by its disc against the
//! structure's footprint shape (plan `2026-11-18-contour-footprints` D-8): the disc is the body
//! model of contact and routes, so a point placement admits is one the contact rule holds. It is
//! used for production egress and endpoint-only placement; only producer egress may explicitly
//! exempt its own foundation, never terrain.
//!
//! A cell with a diagonal cut (`sim_map::diagonal`) is terrain only behind its foot: the open
//! outer triangle `T(X)` beyond it is a wall for every ground body (plan
//! `2026-12-02-diagonal-cliff-walkability` D-2, D-6). The square envelope meets `T(X)` exactly
//! when the segment meets the open hexagon `T(X) ⊕ (−r, r)²`, the cell's expanded box cut by the
//! foot moved `2r` along its normal towards the plateau; tangency is not overlap.
//!
//! A convex bevel (the same plan's Amendment 3, D-2′, D-6′ item 1) is clipped the same way: its
//! open triangle `T_V = {C, B, L}` beyond the toe is a wall for every ground body. `T_V`'s legs
//! are axis-aligned, so `T_V ⊕ (−r, r)²` is the open half-cell box at the corner `C` widened by
//! `r`, cut by the toe moved `2r` along its normal towards the plateau.

use sim_map::{CellFlags, FootprintOccupant, GameMap, TerrainClass};
use sim_types::{EntityId, SimScalar, SimVec2};

/// Whether a ground body of terrain class `class` (plan `2026-12-10-cliff-walkers-and-jumpers`
/// D-4), terrain radius `radius` (world units), swept from `start` to `end` stays on terrain it
/// may stand on and clear of every structure and resource footprint except `exempt`'s (module
/// docs). Under a cliff class, a cliff edge the class crosses joins its two cells and a cut or
/// bevel the class opens (`GameMap::clip_is_open_in`) is no wall; under
/// [`TerrainClass::GROUND`] this is the ground rule exactly.
pub(crate) fn ground_footprint_connected(
    map: &GameMap,
    class: TerrainClass,
    start: SimVec2,
    end: SimVec2,
    radius: SimScalar,
    exempt: Option<EntityId>,
) -> bool {
    let r = i128::from(radius.raw());
    let sx = i128::from(start.x.raw());
    let sy = i128::from(start.y.raw());
    let ex = i128::from(end.x.raw());
    let ey = i128::from(end.y.raw());
    let bounds = (
        sx.min(ex) - r,
        sy.min(ey) - r,
        sx.max(ex) + r,
        sy.max(ey) + r,
    );
    if bounds.0 < 0
        || bounds.1 < 0
        || bounds.2 > (i128::from(map.width()) << 32)
        || bounds.3 > (i128::from(map.height()) << 32)
        || !map.ground_segment_is_connected_in(class, start, end, |_, _| true)
    {
        return false;
    }
    // PERFORMANCE RATIONALE:
    // Why: Center-cell DDA alone misses footprint overlap from fractional origins.
    // What: Stream only the local swept bounding rectangle, testing exact rational
    // segment/cell intersection without sampling, division or temporary buffers.
    // Trade-off: Against terrain cells a conservative square envelope covers the circular
    // collider, and its integer cell coverage is independent of step length or origin;
    // structures are tested by the exact disc against their shape after the loop. A touched
    // cell's diagonal cut and convex bevels cost one bit of the map's clip summary on almost
    // every cell (`GameMap::diagonal_cut`, `GameMap::convex_bevels`), and the hexagon tests run
    // only on a clipped cell: bevels are read only on clip-summary cells.
    let touches = |x: u32, y: u32| {
        let x0 = i128::from(x) << 32;
        let y0 = i128::from(y) << 32;
        segment_overlaps_open_box(
            (sx, sy),
            (ex, ey),
            (
                x0 - r,
                y0 - r,
                x0 + (1_i128 << 32) + r,
                y0 + (1_i128 << 32) + r,
            ),
        )
    };
    for y in (bounds.1 >> 32)..=((bounds.3 - 1) >> 32) {
        for x in (bounds.0 >> 32)..=((bounds.2 - 1) >> 32) {
            // The footprint lies inside the map, checked above, so these are valid cells.
            let (Ok(cell_x), Ok(cell_y)) = (u32::try_from(x), u32::try_from(y)) else {
                return false;
            };
            let cell = (cell_x, cell_y);
            if !touches(cell.0, cell.1) {
                continue;
            }
            // The ground under a structure is walkable (D-5); structures are tested below.
            // So is the ground under a resource node; its outline is tested below (plan
            // `2026-11-20-resource-footprints` D-5 C2).
            let allowed = map.cell(cell.0, cell.1).is_ok_and(|c| {
                c.flags.intersects(
                    CellFlags::GROUND_PATHABLE
                        | CellFlags::OCCUPIED_BY_STRUCTURE
                        | CellFlags::OCCUPIED_BY_RESOURCE,
                )
            });
            if !allowed || !map.terrain_step_is_connected_in(class, cell, cell) {
                return false;
            }
            if map.diagonal_cut(cell.0, cell.1).is_some_and(|cut| {
                !map.clip_is_open_in(class, cell, cut.dir)
                    && segment_meets_outer_triangle(&cut, (sx, sy), (ex, ey), r)
            }) || map.convex_bevels(cell.0, cell.1).bevels(cell).any(|bevel| {
                !map.clip_is_open_in(class, cell, bevel.dir)
                    && segment_meets_a_bevel(&bevel, (sx, sy), (ex, ey), r)
            }) {
                return false;
            }
            for neighbor in [
                (cell.0.checked_sub(1), Some(cell.1)),
                (Some(cell.0), cell.1.checked_sub(1)),
            ] {
                if let Some(other) = neighbor.0.zip(neighbor.1) {
                    if touches(other.0, other.1)
                        && !map.terrain_step_is_connected_in(class, other, cell)
                    {
                        return false;
                    }
                }
            }
        }
    }
    // An open footprint (plan `2026-12-15-swarm-playable` D-8) is walked over.
    let open = |occupant: FootprintOccupant| match occupant {
        FootprintOccupant::Structure(id) => map
            .structures()
            .get(&id)
            .is_some_and(|placed| !placed.blocks_ground()),
        FootprintOccupant::Resource(_) => false,
    };
    !map.footprint_occupants_touched(start, end, radius)
        .any(|(occupant, footprint)| {
            exempt.map(FootprintOccupant::Structure) != Some(occupant)
                && !open(occupant)
                && footprint.capsule_meets(start, end, radius)
        })
}

/// Whether the segment from `start` to `end` (raw Q32.32 world coordinates) meets the open hexagon
/// `T(X) ⊕ (−r, r)²` of cut `cut`, with `r` the raw half-side of the square envelope: the open
/// box of cell `X` widened by `r` on every side, intersected with the open half-plane
/// `dx·x + dy·y > k − 2r` (raw units). Tangency is not overlap.
///
/// The caller bounds both full-radius endpoints inside the map, so raw endpoints lie in
/// `[r, M]` with `M = i64::MAX`, as for [`segment_overlaps_open_box`].
fn segment_meets_outer_triangle(
    cut: &sim_map::DiagonalCut,
    start: (i128, i128),
    end: (i128, i128),
    r: i128,
) -> bool {
    let unit = 1_i128 << 32;
    let (x0, y0) = (i128::from(cut.cell.0) * unit, i128::from(cut.cell.1) * unit);
    let normal = (i128::from(cut.dir.0), i128::from(cut.dir.1));
    let threshold = i128::from(cut.foot_constant()) * unit - 2 * r;
    segment_overlaps_open_cut_box(
        start,
        end,
        (x0 - r, y0 - r, x0 + unit + r, y0 + unit + r),
        normal,
        threshold,
    )
}

/// Whether the segment from `start` to `end` (raw Q32.32 world coordinates) meets the open hexagon
/// `T_V ⊕ (−r, r)²` of convex bevel `bevel`, with `r` the raw half-side of the square envelope
/// (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-6′ item 1): the open half-cell box
/// at the bevel's corner `C`, between `C` and the bevelled cell's centre on each axis, widened by
/// `r` on every side, intersected with the open half-plane `dx·x + dy·y > κ − 2r` (raw units,
/// `κ·2³² = 2κ·2³¹`). Tangency is not overlap.
///
/// The caller bounds both full-radius endpoints inside the map, so raw endpoints lie in
/// `[r, M]` with `M = i64::MAX`, as for [`segment_overlaps_open_box`]; the half-cell box lies in
/// the bevelled cell, so the bounds of [`segment_overlaps_open_cut_box`] hold.
fn segment_meets_a_bevel(
    bevel: &sim_map::ConvexBevel,
    start: (i128, i128),
    end: (i128, i128),
    r: i128,
) -> bool {
    let unit = 1_i128 << 32;
    let half = unit / 2;
    let (cx, cy) = bevel.corner();
    let (cx, cy) = (i128::from(cx) * unit, i128::from(cy) * unit);
    let normal = (i128::from(bevel.dir.0), i128::from(bevel.dir.1));
    // The half-cell box between `C` and the cell's centre: `[C − half, C]` towards a positive
    // direction, `[C, C + half]` towards a negative one.
    let span = |c: i128, d: i128| if d > 0 { (c - half, c) } else { (c, c + half) };
    let ((x_lo, x_hi), (y_lo, y_hi)) = (span(cx, normal.0), span(cy, normal.1));
    let threshold = i128::from(bevel.foot_constant_doubled()) * half - 2 * r;
    segment_overlaps_open_cut_box(
        start,
        end,
        (x_lo - r, y_lo - r, x_hi + r, y_hi + r),
        normal,
        threshold,
    )
}

/// Whether the closed segment from `start` to `end` meets the open convex polygon
/// `P = box ∩ {n·p > threshold}`, with `bounds` an open box `(x_min, y_min, x_max, y_max)` and
/// `normal` a diagonal `(±1, ±1)`. Exact, by separating axes: the segment misses the open `P`
/// exactly when the projections of the segment and of `P`'s closure onto one of `P`'s edge
/// normals (the two axes and `normal`) or onto the segment's own normal overlap at most in a
/// point.
///
/// Overflow: `P`'s vertices lie on the box boundary, so with raw endpoints in `[r, M]` and
/// `M = i64::MAX` every coordinate is at most `M + r + 2U` in magnitude (`U = 2³²`) and every
/// segment delta at most `M − r`; a projection onto `normal` is a sum of two coordinates, below
/// `2⁶⁵`, and a projection onto the segment's normal a sum of two products below `2¹²⁶`, so
/// below `2¹²⁷`.
fn segment_overlaps_open_cut_box(
    start: (i128, i128),
    end: (i128, i128),
    bounds: (i128, i128, i128, i128),
    normal: (i128, i128),
    threshold: i128,
) -> bool {
    let (x_min, y_min, x_max, y_max) = bounds;
    let corners = [
        (x_min, y_min),
        (x_max, y_min),
        (x_max, y_max),
        (x_min, y_max),
    ];
    let side = |p: (i128, i128)| normal.0 * p.0 + normal.1 * p.1 - threshold;
    if corners.iter().all(|&p| side(p) <= 0) {
        // The open box holds no point beyond the line: `P` is empty.
        return false;
    }
    // The closure of `P`: the box clipped to `side >= 0` (Sutherland and Hodgman). A crossing of
    // an axis-aligned box edge by a diagonal line lies on the integer grid, since `normal` is
    // `(±1, ±1)`: on `y = c`, `x = normal.0 · (threshold − normal.1 · c)`, and symmetrically.
    let mut vertices = [(0_i128, 0_i128); 6];
    let mut count = 0;
    for (i, &a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % 4];
        let (fa, fb) = (side(a), side(b));
        if fa >= 0 {
            vertices[count] = a;
            count += 1;
        }
        if (fa > 0 && fb < 0) || (fa < 0 && fb > 0) {
            vertices[count] = if a.1 == b.1 {
                (normal.0 * (threshold - normal.1 * a.1), a.1)
            } else {
                (a.0, normal.1 * (threshold - normal.0 * a.0))
            };
            count += 1;
        }
    }
    let polygon = &vertices[..count];
    let separated = |project: &dyn Fn((i128, i128)) -> i128| {
        let (s, e) = (project(start), project(end));
        let (lo, hi) = polygon
            .iter()
            .map(|&v| project(v))
            .fold((i128::MAX, i128::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        s.max(e) <= lo || s.min(e) >= hi
    };
    let delta = (end.0 - start.0, end.1 - start.1);
    let axes_separate = separated(&|p| p.0)
        || separated(&|p| p.1)
        || separated(&|p| normal.0 * p.0 + normal.1 * p.1)
        || (delta != (0, 0) && separated(&|p| p.1 * delta.0 - p.0 * delta.1));
    !axes_separate
}

/// Exact open-interior slab intersection; mere tangency is not footprint overlap.
/// The caller first bounds both full-radius endpoints inside the map. With
/// `M=i64::MAX` and `U=2^32`, raw endpoints lie in `[r,M]`, so `|delta|<=M-r`.
/// Cell edges (including one west/south neighbor) give `|numerator|<=M+r+2U`.
/// Thus every product is `<=(M+r+2U)(M-r)<=M²+2UM<2^127`. A stationary
/// segment uses no delta products. All expansion/index arithmetic stays i128.
pub(crate) fn segment_overlaps_open_box(
    start: (i128, i128),
    end: (i128, i128),
    bounds: (i128, i128, i128, i128),
) -> bool {
    let mut lower = (0_i128, 1_i128);
    let mut upper = (1_i128, 1_i128);
    for (origin, delta, min, max) in [
        (start.0, end.0 - start.0, bounds.0, bounds.2),
        (start.1, end.1 - start.1, bounds.1, bounds.3),
    ] {
        if delta == 0 {
            if origin <= min || origin >= max {
                return false;
            }
            continue;
        }
        let (enter, leave, denominator) = if delta > 0 {
            (min - origin, max - origin, delta)
        } else {
            (origin - max, origin - min, -delta)
        };
        if enter * lower.1 > lower.0 * denominator {
            lower = (enter, denominator);
        }
        if leave * upper.1 < upper.0 * denominator {
            upper = (leave, denominator);
        }
        if lower.0 * upper.1 >= upper.0 * lower.1 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    //! T-G1 (plan `2026-12-02-diagonal-cliff-walkability` §6.2, B-251): a swept ground body
    //! keeps its square envelope out of every cut cell's outer triangle. T-BG1 (the same plan's
    //! Amendment 3, B-250): and out of every convex corner's bevel triangle.
    use super::*;
    use sim_map::{CliffLevel, MapCell};

    /// Side of the test maps, in cells.
    const SIDE: u32 = 24;

    /// The staircase's constant: high cells (level 1) are `i + j <= STAIR`, low ones (level 0)
    /// `i + j >= STAIR + 1`, in the frame of direction `(1, 1)`. Every step cell `i + j = STAIR`
    /// away from the map's edges is cut, with its foot on `x + y = STAIR + 1`.
    const STAIR: u32 = 23;

    /// A map of the staircase mirrored into direction `dir`: cell `(i, j)` of the `(1, 1)` frame
    /// is cell `(mirror(i), mirror(j))`, mirroring an axis whose component is negative.
    fn staircase(dir: (i8, i8)) -> Result<GameMap, sim_map::MapError> {
        let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        for j in 0..SIDE {
            for i in 0..SIDE {
                if i + j <= STAIR {
                    let (x, y) = (mirror(i, dir.0), mirror(j, dir.1));
                    map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
                }
            }
        }
        Ok(map)
    }

    /// Cell index `v` of the `(1, 1)` frame on an axis of sign `s`.
    fn mirror(v: u32, s: i8) -> u32 {
        if s > 0 {
            v
        } else {
            SIDE - 1 - v
        }
    }

    /// Raw coordinate `v` of the `(1, 1)` frame on an axis of sign `s`.
    fn mirror_raw(v: i64, s: i8) -> i64 {
        if s > 0 {
            v
        } else {
            (i64::from(SIDE) << 32) - v
        }
    }

    /// The reference: in the `(1, 1)` frame the walls a body on the plateau may not reach are the
    /// low cells and the step cells' outer triangles, whose union away from the staircase's ends
    /// is the open half-plane `x + y > STAIR + 1`. The open square of half-side `r` round a centre
    /// meets it exactly when `cx + cy + 2r > STAIR + 1`, and `cx + cy` is linear along a segment,
    /// so the swept body is admitted exactly when both endpoints keep `cx + cy + 2r <= STAIR + 1`
    /// (tangency is not overlap).
    fn admitted(a: (i64, i64), b: (i64, i64), r: i64) -> bool {
        let limit = i64::from(STAIR + 1) << 32;
        a.0 + a.1 + 2 * r <= limit && b.0 + b.1 + 2 * r <= limit
    }

    /// A deterministic sequence for the sampled endpoints (`SplitMix64`).
    struct Sequence(u64);

    impl Sequence {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % n
        }
    }

    #[test]
    fn swept_bodies_refuse_the_outer_triangle() -> Result<(), sim_map::MapError> {
        // Terrain radii in sixteenths of a cell: every distinct value of the shipped catalog's
        // ground bodies (0.3125 to 1.0) and the smallest and largest admissible quarters.
        let radii = [4_i64, 5, 6, 8, 9, 12, 14, 16];
        let sixteenth = 1_i64 << 28;
        let mut failures = Vec::new();
        let mut checked = 0_u32;
        for dir in [(1_i8, 1_i8), (1, -1), (-1, 1), (-1, -1)] {
            let map = staircase(dir)?;
            let mut sequence = Sequence(0x7E57_D1A6);
            for r16 in radii {
                let r = r16 * sixteenth;
                // Endpoints in the frame's box [9, 14]², on the sixty-fourth lattice: the middle of
                // the staircase, more than two cells from its ends and the map's edges.
                let mut cases: Vec<((i64, i64), (i64, i64))> = Vec::new();
                let point = |sequence: &mut Sequence| {
                    let at = |s: &mut Sequence| (9_i64 << 32) + to_raw64(s.below(5 * 64));
                    (at(sequence), at(sequence))
                };
                for _ in 0..400 {
                    cases.push((point(&mut sequence), point(&mut sequence)));
                }
                // Tangency: both endpoints on the line x + y + 2r = STAIR + 1, and one raw unit
                // beyond it.
                let on = |x: i64| (x, (i64::from(STAIR + 1) << 32) - 2 * r - x);
                cases.push((on(11 << 32), on((12 << 32) + (1 << 31))));
                cases.push((on(11 << 32), (on(12 << 32).0, on(12 << 32).1 + 1)));
                for (a, b) in cases {
                    // Only segments whose endpoints stand on the plateau in the frame.
                    if a.0 + a.1 > i64::from(STAIR + 1) << 32
                        || b.0 + b.1 > i64::from(STAIR + 1) << 32
                    {
                        continue;
                    }
                    let world = |p: (i64, i64)| {
                        SimVec2::new(
                            SimScalar::from_raw(mirror_raw(p.0, dir.0)),
                            SimScalar::from_raw(mirror_raw(p.1, dir.1)),
                        )
                    };
                    let got = ground_footprint_connected(
                        &map,
                        TerrainClass::GROUND,
                        world(a),
                        world(b),
                        SimScalar::from_raw(r),
                        None,
                    );
                    let want = admitted(a, b, r);
                    checked += 1;
                    if got != want {
                        failures.push(format!(
                            "dir {dir:?} r {r16}/16: {a:?} -> {b:?} admitted {got}, expected {want}"
                        ));
                    }
                }
            }
        }
        assert!(checked > 1_000, "premise: enough segments on the plateau");
        let wrongly_refused = failures
            .iter()
            .filter(|f| f.contains("admitted false"))
            .count();
        assert!(
            failures.is_empty(),
            "{} of {checked} segments disagree ({wrongly_refused} wrongly refused), e.g.:\n{}",
            failures.len(),
            failures
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
        Ok(())
    }

    /// The corner cell of T-BG1's plateau in the `(1, 1)` frame: high cells (level 1) are
    /// `i <= BEVEL_CORNER && j <= BEVEL_CORNER`, so the cell `(BEVEL_CORNER, BEVEL_CORNER)` is a
    /// rectangle corner, bevelled at its corner `C = (BEVEL_CORNER + 1, BEVEL_CORNER + 1)`.
    const BEVEL_CORNER: u32 = 12;

    /// T-BG1's plateau mirrored into direction `dir`, as [`staircase`] mirrors its staircase.
    fn plateau(dir: (i8, i8)) -> Result<GameMap, sim_map::MapError> {
        let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        for j in 0..=BEVEL_CORNER {
            for i in 0..=BEVEL_CORNER {
                map.cell_mut(mirror(i, dir.0), mirror(j, dir.1))?
                    .cliff_level = CliffLevel(1);
            }
        }
        Ok(map)
    }

    /// A bound `num / den` (`den > 0`) on the segment parameter, and whether it is strict.
    type Bound = (i128, i128, bool);

    /// Whether the closed segment `a → b` (raw, `(1, 1)` frame) meets the open polygon
    /// `{p : n_k·p > c_k for every k}`, by brute force on the segment parameter: each open
    /// half-plane bounds `t` from one side, and the polygon is met when the bounds leave a `t` in
    /// `[0, 1]`. Independent of the separating-axis test the production code uses.
    fn meets_open_polygon(
        a: (i128, i128),
        b: (i128, i128),
        planes: &[((i128, i128), i128)],
    ) -> bool {
        let mut lower: Bound = (0, 1, false);
        let mut upper: Bound = (1, 1, false);
        for &((nx, ny), c) in planes {
            let f0 = nx * a.0 + ny * a.1 - c;
            let slope = nx * (b.0 - a.0) + ny * (b.1 - a.1);
            match slope.cmp(&0) {
                std::cmp::Ordering::Equal => {
                    if f0 <= 0 {
                        return false;
                    }
                }
                std::cmp::Ordering::Greater => {
                    // t > -f0 / slope.
                    let bound = (-f0, slope, true);
                    if bound.0 * lower.1 >= lower.0 * bound.1 {
                        lower = bound;
                    }
                }
                std::cmp::Ordering::Less => {
                    // t < f0 / -slope.
                    let bound = (f0, -slope, true);
                    if bound.0 * upper.1 <= upper.0 * bound.1 {
                        upper = bound;
                    }
                }
            }
        }
        let (l, u) = (lower.0 * upper.1, upper.0 * lower.1);
        l < u || (l == u && !lower.2 && !upper.2)
    }

    /// T-BG1's reference in the `(1, 1)` frame: the whole-cell rule admits a body whose square
    /// keeps `r` from the plateau's two edges at both endpoints, and the bevel refuses the segment
    /// when it meets the open hexagon `T_V ⊕ (−r, r)²`: the half-cell box at `C` widened by `r`,
    /// cut by the toe moved `2r` towards the plateau (`x + y > 2·Cx − ½ − 2r`).
    fn bevel_admitted(a: (i64, i64), b: (i64, i64), r: i64) -> bool {
        let edge = i64::from(BEVEL_CORNER + 1) << 32;
        let whole_cell = [a, b].iter().all(|p| p.0 + r <= edge && p.1 + r <= edge);
        let (r, edge, half) = (i128::from(r), i128::from(edge), 1_i128 << 31);
        let hexagon = [
            ((1, 0), edge - half - r),
            ((0, 1), edge - half - r),
            ((-1, 0), -(edge + r)),
            ((0, -1), -(edge + r)),
            ((1, 1), 2 * edge - half - 2 * r),
        ];
        let wide = |p: (i64, i64)| (i128::from(p.0), i128::from(p.1));
        whole_cell && !meets_open_polygon(wide(a), wide(b), &hexagon)
    }

    /// T-BG1 (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3, A3.6; B-250): a swept
    /// ground body keeps its square envelope out of every convex corner's bevel triangle, checked
    /// against a brute-force reference in all four directions, including tangency on the shifted
    /// toe.
    #[test]
    fn swept_bodies_refuse_the_bevel_triangle() -> Result<(), sim_map::MapError> {
        let radii = [4_i64, 5, 6, 8, 9, 12, 14, 16];
        let sixteenth = 1_i64 << 28;
        let mut failures = Vec::new();
        let (mut checked, mut refused) = (0_u32, 0_u32);
        for dir in [(1_i8, 1_i8), (1, -1), (-1, 1), (-1, -1)] {
            let map = plateau(dir)?;
            let mut sequence = Sequence(0xBE_7E1);
            for r16 in radii {
                let r = r16 * sixteenth;
                let edge = i64::from(BEVEL_CORNER + 1) << 32;
                // Endpoints in the frame's box [C − 3, C]², on the sixty-fourth lattice.
                let mut cases: Vec<((i64, i64), (i64, i64))> = Vec::new();
                let point = |sequence: &mut Sequence| {
                    let at = |s: &mut Sequence| edge - (3 << 32) + to_raw64(s.below(3 * 64 + 1));
                    (at(sequence), at(sequence))
                };
                for _ in 0..400 {
                    cases.push((point(&mut sequence), point(&mut sequence)));
                }
                // Tangency: an endpoint on the shifted toe x + y = 2·Cx − ½ − 2r inside the
                // widened box, and one raw unit beyond it.
                let toe = 2 * edge - (1 << 31) - 2 * r;
                let x = edge - r - (1 << 29);
                cases.push(((x, toe - x), (x, toe - x)));
                cases.push(((x, toe - x + 1), (x, toe - x + 1)));
                for (a, b) in cases {
                    let world = |p: (i64, i64)| {
                        SimVec2::new(
                            SimScalar::from_raw(mirror_raw(p.0, dir.0)),
                            SimScalar::from_raw(mirror_raw(p.1, dir.1)),
                        )
                    };
                    let got = ground_footprint_connected(
                        &map,
                        TerrainClass::GROUND,
                        world(a),
                        world(b),
                        SimScalar::from_raw(r),
                        None,
                    );
                    let want = bevel_admitted(a, b, r);
                    checked += 1;
                    refused += u32::from(!want);
                    if got != want {
                        failures.push(format!(
                            "dir {dir:?} r {r16}/16: {a:?} -> {b:?} admitted {got}, expected {want}"
                        ));
                    }
                }
            }
        }
        assert!(checked > 1_000 && refused > 0, "premise: enough segments");
        let wrongly_admitted = failures
            .iter()
            .filter(|f| f.contains("admitted true"))
            .count();
        assert!(
            failures.is_empty(),
            "{} of {checked} segments disagree ({wrongly_admitted} wrongly admitted), e.g.:\n{}",
            failures.len(),
            failures
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
        Ok(())
    }

    /// `v` sixty-fourths of a cell in raw units.
    fn to_raw64(v: u64) -> i64 {
        i64::try_from(v).map_or(i64::MAX, |v| v << 26)
    }
}
