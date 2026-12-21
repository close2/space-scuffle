//! The 16×16-point tiles of the route layer's coarse level (plan `2026-12-20-cleanroom-movement`
//! Amendment 6 (b), Amendment 7; design CR-§3.1 "tile portal graph").
//!
//! # Responsibility
//! [`TileGrid`] cuts a [`FineLattice`] into square tiles of [`TILE_SIDE`] points per side, row
//! by row from the origin; the last column and row of tiles are narrower when the lattice side
//! is not a multiple of 16 (a `4w + 1`-point lattice always leaves a last tile one point wide).
//! It answers which tile a point lies in, the points of a tile, a tile's eight neighbours, and
//! which tiles a belief change makes dirty ([`TileGrid::dirty_tiles`]). The component labels
//! ([`super::TileComponents`]), the portal graph ([`super::PortalGraph`]) and the corridor
//! fields ([`super::CorridorFieldBuilder`]) all share it.
//!
//! # Invariants
//! - Tile indices are row-major, `ty · columns + tx`; every point lies in exactly one tile.
//! - Every list a function returns is in increasing tile index order.

use sim_types::{SimScalar, SimVec2};

use super::lattice::{FineLattice, WallMask};
use super::FieldError;

/// Points per tile side: 16 lattice points, four world units (CR-§3.1's "16×16 cells" on the
/// quarter-unit lattice the fields use).
// PERFORMANCE RATIONALE:
// Why: The coarse search runs over portal nodes instead of points; the tile side sets how much
// of the map one corridor tile adds and how many portals the graph has.
// What: 16 points per side, the prototype's measured choice (P-1: 7.7 % of a whole-map field
// per order on the 256×256 canyon scene).
// Trade-off: Larger tiles give fewer nodes but wider corridors; smaller ones the reverse.
pub const TILE_SIDE: u32 = 16;

/// The points a tile covers: `x0 .. x0 + width` by `y0 .. y0 + height` lattice points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileBounds {
    /// First lattice column.
    pub x0: u32,
    /// First lattice row.
    pub y0: u32,
    /// Columns (1 to [`TILE_SIDE`]).
    pub width: u32,
    /// Rows (1 to [`TILE_SIDE`]).
    pub height: u32,
}

impl TileBounds {
    /// Whether lattice point `(x, y)` lies in the tile.
    #[must_use]
    pub const fn contains(self, x: u32, y: u32) -> bool {
        x >= self.x0 && x < self.x0 + self.width && y >= self.y0 && y < self.y0 + self.height
    }

    /// Number of points in the tile.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.width * self.height
    }

    /// Always false: a tile has at least one point.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        false
    }

    /// The tile-local index of lattice point `(x, y)`, row-major; the point must lie inside.
    #[must_use]
    pub const fn local(self, x: u32, y: u32) -> u32 {
        (y - self.y0) * self.width + (x - self.x0)
    }
}

/// The tiles of one lattice (module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileGrid {
    lattice: FineLattice,
    columns: u32,
    rows: u32,
}

impl TileGrid {
    /// The tiles of `lattice`.
    #[must_use]
    pub const fn new(lattice: FineLattice) -> Self {
        Self {
            lattice,
            columns: lattice.width().div_ceil(TILE_SIDE),
            rows: lattice.height().div_ceil(TILE_SIDE),
        }
    }

    /// The lattice the tiles cover.
    #[must_use]
    pub const fn lattice(self) -> FineLattice {
        self.lattice
    }

    /// Tiles per row.
    #[must_use]
    pub const fn columns(self) -> u32 {
        self.columns
    }

    /// Tiles per column.
    #[must_use]
    pub const fn rows(self) -> u32 {
        self.rows
    }

    /// Number of tiles.
    #[must_use]
    pub const fn len(self) -> usize {
        self.columns as usize * self.rows as usize
    }

