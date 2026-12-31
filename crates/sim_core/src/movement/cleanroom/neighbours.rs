//! The neighbour grid of the clean-room layers 3 and 4 (plan `2026-12-20-cleanroom-movement`
//! WP-C5; prototype `sim.js` `rebuild()` / `near()`).
//!
//! # Responsibility
//! [`NeighbourGrid`] buckets bodies by the square cell of [`CELL`] world units their centre lies
//! in and answers "every body whose cell meets the square of half-side `r` round a point".
//! Answers come in a fixed order — cells by x, then y, then the body's index within the caller's
//! slice (ascending id) — exactly the prototype's scan order, so the layers that depend on scan
//! order (the steering trap adoption, the contact passes' Gauss–Seidel order) match it.
//!
//! # How it fits
//! The tick entry builds one grid over the snapshot (steering) and one over the integrated
//! positions (contact). The module is **pure**.
//!
//! # Invariants
//! - `entries` is sorted by (cell x, cell y, index); a query never allocates beyond `out`'s
//!   capacity growth.

use sim_types::{SimScalar, SimVec2};

/// The cell side in world units (prototype 2.0).
pub const CELL: i64 = 2;

/// One bucketed body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Entry {
    x: i64,
    y: i64,
    index: u32,
}

/// Bodies bucketed by cell (module documentation).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NeighbourGrid {
    entries: Vec<Entry>,
}

/// The cell coordinate of a world coordinate: floor of `raw / (CELL · 2^32)`.
fn cell_of(value: SimScalar) -> i64 {
    value.raw().div_euclid(CELL << 32)
}

impl NeighbourGrid {
    /// Rebuilds the grid over `positions` (index = slice position).
    // PERFORMANCE RATIONALE:
    // Why: The grid is rebuilt twice per tick over every moving body.
    // What: One retained vector, cleared and refilled, then sorted once.
    // Trade-off: The vector keeps its high-water capacity for the world's lifetime.
    pub fn rebuild(&mut self, positions: impl Iterator<Item = SimVec2>) {
        self.entries.clear();
        for (index, p) in positions.enumerate() {
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            self.entries.push(Entry {
                x: cell_of(p.x),
                y: cell_of(p.y),
                index,
            });
        }
        self.entries.sort_unstable();
    }

    /// Appends to `out` the indices of every body whose cell meets the square of half-side
    /// `reach` round `centre`, in scan order (module documentation). `out` is cleared first.
    pub fn query(&self, centre: SimVec2, reach: SimScalar, out: &mut Vec<u32>) {
        self.query_cells(Cells::round(centre, reach), out);
    }

    /// [`Self::query`] for the square that meets `cells`.
    pub fn query_cells(&self, cells: Cells, out: &mut Vec<u32>) {
        out.clear();
        for x in cells.x0..=cells.x1 {
            let start = self.entries.partition_point(|e| (e.x, e.y) < (x, cells.y0));
            for e in self.entries.iter().skip(start) {
                if e.x != x || e.y > cells.y1 {
                    break;
                }
                out.push(e.index);
            }
        }
    }
}

/// The cells a square meets: a query's answer depends on its square through these alone, so two
/// squares with equal `Cells` have the same answer from one grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cells {
    x0: i64,
    x1: i64,
    y0: i64,
    y1: i64,
}

impl Cells {
    /// The cells that meet the square of half-side `reach` round `centre`, world units.
    #[must_use]
    pub fn round(centre: SimVec2, reach: SimScalar) -> Self {
        Self {
            x0: cell_of(centre.x - reach),
            x1: cell_of(centre.x + reach),
            y0: cell_of(centre.y - reach),
            y1: cell_of(centre.y + reach),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> SimVec2 {
        SimVec2::from_i32(x, y)
    }

    #[test]
    fn a_query_returns_bodies_in_cell_then_index_order() {
        let mut grid = NeighbourGrid::default();
        grid.rebuild([p(5, 5), p(1, 1), p(3, 1), p(1, 3), p(20, 20), p(-1, 1)].into_iter());
        let mut out = Vec::new();
        grid.query(p(2, 2), SimScalar::from_i32(1), &mut out);
        // Cells (0,0): 1; (0,1): 3; (1,0): 2. Body 5 at x = −1 is in cell −1, outside.
        assert_eq!(out, vec![1, 3, 2]);
        grid.query(p(2, 2), SimScalar::from_i32(4), &mut out);
        assert_eq!(out, vec![5, 1, 3, 2, 0]);
    }
}
