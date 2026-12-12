//! The clipped corners of plateaus: the full cut of a 45° staircase's convex corner (plan
//! `docs/plans/2026-12-02-diagonal-cliff-walkability.md` D-1; the predicate of plan
//! `docs/plans/2026-12-01-straight-diagonal-cliffs.md` D-1, owner questions Q0136 (c) and Q0139),
//! and the convex bevel of every other convex plateau corner (the same plan's Amendment 3, D-1′;
//! owner question Q0146 (b), bug B-250).
//!
//! # Responsibility
//! A 45° staircase cliff alternates convex corners `C` and concave corners `V`. The straight line
//! the drawing puts along it passes through the `V`s: the anti-diagonal of every high step cell
//! `X`, its **foot** `dx·x + dy·y = k`. This module owns the one rule that decides which cells are
//! cut that way ([`DiagonalCut::of_block`]), the classification of cells it reads
//! ([`marching_level`]), the map-level query ([`GameMap::diagonal_cut`]) and the exact side test
//! against the foot ([`DiagonalCut::beyond`]).
//!
//! Every other convex corner of a plateau is drawn **bevelled**: the terrain mesher's marching
//! squares draw a lone high corner of a dual cell as the triangle through the corner cell's centre
//! and the two dual-edge midpoints beside the corner (`client::terrain::mesher`,
//! `MARCHING_CASES`, the regions `CUT_BL` and its rotations), so the plateau's floor stops on the
//! 45° **toe** through those midpoints, `dx·x + dy·y = κ` with `κ = dx·Cx + dy·Cy − ½`, at
//! `1/(2√2)` from the corner `C`. Its wall profile rows lie on lines parallel to the toe, and every
//! threshold of a drop of several levels draws the same toe. This module owns the rule that
//! decides which corners are bevelled ([`ConvexBevel::corners_of_block`]), the per-cell set of
//! them ([`BevelCorners`]), the map-level query ([`GameMap::convex_bevels`]) and the exact side
//! test against the toe ([`ConvexBevel::beyond`]). Cell `X` has a bevel at its corner in
//! direction `(dx, dy)` when:
//! 1. none of the four cells of the dual cell at `C` (`X`, `L₁ = X + (dx, 0)`, `L₂ = X + (0, dy)`
//!    and `K = X + (dx, dy)`) is a ramp;
//! 2. `X` is higher than both `L₁` and `L₂` in marching levels (`K` may be high: a saddle);
//! 3. `X` has no full cut in direction `(dx, dy)`: where it has one, the mesher clears `X`'s bit
//!    in that dual cell and draws the chamfer, whose outer triangle contains the bevel's.
//!
//! # How it fits
//! The rules are terrain: pure functions of a few cells' levels, abyss and ramp flags. The
//! client's terrain mesher draws the chamfer from the cut rule (`client::terrain::mesher::diagonal`
//! builds its `Cut` from a [`DiagonalCut`]), so the drawing reads the simulation's rule and the two
//! cannot drift apart (charter §5: `client` depends on `sim_map`, never the reverse). The
//! simulation's walkability clip of the triangle beyond the foot (plan D-2 to D-6) reads the same
//! rule. The bevel is the drawing's own marching-squares geometry; the bevel rule restates it in
//! the simulation's terms, and the client test `the_simulation_bevels_where_the_mesher_cuts_*`
//! holds the two equal on every shipped map. The simulation clips the open triangle `T_V` beyond
//! each toe exactly as it clips a cut's outer triangle (Amendment 3, D-2′ to D-6′): the
//! navigation mesh walls the toe and blocks the triangle, the clearance field caps the cells beside
//! it, the traversal predicate refuses an endpoint beyond it, and placement keeps swept bodies
//! out of it.
//!
//! # Terrain classes
//! A cut's outer triangle and a bevel's triangle are closed to ground. For a
//! [`crate::TerrainClass`] that crosses both of the clipped cell's edges towards the two lower
//! cells the clip faces, `L₁ = X + (dx, 0)` and `L₂ = X + (0, dy)`, the triangle is open terrain
//! at `X`'s level, and its foot or toe is a seam ([`GameMap::clip_is_open_in`]; plan
//! `2026-12-10-cliff-walkers-and-jumpers` D-2): a unit crossing the cliff passes over the face, so
//! a face reachable from both sides is the edge it crosses, drawn at 45°. Where the class crosses
//! only one of the two edges, the face would drop further than its step, and it stays closed.
//!
//! # Invariants
//! - **Pure:** a cut is a function of the 3x3 block of cells around `X` alone, and a bevel a
//!   function of its dual cell's four cells plus the cut test of `X`'s 3x3 block, both evaluated
//!   on demand. The map keeps only a summary of which cells are clipped (cut or bevelled), built
//!   with the map and dropped by every mutable access to its cells, so editing a cell can never
//!   leave a stale cut or bevel behind.
//! - **At most one cut per cell:** the directions are tried in one fixed order and the first that
//!   holds is the cell's cut.
//! - **No ramp in the block:** a block holding a ramp cell has no cut. A dual cell holding a ramp
//!   cell has no bevel; a ramp elsewhere in the block does not matter to a bevel.
//! - **At most four bevels per cell**, one per corner, none at a full cut's corner `C` and none in
//!   a void cell. A cell whose cut's backing is lower than the cell itself (the cut holds below
//!   the cell's level only) may carry a bevel at another corner.
//! - **Exact:** levels are small integers and the side tests are integer comparisons on raw
//!   Q32.32 coordinates in `i128`; nothing here uses a float (charter §3.1).

use sim_types::SimVec2;

use crate::footprint::PlacedFootprint;
use crate::grid::{GameMap, TerrainKind};
use crate::navmesh::predicates::LATTICE_PER_CELL;

/// The four corner directions `(dx, dy)` a cut can take, each component `±1`, in the order the
/// predicate tries them.
const DIRECTIONS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// The marching levels of a 3x3 block of cells, `block[b + 1][a + 1]` for the cell at offset
/// `(a, b)` from the block's centre: a plateau level, `-1` for the void, `None` for a ramp cell.
pub type BlockLevels = [[Option<i8>; 3]; 3];

