//! Where an enemy may still be: the memory that keeps an attack going until the match ends.
//!
//! # Responsibility
//! [`Search`] remembers when each part of the map was last seen and names the next place to look
//! (plan `2026-12-21-scripted-opponent` D-7): enemy start locations never seen, then resource
//! nodes and ground never seen, those nearest an enemy start first, then the ground seen longest
//! ago.
//!
//! # Invariants
//! - The map is judged in square tiles of [`TILE_CELLS`] cells, by the cell at their middle.
//! - A place given up on counts as seen, so an unreachable one cannot hold the search.

use crate::sight::{cell_of, Sight};
use sim_types::{SimScalar, SimVec2};

/// Side of a tile, in cells.
const TILE_CELLS: u32 = 4;

/// How far apart two search parties look, world units.
const APART: SimScalar = SimScalar::from_i32(12);

/// When each tile was last seen.
#[derive(Debug, Clone, Default)]
pub(crate) struct Search {
    /// Tiles per row; 0 before the first look.
    columns: u32,
    /// Row-major: the tick a tile was last seen, `None` if never.
    seen: Vec<Option<u32>>,
    /// Centres of the start locations of the other players, world units.
    starts: Vec<SimVec2>,
}

impl Search {
    /// A search that begins at the start locations `starts`, world units.
    pub fn new(starts: Vec<SimVec2>) -> Self {
        Self {
            starts,
            ..Self::default()
        }
    }

    /// The start location of another player nearest `from`.
    pub fn nearest_start(&self, from: SimVec2) -> Option<SimVec2> {
        self.starts
            .iter()
            .copied()
            .min_by_key(|start| (start.distance_sq(from), start.x, start.y))
    }

    /// How far `place` is from the nearest of those starts; zero without any.
    pub fn start_distance(&self, place: SimVec2) -> SimScalar {
        let ways = self.starts.iter().map(|start| start.distance(place));
        ways.min().unwrap_or(SimScalar::ZERO)
    }

    /// Notes what `sight` shows now.
    pub fn look(&mut self, sight: Sight<'_>) {
        let (width, height) = sight.map_size();
        self.columns = width.div_ceil(TILE_CELLS);
        let rows = height.div_ceil(TILE_CELLS);
        let tiles = usize::try_from(u64::from(self.columns) * u64::from(rows)).unwrap_or(0);
        self.seen.resize(tiles, None);
        for (index, seen) in (0_u32..).zip(&mut self.seen) {
            if sight.is_visible(middle_of(index, self.columns)) {
                *seen = Some(sight.view.tick.0);
            }
        }
    }

    /// Counts the tile of `place` and those around it as seen at `tick`: ground that cannot be
    /// reached or seen is seldom one tile alone.
    pub fn give_up(&mut self, place: SimVec2, tick: u32) {
        let (x, y) = cell_of(place);
        let (column, row) = (x / TILE_CELLS, y / TILE_CELLS);
        for row in row.saturating_sub(1)..=row + 1 {
            for column in column.saturating_sub(1)..=column + 1 {
                let index = self.index_of(column, row);
                if let Some(seen) = index.and_then(|index| self.seen.get_mut(index)) {
                    *seen = Some(tick);
                }
            }
        }
    }

    /// Whether some start location of another player was never looked at.
    pub fn has_unseen_start(&self) -> bool {
        self.starts.iter().any(|start| self.is_unseen(*start))
    }

    fn is_unseen(&self, place: SimVec2) -> bool {
        self.tile_of(place)
            .and_then(|index| self.seen.get(index))
            .is_some_and(Option::is_none)
    }

    /// The next place to look, for a search party at `from`: one that `can_go` accepts and that
    /// lies away from those other parties have `taken`.
    pub fn next(
        &self,
        sight: Sight<'_>,
        from: SimVec2,
        taken: &[SimVec2],
        can_go: impl Fn(SimVec2) -> bool,
    ) -> Option<SimVec2> {
        let is_open = |place: &SimVec2| {
            taken.iter().all(|other| other.distance(*place) > APART) && can_go(*place)
        };
        let unseen = |place: &SimVec2| self.is_unseen(*place) && is_open(place);
        let from_enemy = |place: SimVec2| {
            self.nearest_start(place)
                .map_or_else(|| place.distance_sq(from), |start| place.distance_sq(start))
        };
        let nearest = |places: &mut dyn Iterator<Item = SimVec2>| {
            places.min_by_key(|place| (from_enemy(*place), sight.frame.rank(*place)))
        };
        nearest(&mut self.starts.iter().copied().filter(unseen))
            .or_else(|| nearest(&mut sight.nodes().map(|(_, _, place)| place).filter(unseen)))
            .or_else(|| {
                (0_u32..)
                    .zip(&self.seen)
                    .map(|(index, seen)| (*seen, middle_of(index, self.columns)))
                    .filter(|(_, cell)| sight.is_ground(*cell))
                    .map(|(seen, cell)| (seen, centre(cell)))
                    .filter(|(_, place)| is_open(place))
                    .min_by_key(|(seen, place)| {
                        (*seen, from_enemy(*place), sight.frame.rank(*place))
                    })
                    .map(|(_, place)| place)
            })
    }

    fn tile_of(&self, place: SimVec2) -> Option<usize> {
        let (x, y) = cell_of(place);
        self.index_of(x / TILE_CELLS, y / TILE_CELLS)
    }

    /// The row-major index of a tile, `None` beside the map. One above it has an index past the
    /// end of the list.
    fn index_of(&self, column: u32, row: u32) -> Option<usize> {
        (column < self.columns)
            .then(|| u64::from(row) * u64::from(self.columns) + u64::from(column))
            .and_then(|index| usize::try_from(index).ok())
    }
}

/// The middle cell of tile `index`.
fn middle_of(index: u32, columns: u32) -> (u32, u32) {
    let columns = columns.max(1);
    let middle = |tile: u32| tile * TILE_CELLS + TILE_CELLS / 2;
    (middle(index % columns), middle(index / columns))
}

/// The centre of a cell, world units.
fn centre(cell: (u32, u32)) -> SimVec2 {
    let half = |index: u32| SimScalar::from_num(index) + SimScalar::HALF;
    SimVec2::new(half(cell.0), half(cell.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_given_up_on_counts_as_seen_with_its_neighbours_on_the_map() {
        let mut search = Search {
            columns: 4,
            seen: vec![None; 16],
            starts: Vec::new(),
        };
        search.give_up(SimVec2::from_i32(1, 5), 7);
        let seen: Vec<usize> = (0..16)
            .filter(|&tile| search.seen[tile].is_some())
            .collect();
        assert_eq!(
            seen,
            [0, 1, 4, 5, 8, 9],
            "tile (0, 1) of 4 by 4 and its neighbours"
        );
        search.give_up(SimVec2::from_i32(40, 40), 8);
        assert_eq!(search.seen.iter().flatten().count(), 6, "off the map");
    }

    #[test]
    fn the_nearest_other_start_is_named() {
        let (near, far) = (SimVec2::from_i32(5, 5), SimVec2::from_i32(50, 50));
        let search = Search::new(vec![far, near]);
        assert_eq!(search.nearest_start(SimVec2::from_i32(0, 0)), Some(near));
        assert_eq!(Search::default().nearest_start(near), None);
    }
}
