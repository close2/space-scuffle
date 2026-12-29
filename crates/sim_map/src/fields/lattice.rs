//! The quarter-cell lattice of the clean-room fields and the packed wall mask on it.
//!
//! # Responsibility
//! [`FineLattice`] names the points of the fields: one every quarter world unit, `4w + 1` by
//! `4h + 1` for a `w × h` map, so point `(4x, 4y)` is the south-west corner of map cell `(x, y)`
//! (plan `2026-12-20-cleanroom-movement` D-6, Amendment 4 A4-1). [`WallMask`] is one bit per
//! point: set where the point lies on or inside a wall. It is the input of every field: the
//! terrain mask ([`WallMask::terrain`]), the true mask with every structure
//! ([`WallMask::from_map`]) and each player's belief ([`super::BeliefPassability`]) are all
//! wall masks.
//!
//! This module also owns the two rasterisation rules of the clearance field
//! ([`crate::pathfinding`], on the half-cell lattice): [`for_each_terrain_wall_point`], which the
//! mask shares, and [`for_each_footprint_wall_point`].
//!
//! # Invariants
//! - Terrain walls are exact on the lattice: blocked cells are closed squares, cliff edges closed
//!   segments, the map border is a wall, and a diagonal cut's outer triangle and a convex bevel's
//!   triangle (plan `2026-12-02-diagonal-cliff-walkability` D-1, Amendment 3 D-1′) are every
//!   lattice point of the closed triangle, read from the same exact rules as the mesh.
//! - Structures and standing resource nodes mark every lattice point of their closed shape
//!   (B-445), whose vertices are lattice points. A side that is not axis-aligned (a chamfer, an
//!   outline's edge) is also kept as a [`Slant`], from which the distance field takes the exact
//!   distance to the side: its lattice points alone leave gaps.
//! - Bits are packed 64 per word in point order; bits past the last point are always clear.

use sim_types::{SimScalar, SimVec2};

use super::wall_distance::PointRect;
use super::{FieldError, FINE_STEPS_PER_CELL};
use crate::footprint::PlacedFootprint;
use crate::grid::{GameMap, PlacedStructure};
use crate::traversal::TerrainClass;

/// The largest lattice side accepted, in points: a 1024-cell map side. Keeps every squared
/// distance and every point index far inside `u32`.
pub const MAX_LATTICE_SIDE: u32 = 4 * 1024 + 1;

/// The points of the clean-room fields: `width × height` points one quarter world unit apart,
/// point `(0, 0)` at the world origin. Point indices are row-major, `y · width + x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FineLattice {
    width: u32,
    height: u32,
}

impl FineLattice {
    /// The lattice of `map`: `4·width + 1` by `4·height + 1` points, every cell corner and the
    /// three quarter points between each pair of corners.
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a map side above 1024 cells.
    pub fn for_map(map: &GameMap) -> Result<Self, FieldError> {
        Self::with_points(
            map.width() * FINE_STEPS_PER_CELL + 1,
            map.height() * FINE_STEPS_PER_CELL + 1,
        )
    }