/// The full cut of cell `cell` at its corner in direction `dir`, over the thresholds
/// `lb + 1 ..= t_hi` (plan `2026-12-01-straight-diagonal-cliffs` D-1).
///
/// Levels are marching levels: a plateau's cliff level, `-1` for the void.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiagonalCut {
    /// The cut cell `X`, in grid cells.
    pub cell: (u32, u32),
    /// The corner direction `(dx, dy)`, each `±1`: from `X`'s centre towards its corner `C` on
    /// the low side.
    pub dir: (i8, i8),
    /// `X`'s marching level.
    pub la: i8,
    /// The higher of the levels of `X`'s two neighbours towards `C`, `L₁ = X + (dx, 0)` and
    /// `L₂ = X + (0, dy)`: the foot stands at that level's height.
    pub lb: i8,
    /// The highest threshold at which the cut holds.
    pub t_hi: i8,
}

impl DiagonalCut {
    /// The cut of the cell at the centre of the 3x3 block `block`, if the rule holds at some
    /// threshold: `X` is convex at the corner `C` (both neighbours towards it lower), the three
    /// cells behind the opposite corner are high (backed), at least one of `C`'s two neighbouring
    /// corners is a concave corner whose low cell is ground, and no cell of the block is a ramp.
    ///
    /// `cell` is the block centre's grid cell, carried into the result.
    #[must_use]
    pub fn of_block(cell: (u32, u32), block: &BlockLevels) -> Option<Self> {
        let mut levels = [[0_i8; 3]; 3];
        for (row, source) in levels.iter_mut().zip(block) {
            for (slot, level) in row.iter_mut().zip(source) {
                *slot = (*level)?;
            }
        }
        let at = |a: i8, b: i8| {
            levels[usize::from((b + 1).unsigned_abs())][usize::from((a + 1).unsigned_abs())]
        };
        let la = at(0, 0);
        if la < 0 {
            return None;
        }
        DIRECTIONS.into_iter().find_map(|(dx, dy)| {
            let (l1, l2) = (at(dx, 0), at(0, dy));
            // Each neighbouring corner of C is a concave corner while its two high cells are
            // high; it counts only where its low cell is ground.
            let concave = [
                (l1 >= 0).then(|| at(dx, -dy)),
                (l2 >= 0).then(|| at(-dx, dy)),
            ];
            let reach = concave.into_iter().flatten().max()?;
            let backed = at(-dx, 0).min(at(0, -dy)).min(at(-dx, -dy));
            let t_hi = la.min(backed).min(reach);
            let lb = l1.max(l2);
            (lb < t_hi).then_some(Self {
                cell,
                dir: (dx, dy),
                la,
                lb,
                t_hi,
            })
        })
    }

    /// Whether the cut holds at threshold `t` (a marching level).
    #[must_use]
    pub fn active(&self, t: i8) -> bool {
        self.lb < t && t <= self.t_hi
    }

    /// The foot's integer constant `k`, in grid cells: the foot is the line `dx·x + dy·y = k`
    /// through `X`'s corners `P₁ = C − (0, dy)` and `P₂ = C − (dx, 0)`, where
    /// `C = X + ((dx > 0), (dy > 0))` is the corner on the low side.
    #[must_use]
    #[inline]
    pub fn foot_constant(&self) -> i64 {
        let (dx, dy) = (i64::from(self.dir.0), i64::from(self.dir.1));
        let corner = (
            i64::from(self.cell.0) + i64::from(self.dir.0 > 0),
            i64::from(self.cell.1) + i64::from(self.dir.1 > 0),
        );
        dx * corner.0 + dy * corner.1 - 1
    }

    /// Whether world point `p` (world units, one per cell) lies in the open half-plane beyond the
    /// foot, towards `C`: `dx·x + dy·y > k`. A point on the foot is not beyond it.
    ///
    /// Exact: evaluated as `dx·x_raw + dy·y_raw > k·2³²` on the raw Q32.32 coordinates in `i128`
    /// (each raw value is below `2⁶³` in magnitude, so the sum is below `2⁶⁵`).
    #[must_use]
    #[inline]
    pub fn beyond(&self, p: SimVec2) -> bool {
        let (dx, dy) = (i128::from(self.dir.0), i128::from(self.dir.1));
        let side = dx * i128::from(p.x.raw()) + dy * i128::from(p.y.raw());
        side > i128::from(self.foot_constant()) << 32
    }
}

/// The convex bevel of cell `cell` at its corner in direction `dir` (plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-1′): the drawn 45° toe through the two
/// edge midpoints beside the corner `C`, and the open triangle `{C, B, L}` beyond it, inside the
/// cell, which the drawing shows as low floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConvexBevel {
    /// The bevelled cell `X`, in grid cells.
    pub cell: (u32, u32),
    /// The corner direction `(dx, dy)`, each `±1`: from `X`'s centre towards its corner `C`.
    pub dir: (i8, i8),
}

impl ConvexBevel {
    /// The bevelled corners of the cell at the centre of the 3x3 block `block` (rows and columns
    /// as [`BlockLevels`] documents them), by the three conditions of the module documentation:
    /// for each direction `(dx, dy)`, the four cells of the dual cell at the corner are not ramps,
    /// the centre is higher than both of its neighbours towards the corner, and the centre has no
    /// full cut in that direction ([`DiagonalCut::of_block`], evaluated once). A void centre has
    /// no bevel.
    #[must_use]
    pub fn corners_of_block(block: &BlockLevels) -> BevelCorners {
        let at = |a: i8, b: i8| {
            block[usize::from((b + 1).unsigned_abs())][usize::from((a + 1).unsigned_abs())]
        };
        let Some(la) = at(0, 0).filter(|&l| l >= 0) else {
            return BevelCorners::NONE;
        };
        // The cell coordinate is carried into the cut only; its direction is all that is read.
        let cut_dir = DiagonalCut::of_block((0, 0), block).map(|cut| cut.dir);
        let mut bits = 0_u8;
        for (bit, (dx, dy)) in DIRECTIONS.into_iter().enumerate() {
            let (Some(l1), Some(l2), Some(_)) = (at(dx, 0), at(0, dy), at(dx, dy)) else {
                continue;
            };
            if la > l1.max(l2) && cut_dir != Some((dx, dy)) {
                bits |= 1 << bit;
            }
        }
        BevelCorners(bits)
    }

