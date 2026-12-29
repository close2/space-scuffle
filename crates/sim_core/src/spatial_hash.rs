//! The spatial hash grid of the world's units, for neighbourhood queries.
//!
//! Owns the bucket grid that target acquisition and production read: which units stand near a
//! point. Whoever rebuilds it inserts the units in entity order; nothing here reads the world.
//!
//! ## Invariants Maintained
//! 1. Coordinates are fixed point (`SimVec2`); a point off the map falls into the nearest bucket.
//! 2. [`SpatialHashGrid::query_radius`] returns ids in ascending order, for deterministic
//!    iteration; [`SpatialHashGrid::query_radius_unordered`] and
//!    [`SpatialHashGrid::query_radius_of_others`] in an order that depends only on what was
//!    inserted.
//! 3. A unit's owner is the one it had when it was inserted; the grid does not follow a change.

use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};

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

/// A unit in a bucket: its id, and the player it belonged to when it was inserted.
#[derive(Debug, Clone, Copy)]
struct Occupant {
    id: EntityId,
    owner: PlayerId,
}

/// 2D flat spatial hash grid accelerating entity neighborhood queries.
#[derive(Debug, Clone)]
pub struct SpatialHashGrid {
    cell_size: usize,
    width_cells: usize,
    height_cells: usize,
    buckets: Vec<Vec<Occupant>>,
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

    /// Inserts an entity of `owner` into the grid bucket corresponding to its world position.
    pub fn insert(&mut self, id: EntityId, owner: PlayerId, pos: SimVec2) {
        let cx = bucket_coordinate(pos.x.raw(), self.cell_size, self.width_cells);
        let cy = bucket_coordinate(pos.y.raw(), self.cell_size, self.height_cells);
        let idx = cy * self.width_cells + cx;
        if let Some(bucket) = self.buckets.get_mut(idx) {
            if bucket.is_empty() {
                self.occupied.push(idx);
            }
            bucket.push(Occupant { id, owner });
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
        for bucket in self.buckets_within(pos, radius) {
            out.extend(bucket.iter().map(|occupant| occupant.id));
        }
    }

    /// Like [`Self::query_radius_unordered`], without the units that belong to `player`.
    // PERFORMANCE RATIONALE:
    // Why: Late in a match most units stand among their own. A scan for enemies looked every one of
    // those up in the entity map only to read its owner, a tenth of a whole tick at 400 units.
    // What: The bucket holds each unit's owner, so a scan passes over its own side in the grid.
    // Trade-off: The owner is stored twice; the grid must be rebuilt before it is read after a unit
    // changed hands, as target acquisition does each tick.
    pub fn query_radius_of_others(
        &self,
        player: PlayerId,
        pos: SimVec2,
        radius: SimScalar,
        out: &mut Vec<EntityId>,
    ) {
        out.clear();
        for bucket in self.buckets_within(pos, radius) {
            let others = bucket.iter().filter(|occupant| occupant.owner != player);
            out.extend(others.map(|occupant| occupant.id));
        }
    }

    /// The buckets that the square around the circle at `pos` with `radius` (at least 1) touches,
    /// row by row.
    fn buckets_within(
        &self,
        pos: SimVec2,
        radius: SimScalar,
    ) -> impl Iterator<Item = &Vec<Occupant>> {
        let reach = radius.raw().max(1 << 32);
        let span = |value: SimScalar, cells| {
            let low = value.raw().saturating_sub(reach);
            let high = value.raw().saturating_add(reach);
            bucket_coordinate(low, self.cell_size, cells)
                ..=bucket_coordinate(high, self.cell_size, cells)
        };
        let columns = span(pos.x, self.width_cells);
        span(pos.y, self.height_cells)
            .filter_map(move |cy| {
                let row = cy * self.width_cells;
                self.buckets
                    .get(row + columns.start()..=row + columns.end())
            })
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scan for enemies finds exactly the units of the other owners, neutral ones included, that
    /// the plain query finds, in the same order, up to the edges of the map and beyond them.
    #[test]
    fn a_query_of_others_is_the_plain_query_without_the_players_own() {
        let mut grid = SpatialHashGrid::new(15, 9, SPATIAL_CELL_SIZE);
        let point = |x: i32, y: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let owner = |id: EntityId| match id.0 % 3 {
            0 => PlayerId::NEUTRAL,
            1 => PlayerId(0),
            _ => PlayerId(1),
        };
        let mut next = 0;
        for y in -1..=10 {
            for x in -1..=16 {
                let id = EntityId(next);
                grid.insert(id, owner(id), point(x, y));
                next += 1;
            }
        }
        let (mut all, mut others) = (Vec::new(), Vec::new());
        for (centre, radius) in [
            (point(7, 4), 3),
            (point(0, 0), 2),
            (point(15, 9), 0),
            (point(40, -40), 1),
            (point(7, 4), 100),
        ] {
            let radius = SimScalar::from_num(radius);
            grid.query_radius_unordered(centre, radius, &mut all);
            assert!(!all.is_empty(), "a bucket holds units");
            for player in [PlayerId(0), PlayerId(1), PlayerId::NEUTRAL] {
                grid.query_radius_of_others(player, centre, radius, &mut others);
                let expected: Vec<_> = all
                    .iter()
                    .copied()
                    .filter(|&id| owner(id) != player)
                    .collect();
                assert_eq!(others, expected);
            }
        }
    }
}
