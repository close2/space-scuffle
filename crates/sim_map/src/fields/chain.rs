//! The downhill chain with on-the-fly string pulling (plan `2026-12-20-cleanroom-movement`
//! WP-C3, §5.2 `chain`; design CR-§3.1 route rule 3).
//!
//! # Responsibility
//! When the straight segment to the goal is not clear, the route walks the cost field downhill
//! from the unit's point for a bounded number of points and aims at the farthest point of that
//! chain it can still reach in a straight line with its clearance ([`downhill_aim`]). Checking
//! visibility along the walk pulls the string without ever building a path.
//!
//! # Invariants
//! - At most `max_cells` downhill steps ([`CHAIN_CELLS`] by default) and one sphere trace on the
//!   first two points and on every second point after, as in the prototype.
//! - The walk stops at the first point that is not visible once one has been: the aim is the
//!   last visible point of the first visible run.
//! - Deterministic: each step takes [`CostField::downhill`] (lowest cost, ties by lower index).

use sim_types::SimVec2;

use super::cost_field::CostField;
use super::trace::{sphere_trace, Trace};
use super::wall_distance::WallDistanceField;

/// Points walked down the field per query (prototype `chain` 28; ablation rows `chain14`,
/// `chain56`).
// PERFORMANCE RATIONALE:
// Why: Every unit that cannot go straight walks the chain each time it re-routes, and every
// second point costs a sphere trace.
// What: The walk is capped at 28 points (7 world units on the quarter lattice), which covers
// the next corner of any corridor the prototype measured.
// Trade-off: Behind a long concave wall the aim is at most 7 units ahead, so a unit turns at
// the next re-route rather than aiming at a far corner at once.
pub const CHAIN_CELLS: u32 = 28;

/// Where the chain says to aim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChainAim {
    /// The aimed lattice point.
    pub point: u32,
    /// Its world position.
    pub aim: SimVec2,
    /// Whether the aimed point was seen with clearance; `false` means no chain point was, and
    /// the aim is the start point.
    pub visible: bool,
    /// Downhill steps taken.
    pub walked: u32,
}

/// Walks `costs` downhill from point `start` for at most `max_cells` steps and returns the
/// farthest point of the first visible run, seen from world position `from` by a disc of
/// `clearance` (1/64 world units) on `walls` (module invariants). A chain point that lacks the
/// clearance beside a crest is traced to, and aimed at, its crest midpoint
/// ([`WallDistanceField::passage_position`]).
#[must_use]
pub fn downhill_aim(
    costs: &CostField,
    walls: &WallDistanceField,
    start: u32,
    from: SimVec2,
    clearance: i32,
    max_cells: u32,
) -> ChainAim {
    let mut point = start;
    let mut aim = ChainAim {
        point: start,
        aim: walls.passage_position(start, clearance),
        visible: false,
        walked: 0,
    };
    for step in 0..max_cells {
        let Some(next) = costs.downhill(point) else {
            break;
        };
        point = next;
        aim.walked = step + 1;
        if step % 2 == 1 || step < 2 {
            let target = walls.passage_position(point, clearance);
            if sphere_trace(walls, from, target, clearance) == Trace::Clear {
                aim.point = point;
                aim.aim = target;
                aim.visible = true;
            } else if aim.visible {
                break;
            }
        }
    }
    aim
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::components::RadiusClass;
    use crate::fields::lattice::{FineLattice, WallMask};
    use crate::fields::FieldError;
    use sim_types::SimScalar;

    #[test]
    fn the_aim_is_the_last_visible_chain_point_before_a_corner() -> Result<(), FieldError> {
        // A 6x6-unit room with a wall from the south edge to y = 4 at x = 3: from (1, 1) to the
        // goal at (5, 1) the chain climbs round the wall's end, and the aim is the farthest
        // chain point still visible from the start.
        let lattice = FineLattice::with_points(25, 25)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..=16 {
            mask.set(y * 25 + 12);
        }
        let walls = WallDistanceField::build(&mask);
        let class = RadiusClass::from_terrain_radius(SimScalar::from_raw(1 << 30))?;
        let goal = lattice.nearest_point(SimVec2::from_i32(5, 1));
        let costs = CostField::build(&walls, class, goal)?;
        let start = lattice.nearest_point(SimVec2::from_i32(1, 1));
        let from = lattice.position(start);
        let aim = downhill_aim(&costs, &walls, start, from, 16, CHAIN_CELLS);
        assert!(aim.visible);
        assert!(aim.walked > 2);
        let (ax, ay) = lattice.coords(aim.point);
        // The string is pulled round the wall's end (y = 16 points): the aim is level with it or
        // beyond, never a point low on the near side.
        assert!(ay >= 16 && ax <= 16, "aim ({ax}, {ay}) rounds the wall end");
        // The aim is visible, and the walk never aims through the wall.
        assert_eq!(sphere_trace(&walls, from, aim.aim, 16), Trace::Clear);
        // No steps: the aim is the start.
        let none = downhill_aim(&costs, &walls, start, from, 16, 0);
        assert_eq!((none.point, none.visible, none.walked), (start, false, 0));
        // At the goal there is nowhere downhill.
        let at_goal = downhill_aim(&costs, &walls, goal, lattice.position(goal), 16, 28);
        assert_eq!((at_goal.point, at_goal.walked), (goal, 0));
        Ok(())
    }
}