    /// The corner `C` the bevel cuts, as a grid point (world units, one per cell):
    /// `X + ((dx > 0), (dy > 0))`.
    #[must_use]
    #[inline]
    pub fn corner(&self) -> (i64, i64) {
        (
            i64::from(self.cell.0) + i64::from(self.dir.0 > 0),
            i64::from(self.cell.1) + i64::from(self.dir.1 > 0),
        )
    }

    /// The toe's constant doubled, `2κ`, an odd integer: the toe is the line
    /// `dx·x + dy·y = κ` (world units) through the two edge midpoints `C − (0, dy/2)` and
    /// `C − (dx/2, 0)`, with `κ = dx·Cx + dy·Cy − ½`, so `1/(2√2)` from `C`.
    #[must_use]
    #[inline]
    pub fn foot_constant_doubled(&self) -> i64 {
        let (dx, dy) = (i64::from(self.dir.0), i64::from(self.dir.1));
        let (cx, cy) = self.corner();
        2 * (dx * cx + dy * cy) - 1
    }

    /// Whether world point `p` (world units, one per cell) lies in the open half-plane beyond the
    /// toe, towards `C`: `dx·x + dy·y > κ`. A point on the toe is not beyond it.
    ///
    /// Exact: evaluated as `2·(dx·x_raw + dy·y_raw) > 2κ·2³²` on the raw Q32.32 coordinates in
    /// `i128` (each raw value is below `2⁶³` in magnitude, so the doubled sum is below `2⁶⁶`, and
    /// `|2κ| < 2³⁴` for any map, so its product with `2³²` is below `2⁶⁶`).
    #[must_use]
    #[inline]
    pub fn beyond(&self, p: SimVec2) -> bool {
        let (dx, dy) = (i128::from(self.dir.0), i128::from(self.dir.1));
        let side = dx * i128::from(p.x.raw()) + dy * i128::from(p.y.raw());
        2 * side > i128::from(self.foot_constant_doubled()) << 32
    }

    /// Whether world point `p` (world units, one per cell) lies in the open triangle
    /// `T_V = {C, B, L}`: beyond the toe ([`Self::beyond`]) and strictly on the cell's side of
    /// both cell lines through `C`. A point on the toe or on one of the two cliff edges from `C`
    /// is not in it. Exact on the raw Q32.32 coordinates, as [`Self::beyond`].
    ///
    /// Beyond the toe and strictly inside one of the two lines through `C`, a point is strictly
    /// inside the other bounds of the half-cell box at `C` too, so the three tests are the whole
    /// open triangle.
    #[must_use]
    #[inline]
    pub fn contains(&self, p: SimVec2) -> bool {
        let (cx, cy) = self.corner();
        let inside =
            |v: i64, c: i64, d: i8| i128::from(d) * (i128::from(v) - (i128::from(c) << 32)) < 0;
        inside(p.x.raw(), cx, self.dir.0) && inside(p.y.raw(), cy, self.dir.1) && self.beyond(p)
    }
}

/// The set of a cell's bevelled corners ([`ConvexBevel`]): four bits, bit `i` for the `i`-th corner
/// direction of the order `(1, 1), (1, -1), (-1, 1), (-1, -1)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BevelCorners(u8);

impl BevelCorners {
    /// No corner bevelled.
    pub const NONE: Self = Self(0);

    /// The set whose bits are the low four bits of `bits`, in the order of the type's
    /// documentation; higher bits are dropped.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0b1111)
    }

    /// The four bits of the set, in the order of the type's documentation.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether no corner is bevelled.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// How many corners are bevelled, `0..=4`.
    #[must_use]
    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// Whether the corner in direction `dir` (`(dx, dy)`, each `±1`) is bevelled. A `dir` that is
    /// no corner direction is not.
    #[must_use]
    pub fn contains(self, dir: (i8, i8)) -> bool {
        DIRECTIONS
            .iter()
            .position(|&d| d == dir)
            .is_some_and(|bit| self.0 & (1 << bit) != 0)
    }

    /// The bevelled corner directions, in the order of the type's documentation.
    pub fn directions(self) -> impl Iterator<Item = (i8, i8)> {
        DIRECTIONS
            .into_iter()
            .enumerate()
            .filter(move |&(bit, _)| self.0 & (1 << bit) != 0)
            .map(|(_, dir)| dir)
    }

    /// The bevels of cell `cell` (grid cells) whose corners this set holds, in the order of the
    /// type's documentation.
    pub fn bevels(self, cell: (u32, u32)) -> impl Iterator<Item = ConvexBevel> {
        self.directions().map(move |dir| ConvexBevel { cell, dir })
    }
}

/// The marching level of cell `(x, y)` for the cut rule: the cliff level of a plateau, `-1` for
/// the void (the abyss, or any cell off the map), `None` for a ramp cell. Grid cells; `x` and `y`
/// may lie off the map, which is the void.
///
/// Cliff levels are validated to `0..=3` (`CliffLevel::MAX`); a level above `i8::MAX`, which no
/// valid map holds, reads as `i8::MAX`.
// PERFORMANCE RATIONALE:
// Why: The mesher reads 16 cells through this function per dual cell on each chunk rebuild, and
// the drawing's full classification (`client::terrain::mesher::surface_class`) builds a ramp
// cell's profile, a walk along its run, that the rule never reads.
// What: The cell's own fields decide the class: abyss first, then the ramp flag (a cell has a ramp
// profile exactly when it has a ramp direction), then the cliff level.
// Trade-off: A second copy of `surface_class`'s three-way rule, kept beside the client's and
// checked against it by the client unit test `cut_level_classifies_as_surface_class`.
#[must_use]
pub fn marching_level(map: &GameMap, x: i64, y: i64) -> Option<i8> {
    let (Ok(ux), Ok(uy)) = (u32::try_from(x), u32::try_from(y)) else {
        return Some(-1);
    };
    match map.cell(ux, uy) {
        Err(_) => Some(-1),
        Ok(cell) if cell.terrain_kind == TerrainKind::Abyss => Some(-1),
        Ok(cell) if cell.ramp.is_some() => None,
        Ok(cell) => Some(i8::try_from(cell.cliff_level.0).unwrap_or(i8::MAX)),
    }
}

