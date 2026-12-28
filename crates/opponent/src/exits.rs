//! Which sites would wall a producer's units in.
//!
//! # Responsibility
//! [`Yard`] is the level ground round a base with the player's structures on it. It names the places
//! beside a producer where a unit would come out and find no way to the open ground.
//!
//! # How it fits
//! `building` leaves one free cell between structures, which the widest units do not pass. Before it
//! takes a site, it asks here whether the structure would shut such a unit in.
//!
//! # Invariants
//! - The open ground is the largest piece the unit can move about on, so a base in a corner of the
//!   map needs no other mark of what is outside.

use std::collections::BTreeSet;

/// A cell, or the minimum corner of a square of cells.
type Cell = (u32, u32);

/// A producer's ground and the side, in cells, of the square its widest unit needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Producer {
    pub corner: Cell,
    /// Its footprint, cells.
    pub size: (u32, u32),
    pub unit_side: u32,
}

/// The free cells round a base.
#[derive(Debug, Clone, Default)]
pub(crate) struct Yard {
    pub free: BTreeSet<Cell>,
}

impl Yard {
    /// The places beside `producers`, as minimum corners of a unit's square with its side, from
    /// which that unit cannot reach the open ground.
    pub fn traps(&self, producers: &[Producer]) -> BTreeSet<(u32, Cell)> {
        let sides: BTreeSet<u32> = producers
            .iter()
            .map(|producer| producer.unit_side)
            .collect();
        let mut traps = BTreeSet::new();
        for side in sides {
            let mut pieces = pieces(self.standings(side));
            let largest = (0..pieces.len()).max_by_key(|&index| pieces[index].len());
            if let Some(largest) = largest {
                pieces.swap_remove(largest);
            }
            let beside = |&corner: &Cell| {
                producers
                    .iter()
                    .any(|producer| producer.unit_side == side && touches(producer, corner))
            };
            let shut = pieces.into_iter().flatten().filter(beside);
            traps.extend(shut.map(|corner| (side, corner)));
        }
        traps
    }

    /// Where a square of `side` cells fits.
    fn standings(&self, side: u32) -> BTreeSet<Cell> {
        let fits = |&(x, y): &Cell| {
            (y..y + side).all(|y| (x..x + side).all(|x| self.free.contains(&(x, y))))
        };
        self.free.iter().copied().filter(fits).collect()
    }
}

/// Whether a unit's square at `corner` lies against `producer`, across a corner included.
fn touches(producer: &Producer, corner: Cell) -> bool {
    let side = producer.unit_side;
    let near = |a: u32, b: u32, length: u32| a <= b + length && b <= a + side;
    near(corner.0, producer.corner.0, producer.size.0)
        && near(corner.1, producer.corner.1, producer.size.1)
}

/// Splits `cells` into the pieces that hang together along edges, in map order.
fn pieces(mut cells: BTreeSet<Cell>) -> Vec<BTreeSet<Cell>> {
    let mut pieces = Vec::new();
    while let Some(first) = cells.pop_first() {
        let mut piece = BTreeSet::from([first]);
        let mut open = vec![first];
        while let Some((x, y)) = open.pop() {
            let beside = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            for next in beside {
                if cells.remove(&next) {
                    piece.insert(next);
                    open.push(next);
                }
            }
        }
        pieces.push(piece);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The free cells of a drawing: `#` is a structure, `P` the producer.
    fn yard(rows: &[&str]) -> Yard {
        let cells = (0..).zip(rows).flat_map(|(y, row)| {
            (0..)
                .zip(row.chars())
                .filter(|(_, mark)| *mark == '.')
                .map(move |(x, _)| (x, y))
        });
        Yard {
            free: cells.collect(),
        }
    }

    fn producer(unit_side: u32) -> Producer {
        Producer {
            corner: (0, 0),
            size: (2, 2),
            unit_side,
        }
    }

    #[test]
    fn a_gap_of_one_cell_shuts_in_a_wide_unit_and_no_narrow_one() {
        let yard = yard(&["PP..#....", "PP.......", "####.....", "........."]);
        assert_eq!(yard.traps(&[producer(1)]), BTreeSet::new());
        assert_eq!(yard.traps(&[producer(2)]), BTreeSet::from([(2, (2, 0))]));
    }

    #[test]
    fn a_gap_of_two_cells_lets_the_wide_unit_out() {
        let yard = yard(&["PP.......", "PP.......", "####.....", "........."]);
        assert_eq!(yard.traps(&[producer(2)]), BTreeSet::new());
    }

    #[test]
    fn a_pocket_away_from_the_producer_is_no_trap() {
        let yard = yard(&["PP.....#..", "PP.....#..", "........##", ".........."]);
        assert_eq!(yard.traps(&[producer(2)]), BTreeSet::new());
    }
}
