//! The spatial hash grid of the world's units, for neighbourhood queries.
//!
//! Owns the bucket grid that target acquisition and production read: which units stand near a
//! point. Whoever rebuilds it inserts the units in entity order; nothing here reads the world.
//!
//! ## Invariants Maintained
//! 1. Coordinates are fixed point (`SimVec2`); a point off the map falls into the nearest bucket.
//! 2. [`SpatialHashGrid::query_radius`] returns ids in ascending order, for deterministic
//!    iteration; [`SpatialHashGrid::query_radius_unordered`] in an order that depends only on what
//!    was inserted.

use sim_types::{EntityId, SimScalar, SimVec2};

// PERFORMANCE RATIONALE:
// Why: Naive O(N^2) pairwise distance checks for 400 units perform 160,000 checks per tick.
// What: Partition 2D world space into a flat spatial hash grid with 2.0x2.0 cell sizing, and
// clear only the buckets used, so an empty map costs nothing however large it is.
// Trade-off: Memory pre-allocated once during world initialization; neighborhood queries
// run in O(1) time per entity, reducing pairwise checks to O(N).

/// Default cell size in world units for the spatial hash grid.
pub const SPATIAL_CELL_SIZE: usize = 2;

/// Default grid width in 1x1 cells.
pub const GRID_WIDTH: usize = 128;

/// Default grid height in 1x1 cells.
pub const GRID_HEIGHT: usize = 128;

/// Spatial bucket index of a raw Q32.32 coordinate, clamped into `0..cells`.
#[inline]
pub(crate) fn bucket_coordinate(raw: i64, cell_size: usize, cells: usize) -> usize {
    let whole = usize::try_from(raw >> 32).unwrap_or(0);
    (whole / cell_size).min(cells.saturating_sub(1))
}

/// 2D flat spatial hash grid accelerating entity neighborhood queries.
#[derive(Debug, Clone)]
pub struct SpatialHashGrid {
    cell_size: usize,
    width_cells: usize,
    height_cells: usize,
    buckets: Vec<Vec<EntityId>>,
    occupied: Vec<usize>,
}

impl Default for SpatialHashGrid {
    fn default() -> Self {
        Self::new(GRID_WIDTH, GRID_HEIGHT, SPATIAL_CELL_SIZE)
    }
}

impl SpatialHashGrid {
    /// Constructs a spatial hash grid for a map of dimensions `map_width x map_height`.
    #[must_use]
    pub fn new(map_width: usize, map_height: usize, cell_size: usize) -> Self {
        let cs = cell_size.max(1);
        let width_cells = map_width.div_ceil(cs);
        let height_cells = map_height.div_ceil(cs);
        let total_buckets = width_cells.saturating_mul(height_cells).max(1);

        Self {
            cell_size: cs,
            width_cells,
            height_cells,
            buckets: vec![Vec::with_capacity(8); total_buckets],
            occupied: Vec::new(),
        }
    }

    /// Clears all entity references from the spatial hash grid.
    pub fn clear(&mut self) {
        for &index in &self.occupied {
            self.buckets[index].clear();
        }
        self.occupied.clear();
    }

    /// Inserts an entity into the grid bucket corresponding to its world position.
    pub fn insert(&mut self, id: EntityId, pos: SimVec2) {
        let cx = bucket_coordinate(pos.x.raw(), self.cell_size, self.width_cells);
        let cy = bucket_coordinate(pos.y.raw(), self.cell_size, self.height_cells);
        let idx = cy * self.width_cells + cx;
        if let Some(bucket) = self.buckets.get_mut(idx) {
            if bucket.is_empty() {
                self.occupied.push(idx);
            }
            bucket.push(id);
        }
    }

    /// Queries all entities located in buckets overlapping a circle centered at `pos` with `radius`.
    /// Results are populated into `out` and sorted deterministically.
    pub fn query_radius(&self, pos: SimVec2, radius: SimScalar, out: &mut Vec<EntityId>) {
        self.query_radius_unordered(pos, radius, out);
        // Guarantee deterministic candidate ordering
        out.sort_unstable();
    }

    /// Like [`Self::query_radius`], in grid order rather than sorted by ID.
    ///
    /// The order is a pure function of the inserted positions, so this stays deterministic.
    // PERFORMANCE RATIONALE:
    // Why: Sorting neighbours was about a quarter of target acquisition in a 400-unit battle.
    // What: Callers that rank candidates by a total order get them unsorted.
    // Trade-off: Those callers must not depend on visiting order.
    pub fn query_radius_unordered(&self, pos: SimVec2, radius: SimScalar, out: &mut Vec<EntityId>) {
        out.clear();
        let reach = radius.raw().max(1 << 32);
        let low = |value: SimScalar, cells| {
            bucket_coordinate(value.raw().saturating_sub(reach), self.cell_size, cells)
        };
        let high = |value: SimScalar, cells| {
            bucket_coordinate(value.raw().saturating_add(reach), self.cell_size, cells)
        };
        for cy in low(pos.y, self.height_cells)..=high(pos.y, self.height_cells) {
            for cx in low(pos.x, self.width_cells)..=high(pos.x, self.width_cells) {
                let idx = cy * self.width_cells + cx;
                if let Some(bucket) = self.buckets.get(idx) {
                    out.extend_from_slice(bucket);
                }
            }
        }
    }
}