impl GameMap {
    /// The full cut of cell `(x, y)` (grid cells), if it has one (plan
    /// `2026-12-02-diagonal-cliff-walkability` D-1): [`DiagonalCut::of_block`] on the 3x3 block
    /// around it, read through [`marching_level`]. `None` for a cell off the map.
    // PERFORMANCE RATIONALE:
    // Why: The traversal predicate asks this of both ends of every ground segment, some twenty
    // thousand times a tick; a five-read pre-filter cost 4 % of a flat 100-unit tick.
    // What: Inlined: the cut bit of the map's clip summary (built with the map, dropped by
    // every mutable access to its cells) answers a cell without a cut; without the summary, one
    // read rejects a cell at level 0 (never cut), abyss or ramp, then five reads, then the 3x3
    // block.
    // Trade-off: A derived bit per cell and a scan when a map is built; the pre-filters restate
    // part of the rule, checked by `the_early_out_never_drops_a_cut` and
    // `a_level_zero_cell_is_never_cut`, the summary by `the_clip_summary_never_hides_a_clip`.
    #[must_use]
    #[inline]
    pub fn diagonal_cut(&self, x: u32, y: u32) -> Option<DiagonalCut> {
        if x >= self.width() || y >= self.height() || !self.may_be_cut(x, y) {
            return None;
        }
        let cell = self
            .cells()
            .get(y as usize * self.width() as usize + x as usize)?;
        if cell.cliff_level.0 == 0 || cell.terrain_kind == TerrainKind::Abyss || cell.ramp.is_some()
        {
            return None;
        }
        self.diagonal_cut_of_plateau(x, y)
    }

    /// The bevelled corners of cell `(x, y)` (grid cells; plan
    /// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-1′): [`ConvexBevel::corners_of_block`]
    /// on the 3x3 block around it, read through [`marching_level`]. Empty for a cell off the map.
    // PERFORMANCE RATIONALE:
    // Why: The traversal predicate, the swept-body test and placement ask this of every cell
    // they touch, and a full evaluation reads nine cells and runs the cut rule.
    // What: The map's clip summary stores every cell's bevel bits, so a map built and not since
    // edited answers from one byte; Amendment 2's one-read rejection of level-0 cells does not
    // carry over, because a level-0 cell is bevelled beside the void and at the map's corners.
    // Trade-off: The summary's byte per cell, shared with [`Self::diagonal_cut`]; checked by
    // `the_clip_summary_never_hides_a_clip`.
    #[must_use]
    #[inline]
    pub fn convex_bevels(&self, x: u32, y: u32) -> BevelCorners {
        if x >= self.width() || y >= self.height() {
            return BevelCorners::NONE;
        }
        if let Some(bits) = self.summarised_bevels(x, y) {
            return BevelCorners::from_bits(bits);
        }
        let (cx, cy) = (i64::from(x), i64::from(y));
        let mut block: BlockLevels = [[None; 3]; 3];
        for (b, row) in (-1..=1).zip(block.iter_mut()) {
            for (a, slot) in (-1..=1).zip(row.iter_mut()) {
                *slot = marching_level(self, cx + a, cy + b);
            }
        }
        ConvexBevel::corners_of_block(&block)
    }

    /// Whether the triangle of the clip of cell `cell` (grid cells) at its corner in direction
    /// `dir` (`(dx, dy)`, each `±1`) is open to movers of `class` (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-2): `class` crosses both of the cell's edges
    /// towards `L₁ = cell + (dx, 0)` and `L₂ = cell + (0, dy)`
    /// ([`Self::terrain_step_is_connected_in`]). The clip is the cell's diagonal cut or one of its
    /// convex bevels in that direction; the rule is the same for both.
    ///
    /// Never true for [`crate::TerrainClass::GROUND`]: a cut or bevel needs both neighbours below
    /// the cell, and ground crosses no level difference. Off the map, or towards a neighbour off
    /// the map, it is false.
    #[must_use]
    pub fn clip_is_open_in(
        &self,
        class: crate::TerrainClass,
        cell: (u32, u32),
        dir: (i8, i8),
    ) -> bool {
        let neighbour = |offset: (i8, i8)| {
            Some((
                cell.0.checked_add_signed(i32::from(offset.0))?,
                cell.1.checked_add_signed(i32::from(offset.1))?,
            ))
        };
        let crossable = |offset: (i8, i8)| {
            neighbour(offset)
                .is_some_and(|other| self.terrain_step_is_connected_in(class, cell, other))
        };
        !class.is_ground() && crossable((dir.0, 0)) && crossable((0, dir.1))
    }

    /// Whether the outline of `footprint` crosses the toe of a convex bevel (plan
    /// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-6′ item 2, Lemma L-4): one of its
    /// unit diagonal edges on the quarter lattice runs perpendicular to a toe through the
    /// midpoint of one of the toe's two unit edges. That is the only way an outline edge meets a
    /// toe at a point inside both, and the one placement the navigation mesh cannot take, since
    /// its constraints may not cross. An outline edge lying along a toe is no crossing: the mesh
    /// keeps it as the stronger `Wall`.
    ///
    /// Structures and resource nodes may otherwise cover bevelled cells (A3.10).
    #[must_use]
    pub fn outline_crosses_a_toe(&self, footprint: &PlacedFootprint) -> bool {
        let contour = footprint.contour();
        let count = contour.len();
        let per_cell = 2 * i64::from(LATTICE_PER_CELL);
        (0..count).any(|i| {
            let (u, v) = (contour[i], contour[(i + 1) % count]);
            let (sx, sy) = ((v.x - u.x).signum(), (v.y - u.y).signum());
            if sx == 0 || sy == 0 {
                return false;
            }
            let length = (v.x - u.x).abs();
            (0..length).any(|k| {
                // The unit edge's midpoint, doubled, in lattice units.
                let mid = (
                    i64::from(2 * (u.x + k * sx) + sx),
                    i64::from(2 * (u.y + k * sy) + sy),
                );
                let (Ok(cx), Ok(cy)) = (
                    u32::try_from(mid.0.div_euclid(per_cell)),
                    u32::try_from(mid.1.div_euclid(per_cell)),
                ) else {
                    return false;
                };
                self.convex_bevels(cx, cy).bevels((cx, cy)).any(|bevel| {
                    let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
                    let across = dx * dy == i64::from(sx * sy);
                    let on_toe = 2 * (dx * mid.0 + dy * mid.1)
                        == 2 * i64::from(LATTICE_PER_CELL) * bevel.foot_constant_doubled();
                    across && on_toe
                })
            })
        })
    }