    /// A lattice of `width × height` points.
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] unless both sides lie in `2..=MAX_LATTICE_SIDE`.
    pub fn with_points(width: u32, height: u32) -> Result<Self, FieldError> {
        let fits = |side: u32| (2..=MAX_LATTICE_SIDE).contains(&side);
        if fits(width) && fits(height) {
            Ok(Self { width, height })
        } else {
            Err(FieldError::LatticeSize { width, height })
        }
    }

    /// Points per row.
    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    /// Points per column.
    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }

    /// Number of points.
    #[must_use]
    pub const fn len(self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Always false: a lattice has at least 2 × 2 points.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        false
    }

    /// The index of point `(x, y)`, or `None` outside the lattice.
    #[must_use]
    pub fn index(self, x: i64, y: i64) -> Option<u32> {
        let x = u32::try_from(x).ok().filter(|&x| x < self.width)?;
        let y = u32::try_from(y).ok().filter(|&y| y < self.height)?;
        Some(y * self.width + x)
    }

    /// The `(x, y)` lattice coordinates of point `index`.
    #[must_use]
    pub const fn coords(self, index: u32) -> (u32, u32) {
        (index % self.width, index / self.width)
    }

    /// The world position of point `index`: `(x/4, y/4)` world units.
    #[must_use]
    pub fn position(self, index: u32) -> SimVec2 {
        let (x, y) = self.coords(index);
        let quarter = |v: u32| SimScalar::from_raw(i64::from(v) << 30);
        SimVec2::new(quarter(x), quarter(y))
    }

    /// The point nearest to world position `pos`, rounding half up on each axis, clamped to the
    /// lattice (a position off the map maps to the nearest border point).
    #[must_use]
    pub fn nearest_point(self, pos: SimVec2) -> u32 {
        // Raw Q32.32 times 4 is lattice units in Q32.32; add a half and floor.
        let axis = |raw: i64, side: u32| {
            let steps = (i128::from(raw) * 4 + (1_i128 << 31)) >> 32;
            u32::try_from(steps.clamp(0, i128::from(side - 1))).unwrap_or(0)
        };
        axis(pos.y.raw(), self.height) * self.width + axis(pos.x.raw(), self.width)
    }

    /// The 8 neighbours of `index` that lie on the lattice, in increasing index order (rows
    /// `y − 1, y, y + 1`, columns left to right), each with whether the step is diagonal.
    pub fn neighbours(self, index: u32) -> impl Iterator<Item = (u32, bool)> {
        let (x, y) = self.coords(index);
        NEIGHBOUR_OFFSETS.into_iter().filter_map(move |(dx, dy)| {
            let n = self.index(i64::from(x) + dx, i64::from(y) + dy)?;
            Some((n, dx != 0 && dy != 0))
        })
    }
}

/// The 8 neighbour offsets in increasing index order.
pub(crate) const NEIGHBOUR_OFFSETS: [(i64, i64); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// A cliff seam: the cardinal edge between map cell `cell` and its east or north neighbour
/// `neighbour` (grid cells), both enterable and flat, that ground walls and a terrain class with
/// a cliff step opens ([`WallMask::terrain_for_with`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CliffSeam {
    /// The south or west cell of the edge.
    pub cell: (u32, u32),
    /// The cell across the edge: `(x + 1, y)` or `(x, y + 1)`.
    pub neighbour: (u32, u32),
}

/// A side of a stamped shape that is not axis-aligned, between two lattice points `(x, y)`
/// (lattice steps, quarter world units).
pub(super) type Slant = ((i64, i64), (i64, i64));

/// One bit per lattice point: set where the point lies on or inside a wall.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WallMask {
    lattice: FineLattice,
    /// The slanted sides of the stamped shapes, in stamping order.
    slants: Vec<Slant>,
    // PERFORMANCE RATIONALE:
    // Why: Each player's belief composes a mask per belief change, and the route cache keeps one
    // per (player, version); a 256-cell map has about a million points.
    // What: Bits packed 64 per `u64` word in point order, composed with word-wide OR.
    // Trade-off: Bit arithmetic on every read and write instead of a `Vec<bool>`, for an eighth
    // of the memory and a 64-fold faster union.
    words: Vec<u64>,
}

impl WallMask {
    /// A mask with no wall at all on `lattice`.
    #[must_use]
    pub fn open(lattice: FineLattice) -> Self {
        Self {
            lattice,
            slants: Vec::new(),
            words: vec![0; lattice.len().div_ceil(64)],
        }
    }

    /// The terrain walls of `map` (module invariants): the border, blocked cells, cliff edges,
    /// diagonal cuts' outer triangles and convex bevels' triangles. Structures are not included.
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a map side above 1024 cells.
    pub fn terrain(map: &GameMap) -> Result<Self, FieldError> {
        Self::terrain_for(map, TerrainClass::GROUND)
    }

