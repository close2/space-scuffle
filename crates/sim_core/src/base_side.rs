//! Which side of a town hall its resources lie on, and quarter turns onto that side.
//!
//! # Responsibility
//! A map is fair when half a turn takes each base onto the other, so nothing the simulation puts
//! beside a town hall may prefer a compass direction. [`BaseSide::of_resources`] names the side
//! by the base's own resources, and the turns ([`BaseSide::turn`], [`BaseSide::ring`]) carry a
//! placement authored for the south side onto it.
//!
//! # How it fits
//! [`crate::scenario`] starts each ring of starting units on the resources' side, so workers begin
//! beside their minerals. [`crate::larva`] spawns larva on the side opposite to them, where eggs
//! stand in no worker's way.
//!
//! # Invariants
//! - **Equal under half a turn.** Turning the map by half a turn about any point turns the side
//!   by half a turn too, and [`BaseSide::turn`] is exact, so the turned base's placements are the
//!   turned placements bit for bit. The one exception is a base on the map's very centre without
//!   resources, which is its own image.
//! - A side is derived from the map's resource nodes, spent ones included, so it never changes
//!   during a match and needs no state.

use crate::scenario::ring_perimeter;
use sim_map::SimMap;
use sim_types::{SimScalar, SimVec2};

/// How far from a town hall's centre a resource node's centre still belongs to its base, in world
/// units. The shipped bases' own nodes lie within 10, the next base's beyond 15.
const BASE_RESOURCE_RANGE: SimScalar = SimScalar::from_i32(12);

/// A side of a town hall. South is towards lower `y`; the order is counter-clockwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseSide {
    /// Towards lower `y`.
    South,
    /// Towards higher `x`.
    East,
    /// Towards higher `y`.
    North,
    /// Towards lower `x`.
    West,
}

impl BaseSide {
    /// The side of the hall centred at `centre` (world units) on which most of its base's
    /// resource nodes lie: the direction of the sum of their offsets. A base without resources
    /// has them, for this purpose, behind it, away from the map's centre.
    #[must_use]
    pub fn of_resources(map: &SimMap, centre: SimVec2) -> Self {
        let reach = BASE_RESOURCE_RANGE * BASE_RESOURCE_RANGE;
        let offset = map
            .resources()
            .iter()
            .filter(|node| node.pos.distance_sq(centre) <= reach)
            .fold(SimVec2::ZERO, |sum, node| sum + (node.pos - centre));
        if offset != SimVec2::ZERO {
            return Self::towards(offset);
        }
        let half = |cells: u32| SimScalar::from_num(cells) / 2;
        Self::towards(centre - SimVec2::new(half(map.width()), half(map.height())))
    }

    /// The side `direction` points to; a diagonal counts as north or south, no direction as south.
    fn towards(direction: SimVec2) -> Self {
        let SimVec2 { x, y } = direction;
        if y.abs() >= x.abs() {
            if y > SimScalar::ZERO {
                Self::North
            } else {
                Self::South
            }
        } else if x > SimScalar::ZERO {
            Self::East
        } else {
            Self::West
        }
    }

    /// The side across the hall.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::South => Self::North,
            Self::East => Self::West,
            Self::North => Self::South,
            Self::West => Self::East,
        }
    }

    /// Turns `offset`, authored relative to a hall's centre for the south side, onto this side.
    #[must_use]
    pub fn turn(self, offset: SimVec2) -> SimVec2 {
        let SimVec2 { x, y } = offset;
        match self {
            Self::South => offset,
            Self::East => SimVec2::new(-y, x),
            Self::North => SimVec2::new(-x, -y),
            Self::West => SimVec2::new(y, -x),
        }
    }

    /// The offset that [`Self::turn`] turns into `offset`.
    #[must_use]
    pub fn turn_back(self, offset: SimVec2) -> SimVec2 {
        match self {
            Self::South | Self::North => self.turn(offset),
            Self::East | Self::West => self.opposite().turn(offset),
        }
    }

    /// The cells of [`ring_perimeter`], walked counter-clockwise from the first corner of this
    /// side: this side's whole edge first, then the others round the hall.
    pub fn ring(self, x0: i32, x1: i32, y0: i32, y1: i32) -> impl Iterator<Item = (i32, i32)> {
        let (width, height) = (x1.abs_diff(x0) as usize, y1.abs_diff(y0) as usize);
        let first = match self {
            Self::South => 0,
            Self::East => width,
            Self::North => width + height,
            Self::West => 2 * width + height,
        };
        ring_perimeter(x0, x1, y0, y1)
            .cycle()
            .skip(first)
            .take(2 * (width + height))
    }
}

#[cfg(test)]
mod tests {
    use super::{ring_perimeter, BaseSide, SimVec2};

    const SIDES: [BaseSide; 4] = [
        BaseSide::South,
        BaseSide::East,
        BaseSide::North,
        BaseSide::West,
    ];

    /// Half a turn of a ring about its own centre is the ring of the opposite side, and every
    /// side's ring starts with that side's edge and holds each cell once.
    #[test]
    fn a_ring_starts_with_its_side_and_turns_with_the_map() {
        let (x0, x1, y0, y1) = (3, 9, 4, 8);
        let mut cells: Vec<_> = ring_perimeter(x0, x1, y0, y1).collect();
        assert_eq!(
            BaseSide::South.ring(x0, x1, y0, y1).collect::<Vec<_>>(),
            cells
        );
        cells.sort_unstable();
        for side in SIDES {
            let ring: Vec<_> = side.ring(x0, x1, y0, y1).collect();
            let turned: Vec<_> = ring
                .iter()
                .map(|&(x, y)| (x0 + x1 - x, y0 + y1 - y))
                .collect();
            let opposite: Vec<_> = side.opposite().ring(x0, x1, y0, y1).collect();
            assert_eq!(turned, opposite, "{side:?}");
            let on_side = |&(x, y): &(i32, i32)| match side {
                BaseSide::South => y == y0,
                BaseSide::East => x == x1,
                BaseSide::North => y == y1,
                BaseSide::West => x == x0,
            };
            let edge = ring.iter().filter(|cell| on_side(cell)).count();
            assert!(ring[..edge].iter().all(on_side), "{side:?}: {ring:?}");
            let mut sorted = ring;
            sorted.sort_unstable();
            assert_eq!(sorted, cells, "{side:?}");
        }
    }

    /// A turned offset points to its side, and opposite directions name opposite sides, on the
    /// diagonals too.
    #[test]
    fn directions_and_turns_agree_under_half_a_turn() {
        for side in SIDES {
            assert_eq!(BaseSide::towards(side.turn(SimVec2::from_i32(0, -3))), side);
            let offset = SimVec2::from_i32(2, -5);
            assert_eq!(side.turn_back(side.turn(offset)), offset);
            assert_eq!(
                side.opposite().turn(offset),
                SimVec2::ZERO - side.turn(offset)
            );
        }
        for (x, y) in [(1, 1), (1, -1), (2, 1), (1, 2), (-3, 1), (0, 4), (5, 0)] {
            assert_eq!(
                BaseSide::towards(SimVec2::from_i32(-x, -y)),
                BaseSide::towards(SimVec2::from_i32(x, y)).opposite(),
                "({x}, {y})"
            );
        }
    }
}