    /// Always false: a lattice has at least one tile.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        false
    }

    /// The tile of lattice point `index` (which must lie on the lattice).
    #[must_use]
    pub const fn tile_of(self, index: u32) -> u32 {
        let (x, y) = self.lattice.coords(index);
        (y / TILE_SIDE) * self.columns + x / TILE_SIDE
    }

    /// The points of tile `tile`.
    #[must_use]
    pub fn bounds(self, tile: u32) -> TileBounds {
        let (tx, ty) = (tile % self.columns, tile / self.columns);
        let (x0, y0) = (tx * TILE_SIDE, ty * TILE_SIDE);
        TileBounds {
            x0,
            y0,
            width: TILE_SIDE.min(self.lattice.width() - x0),
            height: TILE_SIDE.min(self.lattice.height() - y0),
        }
    }

    /// The up to eight tiles around `tile`, in increasing index order (rows above, level,
    /// below; columns left to right).
    pub fn neighbours(self, tile: u32) -> impl Iterator<Item = u32> {
        let (tx, ty) = (
            i64::from(tile % self.columns),
            i64::from(tile / self.columns),
        );
        let (columns, rows) = (i64::from(self.columns), i64::from(self.rows));
        (-1_i64..=1)
            .flat_map(|dy| (-1_i64..=1).map(move |dx| (dx, dy)))
            .filter_map(move |(dx, dy)| {
                let (x, y) = (tx + dx, ty + dy);
                let inside =
                    (dx, dy) != (0, 0) && (0..columns).contains(&x) && (0..rows).contains(&y);
                inside.then(|| u32::try_from(y * columns + x).unwrap_or(u32::MAX))
            })
    }

    /// The tiles within `pad` lattice steps (Chebyshev) of any point whose wall bit differs
    /// between `old` and `new`, sorted. A wall change at a point moves the wall distance only
    /// at points closer to it than their new or old distance, so a quantity that reads the
    /// distance up to `D` (1/64 units) changes only within `⌈D/16⌉` steps of a changed point:
    /// the caller passes that, plus slack (plan Amendment 7: `⌈(r + 0.5)/0.25⌉` points for the
    /// labels, the wall fade added for the graph's costs).
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when a mask covers another lattice.
    pub fn dirty_tiles(
        self,
        old: &WallMask,
        new: &WallMask,
        pad: u32,
    ) -> Result<Vec<u32>, FieldError> {
        if old.lattice() != self.lattice {
            return Err(FieldError::LatticeMismatch);
        }
        let mut dirty = vec![false; self.len()];
        let lattice = self.lattice;
        let (columns, rows) = (self.columns, self.rows);
        old.for_each_changed_point(new, |index| {
            let (x, y) = lattice.coords(index);
            let (tx0, tx1) = (x.saturating_sub(pad) / TILE_SIDE, (x + pad) / TILE_SIDE);
            let (ty0, ty1) = (y.saturating_sub(pad) / TILE_SIDE, (y + pad) / TILE_SIDE);
            for ty in ty0..=ty1.min(rows - 1) {
                for tx in tx0..=tx1.min(columns - 1) {
                    dirty[(ty * columns + tx) as usize] = true;
                }
            }
        })?;
        Ok(dirty
            .iter()
            .enumerate()
            .filter(|&(_, &d)| d)
            .map(|(t, _)| u32::try_from(t).unwrap_or(u32::MAX))
            .collect())
    }

    /// Adds to `tiles` (sorted, as [`Self::dirty_tiles`] returns it) every tile within `pad`
    /// lattice steps (Chebyshev) of a point of the disc of `radius` world units at `centre`,
    /// keeping it sorted and without repeats. A holder disc changes the wall distance near it
    /// even where it walls no lattice point ([`super::WallDistanceField::build_with_holders`],
    /// B-441), so the route marks each added or removed holder this way as well.
    pub fn add_disc_tiles(
        self,
        tiles: &mut Vec<u32>,
        centre: SimVec2,
        radius: SimScalar,
        pad: u32,
    ) {
        let radius = i128::from(radius.raw().max(0));
        let span = |c: i64, points: u32| {
            let lo = (((i128::from(c) - radius) * 4) >> 32) - i128::from(pad);
            let hi = ((((i128::from(c) + radius) * 4) >> 32) + 1) + i128::from(pad);
            let last = i128::from(points.saturating_sub(1));
            let clamp = |v: i128| u32::try_from(v.clamp(0, last)).unwrap_or(0);
            (clamp(lo) / TILE_SIDE, clamp(hi) / TILE_SIDE)
        };
        let (tx0, tx1) = span(centre.x.raw(), self.lattice.width());
        let (ty0, ty1) = span(centre.y.raw(), self.lattice.height());
        for ty in ty0..=ty1.min(self.rows - 1) {
            for tx in tx0..=tx1.min(self.columns - 1) {
                tiles.push(ty * self.columns + tx);
            }
        }
        tiles.sort_unstable();
        tiles.dedup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_tiles_cover_the_disc_and_its_pad_once_each() -> Result<(), FieldError> {
        // 65×65 points: 5×5 tiles, the last one point wide. A disc of radius 1/8 at world
        // (4.0, 4.0) is at lattice (16, 16), the corner of tiles 0, 1, 5 and 6.
        let grid = TileGrid::new(FineLattice::with_points(65, 65)?);
        let centre = SimVec2::from_i32(4, 4);
        let radius = SimScalar::from_raw(1 << 29);
        let mut tiles = vec![6];
        grid.add_disc_tiles(&mut tiles, centre, radius, 0);
        assert_eq!(tiles, vec![0, 1, 5, 6]);
        // A pad of 17 steps reaches lattice 33 at most: tile 2 (32..48) but not tile 3.
        let mut padded = Vec::new();
        grid.add_disc_tiles(&mut padded, centre, radius, 16);
        assert_eq!(padded, vec![0, 1, 2, 5, 6, 7, 10, 11, 12]);
        // Clamped at the lattice edge.
        let mut edge = Vec::new();
        grid.add_disc_tiles(&mut edge, SimVec2::from_i32(16, 16), radius, 0);
        assert_eq!(edge, vec![18, 19, 23, 24]);
        Ok(())
    }

    #[test]
    fn a_quarter_lattice_leaves_a_one_point_last_tile() -> Result<(), FieldError> {
        // A 16-cell map: 65 points, tiles of 16, 16, 16, 16 and 1 points.
        let grid = TileGrid::new(FineLattice::with_points(65, 33)?);
        assert_eq!((grid.columns(), grid.rows(), grid.len()), (5, 3, 15));
        assert_eq!(
            grid.bounds(4),
            TileBounds {
                x0: 64,
                y0: 0,
                width: 1,
                height: 16
            }
        );
        assert_eq!(grid.bounds(14).height, 1);
        assert_eq!(grid.tile_of(0), 0);
        assert_eq!(grid.tile_of(15), 0);
        assert_eq!(grid.tile_of(16), 1);
        assert_eq!(grid.tile_of(16 * 65 + 64), 9);
        let b = grid.bounds(6);
        assert!(b.contains(16, 16) && !b.contains(32, 16));
        assert_eq!(b.local(17, 18), 2 * 16 + 1);
        Ok(())
    }

    #[test]
    fn neighbours_are_in_index_order_and_clipped() -> Result<(), FieldError> {
        let grid = TileGrid::new(FineLattice::with_points(48, 48)?);
        assert_eq!(grid.neighbours(0).collect::<Vec<_>>(), vec![1, 3, 4]);
        assert_eq!(
            grid.neighbours(4).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 5, 6, 7, 8]
        );
        assert_eq!(grid.neighbours(8).collect::<Vec<_>>(), vec![4, 5, 7]);
        Ok(())
    }

    #[test]
    fn dirty_tiles_pad_changed_points() -> Result<(), FieldError> {
        let lattice = FineLattice::with_points(48, 48)?;
        let grid = TileGrid::new(lattice);
        let old = WallMask::open(lattice);
        let mut new = old.clone();
        assert_eq!(grid.dirty_tiles(&old, &new, 3)?, Vec::<u32>::new());
        new.set(20 * 48 + 20); // tile 4's interior
        assert_eq!(grid.dirty_tiles(&old, &new, 3)?, vec![4]);
        assert_eq!(grid.dirty_tiles(&old, &new, 5)?, vec![0, 1, 3, 4]);
        new.set(47 * 48 + 47);
        assert_eq!(grid.dirty_tiles(&old, &new, 0)?, vec![4, 8]);
        let other = WallMask::open(FineLattice::with_points(5, 5)?);
        assert_eq!(
            grid.dirty_tiles(&other, &new, 0),
            Err(FieldError::LatticeMismatch)
        );
        Ok(())
    }
}