    /// The terrain walls of `map` for movers of terrain class `class` (plan
    /// `2026-12-20-cleanroom-movement` Amendment 18, A18-4): [`Self::terrain`], except that a
    /// cliff edge between two flat cells whose levels differ by at most `class.max_cliff_step`
    /// is not a wall, and a diagonal cut's or convex bevel's triangle that `class` crosses
    /// ([`GameMap::clip_is_open_in`]) is not walled. This is the rule the per-class navigation
    /// mesh applies (`crate::traversal`); for [`TerrainClass::GROUND`] it equals
    /// [`Self::terrain`].
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a map side above 1024 cells.
    pub fn terrain_for(map: &GameMap, class: TerrainClass) -> Result<Self, FieldError> {
        Self::terrain_for_with(map, class, |_| true)
    }

    /// [`Self::terrain_for`] with a say over each cliff seam (plan
    /// `2026-12-20-cleanroom-movement` Amendment 22 (c), B-426): a cardinal edge between two
    /// enterable cells that ground walls but `class` opens is passed to `seam`, and stays open
    /// only if it returns `true`; otherwise it is walled as for ground. A cliff jumper's route
    /// layer walls the seams it could not land beyond. `terrain_for(map, class)` is
    /// `terrain_for_with(map, class, |_| true)`.
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a map side above 1024 cells.
    pub fn terrain_for_with(
        map: &GameMap,
        class: TerrainClass,
        seam: impl FnMut(CliffSeam) -> bool,
    ) -> Result<Self, FieldError> {
        let mut mask = Self::open(FineLattice::for_map(map)?);
        for_each_terrain_wall_point_with(map, class, FINE_STEPS_PER_CELL as usize, seam, |x, y| {
            mask.set_xy(x, y);
        });
        mask.mark_clipped_triangles(map, class);
        Ok(mask)
    }

    /// The true walls of `map`: [`Self::terrain`] plus every ground-blocking structure and
    /// standing resource node.
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a map side above 1024 cells.
    pub fn from_map(map: &GameMap) -> Result<Self, FieldError> {
        let mut mask = Self::terrain(map)?;
        for footprint in ground_blocking_footprints(map) {
            mask.stamp_footprint(&footprint);
        }
        Ok(mask)
    }

    /// The true walls of `map` for movers of terrain class `class`: [`Self::terrain_for`] plus
    /// every ground-blocking structure and standing resource node. For
    /// [`TerrainClass::GROUND`] it equals [`Self::from_map`].
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a map side above 1024 cells.
    pub fn from_map_for(map: &GameMap, class: TerrainClass) -> Result<Self, FieldError> {
        let mut mask = Self::terrain_for(map, class)?;
        mask.stamp_standing(map);
        Ok(mask)
    }

    /// Stamps every ground-blocking structure and standing resource node of `map`: on
    /// [`Self::terrain_for`] of the map's terrain it gives [`Self::from_map_for`].
    pub fn stamp_standing(&mut self, map: &GameMap) {
        for footprint in ground_blocking_footprints(map) {
            self.stamp_footprint(&footprint);
        }
    }

    /// The lattice this mask covers.
    #[must_use]
    pub const fn lattice(&self) -> FineLattice {
        self.lattice
    }

    /// Whether point `index` is a wall. A point off the lattice reads as a wall.
    #[must_use]
    pub fn is_wall(&self, index: u32) -> bool {
        let i = index as usize;
        i >= self.lattice.len() || self.words[i / 64] & (1 << (i % 64)) != 0
    }

    /// Marks point `index` as a wall; an index off the lattice is ignored.
    pub fn set(&mut self, index: u32) {
        let i = index as usize;
        if i < self.lattice.len() {
            self.words[i / 64] |= 1 << (i % 64);
        }
    }

    fn set_xy(&mut self, x: usize, y: usize) {
        if let (Ok(x), Ok(y)) = (i64::try_from(x), i64::try_from(y)) {
            if let Some(index) = self.lattice.index(x, y) {
                self.set(index);
            }
        }
    }

    /// Number of wall points.
    #[must_use]
    pub fn wall_count(&self) -> u32 {
        self.words.iter().map(|w| w.count_ones()).sum()
    }

    /// Adds every wall of `other` to this mask.
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when the two masks cover different lattices.
    pub fn union_with(&mut self, other: &Self) -> Result<(), FieldError> {
        if self.lattice != other.lattice {
            return Err(FieldError::LatticeMismatch);
        }
        for (word, theirs) in self.words.iter_mut().zip(&other.words) {
            *word |= theirs;
        }
        self.slants.extend_from_slice(&other.slants);
        Ok(())
    }