    /// [`Self::diagonal_cut`] of a plateau cell `(x, y)` on the map above level 0: the
    /// five-read pre-filter, then the 3x3 block.
    fn diagonal_cut_of_plateau(&self, x: u32, y: u32) -> Option<DiagonalCut> {
        let (cx, cy) = (i64::from(x), i64::from(y));
        let level = |a: i64, b: i64| marching_level(self, cx + a, cy + b);
        let la = level(0, 0).filter(|&l| l >= 0)?;
        let east = level(1, 0)?;
        let west = level(-1, 0)?;
        let north = level(0, 1)?;
        let south = level(0, -1)?;
        let low_x = east < la || west < la;
        let low_y = north < la || south < la;
        if !(low_x && low_y) {
            return None;
        }
        let mut block: BlockLevels = [[None; 3]; 3];
        for (b, row) in (-1..=1).zip(block.iter_mut()) {
            for (a, slot) in (-1..=1).zip(row.iter_mut()) {
                *slot = level(a, b);
            }
        }
        DiagonalCut::of_block((x, y), &block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{CellFlags, CliffLevel, MapCell, RampDir};
    use sim_types::SimScalar;

    /// A 3x3 map whose cells have the marching levels `levels` (rows bottom to top, `-1` the
    /// abyss), with a ramp at `ramp` if given.
    #[expect(clippy::expect_used, reason = "a failed fixture is a failed test")]
    fn block_map(levels: [[i8; 3]; 3], ramp: Option<(u32, u32)>) -> GameMap {
        let mut map = GameMap::new(3, 3, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: 3x3 is a valid map size");
        for (j, row) in (0_u32..).zip(levels) {
            for (i, level) in (0_u32..).zip(row) {
                let cell = map
                    .cell_mut(i, j)
                    .expect("invariant: the cell lies on the 3x3 map");
                match u8::try_from(level) {
                    Ok(level) => cell.cliff_level = CliffLevel(level),
                    Err(_) => cell.terrain_kind = TerrainKind::Abyss,
                }
            }
        }
        if let Some((x, y)) = ramp {
            let cell = map
                .cell_mut(x, y)
                .expect("invariant: the ramp lies on the 3x3 map");
            cell.cliff_level = CliffLevel(0);
            cell.ramp = Some(RampDir::North);
            cell.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
        }
        map
    }

    /// A staircase step for direction `(1, 1)`, rows `j = 0..3` bottom to top: `X = (1, 1)` at 1,
    /// its low neighbours `L1 = (2, 1)` and `L2 = (1, 2)` and the diagonal `K = (2, 2)` at 0,
    /// everything else at 1, so both neighbouring corners are ground concave corners.
    const RUN_CELL: [[i8; 3]; 3] = [[1, 1, 1], [1, 1, 0], [1, 0, 0]];

    /// Whether cell `(1, 1)` of `map` is cut in direction `dir` at threshold `t`.
    fn cut_at(map: &GameMap, dir: (i8, i8), t: i8) -> bool {
        map.diagonal_cut(1, 1)
            .is_some_and(|cut| cut.dir == dir && cut.active(t))
    }

    /// One case of T-D1: why, the block, the direction, and the thresholds at which it is cut.
    type BlockCase = (&'static str, [[i8; 3]; 3], (i8, i8), &'static [i8]);

    /// T-D1 (plan `2026-12-02-diagonal-cliff-walkability` §6.1, the drawing plan's T-S2 table
    /// moved with the predicate): the full cut follows its 3x3 block.
    #[test]
    fn the_cut_follows_its_block() {
        let mut run_end = RUN_CELL;
        run_end[2][0] = 0;
        let mut rectangle = RUN_CELL;
        rectangle[2][0] = 0;
        rectangle[0][2] = 0;
        let void_only = [[1, 1, 1], [1, 1, -1], [1, -1, -1]];
        let mut open_behind = RUN_CELL;
        open_behind[0][0] = 0;
        let mut saddle = RUN_CELL;
        saddle[2][2] = 1;
        let stacked = [[2, 2, 2], [2, 2, 0], [2, 1, 0]];
        let low_backing = [[2, 2, 2], [2, 3, 0], [3, 0, 0]];
        let cases: [BlockCase; 10] = [
            (
                "a run cell: two ground concave corners",
                RUN_CELL,
                (1, 1),
                &[1],
            ),
            (
                "a run's end at a straight wall: one concave corner",
                run_end,
                (1, 1),
                &[1],
            ),
            (
                "a rectangle corner: no concave corner beside it",
                rectangle,
                (1, 1),
                &[],
            ),
            (
                "a void-only run: no concave corner has ground below",
                void_only,
                (1, 1),
                &[],
            ),
            (
                "the corner opposite C is not interior (a ridge)",
                open_behind,
                (1, 1),
                &[],
            ),
            ("a saddle: K is high", saddle, (1, 1), &[1]),
            ("the run's direction only", RUN_CELL, (-1, -1), &[]),
            ("the run's direction only", RUN_CELL, (1, -1), &[]),
            (
                "stacked: the cut run is max(L1, L2) < t <= level(X)",
                stacked,
                (1, 1),
                &[2],
            ),
            ("the backing caps the cut run", low_backing, (1, 1), &[1, 2]),
        ];
        let mut failures = Vec::new();
        for (why, levels, dir, holds) in cases {
            let map = block_map(levels, None);
            for t in 0..=4 {
                let expected = holds.contains(&t);
                if cut_at(&map, dir, t) != expected {
                    failures.push(format!("{why}: dir {dir:?} t {t}: expected {expected}"));
                }
            }
        }
        for y in 0..3 {
            for x in 0..3 {
                if block_map(RUN_CELL, Some((x, y)))
                    .diagonal_cut(1, 1)
                    .is_some()
                {
                    failures.push(format!(
                        "a ramp at ({x}, {y}) of the block: expected no cut"
                    ));
                }
            }
        }
        // The control: the same block without a ramp is cut, so the ramp cases test the ramp.
        if !cut_at(&block_map(RUN_CELL, None), (1, 1), 1) {
            failures.push("the run cell without a ramp: expected a cut".to_owned());
        }
        // The cut run's levels.
        let expected = DiagonalCut {
            cell: (1, 1),
            dir: (1, 1),
            la: 2,
            lb: 1,
            t_hi: 2,
        };
        if block_map(stacked, None).diagonal_cut(1, 1) != Some(expected) {
            failures.push(format!("stacked: expected {expected:?}"));
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// T-D1, the side test: a point on the foot is not beyond it, one raw unit towards `C` is, one
    /// raw unit back is not, in all four directions.
    #[test]
    fn beyond_is_the_open_half_plane_past_the_foot() {
        for dir in DIRECTIONS {
            let cut = DiagonalCut {
                cell: (5, 7),
                dir,
                la: 1,
                lb: 0,
                t_hi: 1,
            };
            // The cell's centre lies on its foot.
            let centre = SimVec2::new(
                SimScalar::from_num(5) + SimScalar::HALF,
                SimScalar::from_num(7) + SimScalar::HALF,
            );
            let nudge = |steps: i64| {
                SimVec2::new(
                    SimScalar::from_raw(centre.x.raw() + steps * i64::from(dir.0)),
                    centre.y,
                )
            };
            assert!(!cut.beyond(centre), "{dir:?}: the foot itself");
            assert!(cut.beyond(nudge(1)), "{dir:?}: one raw unit beyond");
            assert!(!cut.beyond(nudge(-1)), "{dir:?}: one raw unit behind");
            // The corner C is beyond, the opposite corner O behind.
            let (cx, cy) = (5 + i32::from(dir.0 > 0), 7 + i32::from(dir.1 > 0));
            let corner = SimVec2::new(SimScalar::from_num(cx), SimScalar::from_num(cy));
            let opposite = SimVec2::new(
                SimScalar::from_num(cx - i32::from(dir.0)),
                SimScalar::from_num(cy - i32::from(dir.1)),
            );
            assert!(cut.beyond(corner), "{dir:?}: the corner C");
            assert!(!cut.beyond(opposite), "{dir:?}: the opposite corner O");
        }
    }

    /// The clip summary only skips work it knows the answer to: the centre of a map built flat is
    /// proved free of cuts and bevels, a mutable access to its cells withdraws the proof, and a
    /// cell then cut is found; a cell built with a cut or a bevel is never proved free, and a
    /// flat map's four corner cells carry their bevels.
    #[test]
    #[expect(clippy::expect_used, reason = "a failed fixture is a failed test")]
    fn the_clip_summary_never_hides_a_clip() {
        let mut map = GameMap::new(3, 3, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: 3x3 is a valid map size");
        assert!(map.proved_unclipped(1, 1));
        for (x, y) in [(0, 0), (2, 0), (0, 2), (2, 2)] {
            assert!(!map.proved_unclipped(x, y), "corner ({x}, {y}) is bevelled");
            assert_eq!(map.convex_bevels(x, y).len(), 1);
        }
        let built = block_map(RUN_CELL, None);
        assert!(!built.proved_unclipped(1, 1), "edited through cell_mut");
        for (j, row) in (0_u32..).zip(RUN_CELL) {
            for (i, level) in (0_u32..).zip(row) {
                let level = u8::try_from(level).expect("invariant: RUN_CELL is ground");
                map.cell_mut(i, j)
                    .expect("invariant: on the 3x3 map")
                    .cliff_level = CliffLevel(level);
            }
        }
        assert!(!map.proved_unclipped(1, 1));
        assert!(
            map.diagonal_cut(1, 1).is_some(),
            "the edited step cell is cut"
        );
        let rebuilt = GameMap::from_cells(3, 3, map.cells().to_vec(), Vec::new(), Vec::new())
            .expect("invariant: the cells fill the 3x3 map");
        assert!(
            !rebuilt.proved_unclipped(1, 1),
            "a cell built with a cut is never proved free"
        );
        assert_eq!(rebuilt.diagonal_cut(1, 1), map.diagonal_cut(1, 1));
        for y in 0..3 {
            for x in 0..3 {
                assert_eq!(rebuilt.convex_bevels(x, y), map.convex_bevels(x, y));
            }
        }
    }

    /// No cell at level 0 is cut: on every block round a level-0 centre whose other cells take
    /// the levels -1 (the void) to 2, no direction's cut holds, so the one-read early-out of
    /// `GameMap::diagonal_cut` loses nothing.
    #[test]
    fn a_level_zero_cell_is_never_cut() {
        let mut checked = 0_u32;
        for code in 0..4_u32.pow(8) {
            let mut block: BlockLevels = [[Some(0); 3]; 3];
            let mut rest = code;
            for k in 0..9 {
                if k == 4 {
                    continue;
                }
                let level = i8::try_from(rest % 4).unwrap_or(0) - 1;
                rest /= 4;
                block[k / 3][k % 3] = Some(level);
            }
            assert_eq!(
                DiagonalCut::of_block((1, 1), &block),
                None,
                "block {block:?}"
            );
            checked += 1;
        }
        assert_eq!(checked, 65_536);
    }

    /// The early-out of `GameMap::diagonal_cut` drops no cut: on every block of the T-D1 shapes,
    /// in all four rotations and with each cell in turn lowered to each level, it agrees with
    /// `of_block` read directly.
    #[test]
    fn the_early_out_never_drops_a_cut() {
        let shapes: [[[i8; 3]; 3]; 3] = [
            RUN_CELL,
            [[2, 2, 2], [2, 2, 0], [2, 1, 0]],
            [[1, 1, 1], [1, 1, -1], [1, -1, -1]],
        ];
        let mut checked = 0_u32;
        for shape in shapes {
            let mut levels = shape;
            for _ in 0..4 {
                levels = rotate(levels);
                for j in 0..3 {
                    for i in 0..3 {
                        for lowered in -1..=3 {
                            let mut variant = levels;
                            variant[j][i] = lowered;
                            let map = block_map(variant, None);
                            let block = variant.map(|row| row.map(Some));
                            assert_eq!(
                                map.diagonal_cut(1, 1),
                                DiagonalCut::of_block((1, 1), &block),
                                "block {variant:?}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 0);
    }

    /// `levels` turned a quarter turn counter-clockwise.
    fn rotate(levels: [[i8; 3]; 3]) -> [[i8; 3]; 3] {
        let mut out = [[0; 3]; 3];
        for (j, row) in out.iter_mut().enumerate() {
            for (i, slot) in row.iter_mut().enumerate() {
                *slot = levels[i][2 - j];
            }
        }
        out
    }

    /// One case of T-BV1: why, the block, a ramp cell if any, and the bevelled directions of the
    /// centre cell `(1, 1)`.
    type BevelCase = (
        &'static str,
        [[i8; 3]; 3],
        Option<(u32, u32)>,
        &'static [(i8, i8)],
    );

    /// T-BV1 (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3, A3.6): the convex bevel
    /// follows its block, read through `GameMap::convex_bevels` and through
    /// `ConvexBevel::corners_of_block` directly.
    #[test]
    fn the_bevel_follows_its_block() {
        // Rows bottom to top; the centre (1, 1) is X, the corner (1, 1) of every case but the
        // rotations has L1 = (2, 1), L2 = (1, 2) and K = (2, 2).
        let lone_high = [[1, 1, 0], [1, 1, 0], [0, 0, 0]];
        let saddle = [[1, 1, 0], [1, 1, 0], [0, 0, 1]];
        let k_higher = [[1, 1, 0], [1, 1, 0], [0, 0, 2]];
        let two_level = [[2, 2, 1], [2, 2, 1], [0, 0, 0]];
        let pillar = [[0, 0, 0], [0, 1, 0], [0, 0, 0]];
        let void_side = [[1, 1, -1], [1, 1, -1], [-1, -1, -1]];
        let void_x = [[1, 1, 0], [1, -1, 0], [0, 0, 0]];
        let low_backing = [[2, 2, 2], [2, 3, 0], [3, 0, 0]];
        let all: &'static [(i8, i8)] = &DIRECTIONS;
        let mut cases: Vec<BevelCase> = vec![
            ("a lone-high corner", lone_high, None, &[(1, 1)]),
            ("a saddle: K high", saddle, None, &[(1, 1)]),
            ("K higher than X", k_higher, None, &[(1, 1)]),
            (
                "a two-level corner: X 2, L1 1, L2 0",
                two_level,
                None,
                &[(1, 1)],
            ),
            ("a one-cell pillar: four bevels", pillar, None, all),
            ("a void-side corner", void_side, None, &[(1, 1)]),
            ("a void X", void_x, None, &[]),
            ("a full cut's C", RUN_CELL, None, &[]),
            (
                "a cut whose backing is lower than X: the three other corners",
                low_backing,
                None,
                &[(1, -1), (-1, 1), (-1, -1)],
            ),
        ];
        for ramp in [(1, 1), (2, 1), (1, 2), (2, 2)] {
            cases.push(("a ramp in the dual cell", lone_high, Some(ramp), &[]));
        }
        for ramp in [(0, 0), (1, 0), (2, 0), (0, 1), (0, 2)] {
            cases.push((
                "a ramp elsewhere in the block: the cut refused, the bevel kept",
                RUN_CELL,
                Some(ramp),
                &[(1, 1)],
            ));
        }
        let mut failures = Vec::new();
        for (why, levels, ramp, expected) in &cases {
            let map = block_map(*levels, *ramp);
            let got: Vec<(i8, i8)> = map.convex_bevels(1, 1).directions().collect();
            if got != *expected {
                failures.push(format!(
                    "{why} (ramp {ramp:?}): bevels {got:?}, expected {expected:?}"
                ));
            }
        }
        // The control of the ramp cases: the same blocks without a ramp.
        if !block_map(lone_high, None)
            .convex_bevels(1, 1)
            .contains((1, 1))
        {
            failures.push("the lone-high corner without a ramp: expected a bevel".to_owned());
        }
        if block_map(RUN_CELL, None).diagonal_cut(1, 1).is_none() {
            failures.push("premise: the run cell without a ramp is cut".to_owned());
        }
        // All four directions: the lone-high corner turned a quarter at a time.
        let mut levels = lone_high;
        let mut seen = Vec::new();
        for _ in 0..4 {
            levels = rotate(levels);
            let bevels = block_map(levels, None).convex_bevels(1, 1);
            if bevels.len() != 1 {
                failures.push(format!(
                    "rotated {levels:?}: {bevels:?}, expected one bevel"
                ));
            }
            seen.extend(bevels.directions());
        }
        seen.sort_unstable();
        let mut want = all.to_vec();
        want.sort_unstable();
        if seen != want {
            failures.push(format!(
                "the rotations bevel {seen:?}, expected every direction"
            ));
        }
        // The map's query equals the block rule read directly.
        for (why, levels, _, _) in cases.iter().filter(|case| case.2.is_none()) {
            let block = levels.map(|row| row.map(Some));
            let direct = ConvexBevel::corners_of_block(&block);
            if direct != block_map(*levels, None).convex_bevels(1, 1) {
                failures.push(format!(
                    "{why}: corners_of_block {direct:?} differs from the map"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// T-BV1, the map: a flat map's four corner cells are bevelled towards the void off the map
    /// and no other cell is; a cell off the map has no bevel.
    #[test]
    #[expect(clippy::expect_used, reason = "a failed fixture is a failed test")]
    fn a_flat_map_is_bevelled_at_its_four_corners() {
        let map = GameMap::new(3, 3, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: 3x3 is a valid map size");
        let mut bevels = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                bevels.extend(map.convex_bevels(x, y).bevels((x, y)));
            }
        }
        let corner = |cell: (u32, u32), dir: (i8, i8)| ConvexBevel { cell, dir };
        assert_eq!(
            bevels,
            vec![
                corner((0, 0), (-1, -1)),
                corner((2, 0), (1, -1)),
                corner((0, 2), (-1, 1)),
                corner((2, 2), (1, 1)),
            ]
        );
        assert_eq!(map.convex_bevels(3, 0), BevelCorners::NONE);
    }

    /// T-BV1, the side test: a point on the toe is not beyond it, one raw unit towards `C` is, one
    /// raw unit back is not, in all four directions; `C` is beyond, the cell's centre is not.
    #[test]
    fn beyond_is_the_open_half_plane_past_the_toe() {
        for dir in DIRECTIONS {
            let bevel = ConvexBevel { cell: (5, 7), dir };
            let (cx, cy) = bevel.corner();
            assert_eq!(
                bevel.corner(),
                (5 + i64::from(dir.0 > 0), 7 + i64::from(dir.1 > 0))
            );
            assert_eq!(
                bevel.foot_constant_doubled().rem_euclid(2),
                1,
                "{dir:?}: 2κ is odd"
            );
            // The midpoint B = C − (0, dy/2) of the edge X|L₁ lies on the toe.
            let half = SimScalar::HALF.raw();
            let on_toe = SimVec2::new(
                SimScalar::from_raw(cx << 32),
                SimScalar::from_raw((cy << 32) - i64::from(dir.1) * half),
            );
            let nudge = |steps: i64| {
                SimVec2::new(
                    SimScalar::from_raw(on_toe.x.raw() + steps * i64::from(dir.0)),
                    on_toe.y,
                )
            };
            assert!(!bevel.beyond(on_toe), "{dir:?}: the toe itself");
            assert!(bevel.beyond(nudge(1)), "{dir:?}: one raw unit beyond");
            assert!(!bevel.beyond(nudge(-1)), "{dir:?}: one raw unit behind");
            let corner = SimVec2::new(SimScalar::from_raw(cx << 32), SimScalar::from_raw(cy << 32));
            let centre = SimVec2::new(
                SimScalar::from_num(5) + SimScalar::HALF,
                SimScalar::from_num(7) + SimScalar::HALF,
            );
            assert!(bevel.beyond(corner), "{dir:?}: the corner C");
            assert!(!bevel.beyond(centre), "{dir:?}: the cell's centre");
        }
    }

    /// `BevelCorners` keeps four bits in the direction order and drops higher ones.
    #[test]
    fn bevel_corners_are_four_bits_in_direction_order() {
        let set = BevelCorners::from_bits(0b1111_0101);
        assert_eq!(set.bits(), 0b0101);
        assert_eq!(set.len(), 2);
        assert!(!set.is_empty() && BevelCorners::NONE.is_empty());
        assert_eq!(set.directions().collect::<Vec<_>>(), vec![(1, 1), (-1, 1)]);
        assert!(set.contains((1, 1)) && !set.contains((1, -1)) && !set.contains((0, 1)));
    }

    /// `marching_level` reads off-map cells and the abyss as the void and ramps as `None`.
    #[test]
    fn marching_level_classifies_cells() {
        let map = block_map([[0, 1, -1], [2, 3, 0], [0, 0, 0]], Some((2, 2)));
        assert_eq!(marching_level(&map, -1, 0), Some(-1));
        assert_eq!(marching_level(&map, 3, 0), Some(-1));
        assert_eq!(marching_level(&map, 2, 0), Some(-1));
        assert_eq!(marching_level(&map, 1, 1), Some(3));
        assert_eq!(marching_level(&map, 2, 2), None);
        assert_eq!(map.diagonal_cut(3, 3), None);
    }

    /// D-2 of plan `2026-12-10-cliff-walkers-and-jumpers`: a clip is open to a class exactly when
    /// the class crosses both of the cell's edges towards the cells the clip faces. Ground never;
    /// a one-level cut opens to step 1; a cut that drops one level on one side and two on the
    /// other opens to step 2 only; a direction off the map is closed.
    #[test]
    fn a_clip_opens_to_a_class_that_crosses_both_of_its_edges() {
        use crate::TerrainClass;
        let (ground, step1, step2) = (
            TerrainClass::GROUND,
            TerrainClass::with_step(1),
            TerrainClass::with_step(2),
        );
        let run = block_map(RUN_CELL, None);
        assert!(run.diagonal_cut(1, 1).is_some_and(|cut| cut.dir == (1, 1)));
        assert!(!run.clip_is_open_in(ground, (1, 1), (1, 1)));
        assert!(run.clip_is_open_in(step1, (1, 1), (1, 1)));
        assert!(run.clip_is_open_in(step2, (1, 1), (1, 1)));
        // Level 2 over 0 towards L1 = (2, 1) and over 1 towards L2 = (1, 2).
        let stacked = block_map([[2, 2, 2], [2, 2, 0], [2, 1, 0]], None);
        assert!(stacked
            .diagonal_cut(1, 1)
            .is_some_and(|cut| cut.dir == (1, 1)));
        assert!(stacked.terrain_step_is_connected_in(step1, (1, 1), (1, 2)));
        assert!(!stacked.terrain_step_is_connected_in(step1, (1, 1), (2, 1)));
        assert!(
            !stacked.clip_is_open_in(step1, (1, 1), (1, 1)),
            "one side only"
        );
        assert!(stacked.clip_is_open_in(step2, (1, 1), (1, 1)));
        // A neighbour off the map is never crossed.
        assert!(!run.clip_is_open_in(step2, (0, 0), (-1, -1)));
        assert!(!run.clip_is_open_in(step2, (2, 2), (1, 1)));
    }
}