    /// Replaces this mask's bits by `other`'s.
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when the two masks cover different lattices.
    pub fn copy_from(&mut self, other: &Self) -> Result<(), FieldError> {
        if self.lattice != other.lattice {
            return Err(FieldError::LatticeMismatch);
        }
        self.words.copy_from_slice(&other.words);
        self.slants.clone_from(&other.slants);
        Ok(())
    }

    /// Calls `f` with every point whose wall bit differs between this mask and `other`, in
    /// increasing index order. The route layer derives its dirty tiles from these points on a
    /// belief change (plan `2026-12-20-cleanroom-movement` Amendment 7).
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when the two masks cover different lattices.
    pub fn for_each_changed_point(
        &self,
        other: &Self,
        mut f: impl FnMut(u32),
    ) -> Result<(), FieldError> {
        if self.lattice != other.lattice {
            return Err(FieldError::LatticeMismatch);
        }
        for (word_index, (mine, theirs)) in self.words.iter().zip(&other.words).enumerate() {
            let mut diff = mine ^ theirs;
            while diff != 0 {
                let bit = diff.trailing_zeros();
                diff &= diff - 1;
                let index = word_index * 64 + bit as usize;
                f(u32::try_from(index).unwrap_or(u32::MAX));
            }
        }
        Ok(())
    }

    /// Stamps a structure's or resource node's shape (module invariants): every point of the closed
    /// outline, which need not be convex (a geyser's is a star).
    pub fn stamp_footprint(&mut self, footprint: &PlacedFootprint) {
        let contour = footprint.contour();
        let point = |i: usize| {
            let vertex = contour[i % contour.len()];
            (i64::from(vertex.x), i64::from(vertex.y))
        };
        let sides = || (0..contour.len()).map(|i| (point(i), point(i + 1)));
        let xs = || contour.iter().map(|v| i64::from(v.x));
        let ys = || contour.iter().map(|v| i64::from(v.y));
        let (Some(x0), Some(x1), Some(y0), Some(y1)) =
            (xs().min(), xs().max(), ys().min(), ys().max())
        else {
            return;
        };
        for y in y0..=y1 {
            for x in x0..=x1 {
                if footprint.contains_point(x, y) {
                    if let Some(index) = self.lattice.index(x, y) {
                        self.set(index);
                    }
                }
            }
        }
        self.slants
            .extend(sides().filter(|((ax, ay), (bx, by))| ax != bx && ay != by));
    }

    /// The part of this mask on the points of `rect` (on the lattice), as a mask of its own whose
    /// first point is the rectangle's: its walls, and every slanted side, in the part's steps.
    ///
    /// # Errors
    /// [`FieldError::LatticeSize`] for a rectangle less than two points wide or high.
    pub(super) fn window(&self, rect: PointRect) -> Result<Self, FieldError> {
        let side = |lo: i64, hi: i64| u32::try_from(hi - lo + 1).unwrap_or(0);
        let lattice = FineLattice::with_points(side(rect.x0, rect.x1), side(rect.y0, rect.y1))?;
        let mut part = Self::open(lattice);
        for y in 0..i64::from(lattice.height) {
            for x in 0..i64::from(lattice.width) {
                let wall = self
                    .lattice
                    .index(rect.x0 + x, rect.y0 + y)
                    .is_some_and(|index| self.is_wall(index));
                if let Some(index) = lattice.index(x, y).filter(|_| wall) {
                    part.set(index);
                }
            }
        }
        let moved = |(x, y): (i64, i64)| (x - rect.x0, y - rect.y0);
        part.slants = self
            .slants
            .iter()
            .map(|&(a, b)| (moved(a), moved(b)))
            .collect();
        Ok(part)
    }

    /// The slanted sides of the stamped shapes.
    pub(super) fn slants(&self) -> &[Slant] {
        &self.slants
    }

    /// Stamps map cell `(x, y)` as a closed square: all 25 of its lattice points. Cells off the
    /// map are ignored.
    pub fn stamp_cell(&mut self, x: u32, y: u32) {
        let step = FINE_STEPS_PER_CELL as usize;
        for dy in 0..=step {
            for dx in 0..=step {
                self.set_xy(x as usize * step + dx, y as usize * step + dy);
            }
        }
    }

    /// Stamps a disc: every point strictly closer than `radius` world units to `centre`. A body
    /// on Hold Position is stamped this way into the belief of every player that knows it (plan D-5′ of Amendment 6 (c), CR-§3.1); the
    /// caller passes the radius it wants walled (the prototype uses the body radius less
    /// 0.04). A radius of zero or less stamps nothing.
    pub fn stamp_disc(&mut self, centre: SimVec2, radius: SimScalar) {
        if radius <= SimScalar::ZERO {
            return;
        }
        let r_raw = i128::from(radius.raw());
        let span = |c: i64| {
            let lo = ((i128::from(c) - r_raw) * 4) >> 32;
            let hi = (((i128::from(c) + r_raw) * 4) >> 32) + 1;
            (lo, hi)
        };
        let ((x0, x1), (y0, y1)) = (span(centre.x.raw()), span(centre.y.raw()));
        let r_sq = r_raw * r_raw;
        for y in y0.max(0)..=y1.min(i128::from(self.lattice.height) - 1) {
            for x in x0.max(0)..=x1.min(i128::from(self.lattice.width) - 1) {
                let dx = (x << 30) - i128::from(centre.x.raw());
                let dy = (y << 30) - i128::from(centre.y.raw());
                if dx * dx + dy * dy < r_sq {
                    if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) {
                        self.set_xy(x, y);
                    }
                }
            }
        }
    }

    /// Marks every lattice point of each walkable cell's diagonal cut outer triangle and of each
    /// convex bevel's triangle, closed (module invariants).
    fn mark_clipped_triangles(&mut self, map: &GameMap, class: TerrainClass) {
        let step = i64::from(FINE_STEPS_PER_CELL);
        for y in 0..map.height() {
            for x in 0..map.width() {
                // Each clip is the half-plane `dx·qx + dy·qy ≥ bound` (quarter units) inside the
                // closed cell.
                let mut clips: [Option<((i64, i64), i64)>; 5] = [None; 5];
                if map.terrain_step_is_connected((x, y), (x, y)) {
                    if let Some(cut) = map
                        .diagonal_cut(x, y)
                        .filter(|cut| !map.clip_is_open_in(class, (x, y), cut.dir))
                    {
                        let dir = (i64::from(cut.dir.0), i64::from(cut.dir.1));
                        clips[0] = Some((dir, step * cut.foot_constant()));
                    }
                }
                let closed_bevels = map
                    .convex_bevels(x, y)
                    .bevels((x, y))
                    .filter(|bevel| !map.clip_is_open_in(class, (x, y), bevel.dir));
                for (slot, bevel) in clips[1..].iter_mut().zip(closed_bevels) {
                    let dir = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
                    *slot = Some((dir, 2 * bevel.foot_constant_doubled()));
                }
                for ((dx, dy), bound) in clips.into_iter().flatten() {
                    for qy in 0..=step {
                        for qx in 0..=step {
                            let (px, py) = (i64::from(x) * step + qx, i64::from(y) * step + qy);
                            if dx * px + dy * py >= bound {
                                if let Some(index) = self.lattice.index(px, py) {
                                    self.set(index);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Every standing ground-blocking structure's and resource node's placed shape, structures in
/// id order, then nodes in table order. An open footprint (plan `2026-12-15-swarm-playable`
/// D-8) walls nothing and is skipped.
pub(crate) fn ground_blocking_footprints(
    map: &GameMap,
) -> impl Iterator<Item = PlacedFootprint> + '_ {
    let structures = map
        .ground_blocking_structures()
        .map(PlacedStructure::footprint);
    let nodes = map
        .resources()
        .iter()
        .filter_map(|resource| resource.placed.map(|placed| placed.footprint));
    structures.chain(nodes)
}

/// Calls `mark(x, y)` for every point of the lattice with `scale` points per cell side
/// (`scale · w + 1` by `scale · h + 1` points) that lies on a terrain wall of `map`: the border,
/// every point of a closed blocked cell (a cell no ground unit may enter), and every point of a
/// closed cliff edge between two enterable cells that do not connect. Diagonal cuts and bevels
/// are left to the caller, whose lattice decides how they are represented. Points may be
/// reported more than once.
pub(crate) fn for_each_terrain_wall_point(
    map: &GameMap,
    scale: usize,
    mark: impl FnMut(usize, usize),
) {
    for_each_terrain_wall_point_in(map, TerrainClass::GROUND, scale, mark);
}

/// As [`for_each_terrain_wall_point`] for movers of `class`: a cliff edge is closed only where
/// the two cells do not connect in `class` ([`GameMap::terrain_step_is_connected_in`]).
pub(crate) fn for_each_terrain_wall_point_in(
    map: &GameMap,
    class: TerrainClass,
    scale: usize,
    mark: impl FnMut(usize, usize),
) {
    for_each_terrain_wall_point_with(map, class, scale, |_| true, mark);
}

/// As [`for_each_terrain_wall_point_in`], except that a cliff seam `class` opens (an edge ground
/// walls) is closed too when `seam` refuses it ([`WallMask::terrain_for_with`]).
fn for_each_terrain_wall_point_with(
    map: &GameMap,
    class: TerrainClass,
    scale: usize,
    mut seam: impl FnMut(CliffSeam) -> bool,
    mut mark: impl FnMut(usize, usize),
) {
    let (width, height) = (map.width() as usize, map.height() as usize);
    let (columns, rows) = (scale * width + 1, scale * height + 1);
    for x in 0..columns {
        mark(x, 0);
        mark(x, rows - 1);
    }
    for y in 0..rows {
        mark(0, y);
        mark(columns - 1, y);
    }
    let mut walled = |cell: (u32, u32), neighbour: (u32, u32)| {
        map.terrain_step_is_connected(neighbour, neighbour)
            && (!map.terrain_step_is_connected_in(class, cell, neighbour)
                || (!map.terrain_step_is_connected(cell, neighbour)
                    && !seam(CliffSeam { cell, neighbour })))
    };
    for y in 0..map.height() {
        for x in 0..map.width() {
            let (cx, cy) = (x as usize * scale, y as usize * scale);
            let cell = (x, y);
            if !map.terrain_step_is_connected(cell, cell) {
                for oy in 0..=scale {
                    for ox in 0..=scale {
                        mark(cx + ox, cy + oy);
                    }
                }
                continue;
            }
            if x + 1 < map.width() && walled(cell, (x + 1, y)) {
                for offset in 0..=scale {
                    mark(cx + scale, cy + offset);
                }
            }
            if y + 1 < map.height() && walled(cell, (x, y + 1)) {
                for offset in 0..=scale {
                    mark(cx + offset, cy + scale);
                }
            }
        }
    }
}

/// Calls `mark(x, y)` for the four corners of every sub-cell of the lattice with `scale` points
/// per cell side whose open interior meets `footprint`'s open interior (contour plan D-6;
/// `scale` divides 4, the footprint lattice's quarter cells). For a full-box shape that is
/// every lattice point of its closed cells.
pub(crate) fn for_each_footprint_wall_point(
    footprint: &PlacedFootprint,
    scale: usize,
    mut mark: impl FnMut(usize, usize),
) {
    let scale_i = i64::try_from(scale).unwrap_or(1).max(1);
    let side = (i64::from(FINE_STEPS_PER_CELL) / scale_i).max(1);
    let (left, bottom) = (
        i64::from(footprint.top_left.0) * scale_i,
        i64::from(footprint.top_left.1) * scale_i,
    );
    let (right, top) = (
        left + scale_i * i64::from(footprint.width),
        bottom + scale_i * i64::from(footprint.height),
    );
    for sy in bottom..top {
        for sx in left..right {
            if footprint.meets_open_square(sx * side, sy * side, side) {
                let (Ok(x), Ok(y)) = (usize::try_from(sx), usize::try_from(sy)) else {
                    continue;
                };
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    mark(x + dx, y + dy);
                }
            }
        }
    }
}
