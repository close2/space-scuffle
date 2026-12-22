//! The integer cost-to-go field (plan `2026-12-20-cleanroom-movement` §4.1 "Fields", §5.2
//! `wallK`/`wallD`; design CR-§3.1 "Field").
//!
//! # Responsibility
//! [`CostField`] holds, for every lattice point, the cost of the cheapest 8-connected walk to a
//! goal point through points passable for one [`RadiusClass`]: Dijkstra from the goal. A step
//! costs [`STRAIGHT_STEP_COST`] or [`DIAGONAL_STEP_COST`] times the mean of its two endpoints'
//! wall multipliers, `1 + 1.5·k` with `k` falling linearly from 1 at the class's clearance to 0
//! at [`FIELD_WALL_FADE`] beyond it, so routes keep off walls where they can. A diagonal step
//! needs both orthogonal neighbours passable (no corner cutting).
//!
//! [`CostFieldBuilder`] runs the search in slices, each bounded by a number of points
//! **expanded** (plan D-5′ of Amendment 6 (c), CR-§5 hard part 4): the route layer spends a per-tick budget of
//! work, never of time.
//!
//! # Integer forms
//! - Multiplier per point in 1/1024: `1024 + FIELD_WALL_COST_SIXTEENTHS · k₆₄`, with
//!   `k₆₄ = clamp((FADE − (d − c))·64 / FADE, 0, 64)` for wall distance `d` and clearance `c` in
//!   1/64 units (division toward zero of a non-negative value).
//! - Step cost `step · (m_a + m_b) / 2048`, rounded down: 10 to 35.
//!
//! # Invariants
//! - The costs are the unique shortest-walk costs, so they do not depend on the order in which
//!   equal-cost points are expanded; the expansion order itself is fixed (bucket ring, last in
//!   first out), so a sliced build visits the same points in the same slices on every target.
//! - Unreached points (impassable, or in another component) hold `None`.
//! - The cost of a point never exceeds the cost of a passable neighbour plus the step between
//!   them (property-tested), and the goal is the only point of cost 0.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use sim_types::SimScalar;

use super::components::RadiusClass;
use super::lattice::FineLattice;
use super::tiles::TileGrid;
use super::wall_distance::WallDistanceField;
use super::FieldError;

/// Cost of an orthogonal step (a quarter world unit) far from walls.
pub const STRAIGHT_STEP_COST: u32 = 10;

/// Cost of a diagonal step far from walls (√2 · 10, rounded).
pub const DIAGONAL_STEP_COST: u32 = 14;

/// Extra cost at a wall, in sixteenths of the base step: 24/16 = 1.5 (prototype `wallK`;
/// ablation row `noWallCost`).
pub const FIELD_WALL_COST_SIXTEENTHS: u32 = 24;

/// Distance beyond the class's clearance over which the wall cost fades to 0, in 1/64 world
/// units: 64 = one world unit (prototype `wallD`; ablation rows `wallD0_5`, `wallD2`).
pub const FIELD_WALL_FADE: i32 = 64;

/// A multiplier of one, in 1/1024.
pub(super) const MULTIPLIER_ONE: u32 = 1024;

/// Largest multiplier: `1024 + 24 · 64`.
const MULTIPLIER_MAX: u32 = MULTIPLIER_ONE + FIELD_WALL_COST_SIXTEENTHS * 64;

/// Largest step cost: a diagonal between two points at the wall.
const MAX_STEP_COST: u32 = DIAGONAL_STEP_COST * 2 * MULTIPLIER_MAX / (2 * MULTIPLIER_ONE);

// PERFORMANCE RATIONALE:
// Why: Fields are rebuilt for every (belief version, radius class, goal) a unit asks for, on
// lattices of up to a million points, inside a per-tick budget.
// What: Dial's bucket queue: step costs are integers in 10..=35, so a ring of 36 buckets indexed
// by cost modulo 36 holds every pending key, and push and pop are O(1) instead of a binary
// heap's O(log n). Stale entries are skipped on pop.
// Trade-off: A ring sized by the largest step cost, which must grow if the step costs do; a
// binary heap would accept any cost.
/// Buckets in the ring: one more than the largest step cost.
const RING: usize = MAX_STEP_COST as usize + 1;

/// The wall multiplier of point `index` for `class`, in 1/1024 (module documentation).
pub(super) fn multiplier(field: &WallDistanceField, class: RadiusClass, index: u32) -> u32 {
    let excess = i32::from(field.value(index)) - class.clearance();
    let k = ((FIELD_WALL_FADE - excess).clamp(0, FIELD_WALL_FADE) * 64) / FIELD_WALL_FADE;
    MULTIPLIER_ONE + FIELD_WALL_COST_SIXTEENTHS * k.unsigned_abs()
}

/// The cost of the step from `from` to its neighbour `to` for `class` (module documentation,
/// "Integer forms"): the step's base cost times the mean of the two wall multipliers.
pub(super) fn step_cost(
    field: &WallDistanceField,
    class: RadiusClass,
    from: u32,
    to: u32,
    diagonal: bool,
) -> u32 {
    weighted_step(
        multiplier(field, class, from),
        multiplier(field, class, to),
        diagonal,
    )
}

/// The cost of a step between two points of the given wall multipliers ([`step_cost`]).
pub(super) const fn weighted_step(from: u32, to: u32, diagonal: bool) -> u32 {
    let step = if diagonal {
        DIAGONAL_STEP_COST
    } else {
        STRAIGHT_STEP_COST
    };
    step * (from + to) / (2 * MULTIPLIER_ONE)
}

/// Whether the step from `from` to its neighbour `to` is allowed for `class`: `to` passable and,
/// for a diagonal, both orthogonal neighbours passable.
pub(super) fn step_allowed(
    lattice: FineLattice,
    passable: impl Fn(u32) -> bool,
    from: u32,
    to: u32,
    diagonal: bool,
) -> bool {
    if !passable(to) {
        return false;
    }
    if !diagonal {
        return true;
    }
    let ((fx, fy), (tx, ty)) = (lattice.coords(from), lattice.coords(to));
    let side_a = lattice.index(i64::from(tx), i64::from(fy));
    let side_b = lattice.index(i64::from(fx), i64::from(ty));
    side_a.is_some_and(&passable) && side_b.is_some_and(&passable)
}

/// A finished cost-to-go field (module documentation).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CostField {
    lattice: FineLattice,
    class: RadiusClass,
    goal: u32,
    costs: Vec<u32>,
}

impl CostField {
    /// Builds the whole field in one call (no budget).
    ///
    /// # Errors
    /// As [`CostFieldBuilder::new`].
    pub fn build(
        field: &WallDistanceField,
        class: RadiusClass,
        goal: u32,
    ) -> Result<Self, FieldError> {
        let mut builder = CostFieldBuilder::new(field, class, goal)?;
        builder.run(field, u64::MAX)?;
        builder.finish()
    }

    /// The lattice the field covers.
    #[must_use]
    pub const fn lattice(&self) -> FineLattice {
        self.lattice
    }

    /// The radius class the field is for.
    #[must_use]
    pub const fn class(&self) -> RadiusClass {
        self.class
    }

    /// The goal point.
    #[must_use]
    pub const fn goal(&self) -> u32 {
        self.goal
    }

    /// The cost to go from point `index`, or `None` if the goal is unreachable from it.
    #[must_use]
    pub fn cost(&self, index: u32) -> Option<u32> {
        self.costs
            .get(index as usize)
            .copied()
            .filter(|&c| c != u32::MAX)
    }

    /// The cost to go from point `index` in world units: cost / 40 (10 per quarter unit),
    /// rounded toward zero; `None` if unreachable.
    #[must_use]
    pub fn remaining(&self, index: u32) -> Option<SimScalar> {
        let cost = self.cost(index)?;
        Some(SimScalar::from_raw(i64::from(cost) << 32) / 40)
    }

    /// The next point downhill from `index`: the reachable neighbour of lowest cost strictly
    /// below `index`'s, ties by lower index, a diagonal only when both orthogonal neighbours
    /// are reachable. `None` at the goal, at a local minimum, or from an unreached point.
    #[must_use]
    pub fn downhill(&self, index: u32) -> Option<u32> {
        let mut best = self.cost(index)?;
        let mut next = None;
        let reachable = |p: u32| self.cost(p).is_some();
        for (neighbour, diagonal) in self.lattice.neighbours(index) {
            let Some(cost) = self.cost(neighbour) else {
                continue;
            };
            if cost < best && step_allowed(self.lattice, reachable, index, neighbour, diagonal) {
                best = cost;
                next = Some(neighbour);
            }
        }
        next
    }
}

/// Progress of a sliced build ([`CostFieldBuilder::run`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildProgress {
    /// The queue is empty: [`CostFieldBuilder::finish`] returns the field.
    Finished {
        /// Points expanded over the whole build.
        expanded: u64,
    },
    /// The budget ran out with points still queued.
    Pending {
        /// Points expanded over the whole build so far.
        expanded: u64,
    },
}

/// A cost-field build that can be run in slices of points expanded (module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostFieldBuilder {
    lattice: FineLattice,
    class: RadiusClass,
    goal: u32,
    costs: Vec<u32>,
    buckets: Vec<Vec<u32>>,
    current: u32,
    queued: usize,
    expanded: u64,
}

impl CostFieldBuilder {
    /// Starts a build of the field towards `goal` for `class` on `field`.
    ///
    /// # Errors
    /// [`FieldError::PointOffLattice`] for a goal off the lattice and
    /// [`FieldError::GoalBlocked`] for a goal not passable for `class` (the route layer snaps
    /// goals into the unit's component first).
    pub fn new(
        field: &WallDistanceField,
        class: RadiusClass,
        goal: u32,
    ) -> Result<Self, FieldError> {
        let lattice = field.lattice();
        if goal as usize >= lattice.len() {
            return Err(FieldError::PointOffLattice { index: goal });
        }
        if !class.passable(field, goal) {
            return Err(FieldError::GoalBlocked { goal });
        }
        let mut costs = vec![u32::MAX; lattice.len()];
        costs[goal as usize] = 0;
        let mut buckets = vec![Vec::new(); RING];
        buckets[0].push(goal);
        Ok(Self {
            lattice,
            class,
            goal,
            costs,
            buckets,
            current: 0,
            queued: 1,
            expanded: 0,
        })
    }

    /// Expands at most `budget` more points. `field` must be the field the build started on.
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when `field` covers another lattice.
    pub fn run(
        &mut self,
        field: &WallDistanceField,
        budget: u64,
    ) -> Result<BuildProgress, FieldError> {
        if field.lattice() != self.lattice {
            return Err(FieldError::LatticeMismatch);
        }
        let mut spent = 0_u64;
        while self.queued > 0 {
            if spent >= budget {
                return Ok(BuildProgress::Pending {
                    expanded: self.expanded,
                });
            }
            let slot = self.current as usize % RING;
            let Some(point) = self.buckets[slot].pop() else {
                self.current += 1;
                continue;
            };
            self.queued -= 1;
            if self.costs[point as usize] != self.current {
                continue;
            }
            self.expand(field, point);
            spent += 1;
            self.expanded += 1;
        }
        Ok(BuildProgress::Finished {
            expanded: self.expanded,
        })
    }

    /// Relaxes every allowed step out of `point`, whose cost is final.
    fn expand(&mut self, field: &WallDistanceField, point: u32) {
        let class = self.class;
        let passable = |p: u32| class.passable(field, p);
        let here = multiplier(field, class, point);
        for (neighbour, diagonal) in self.lattice.neighbours(point) {
            if !step_allowed(self.lattice, passable, point, neighbour, diagonal) {
                continue;
            }
            let step = if diagonal {
                DIAGONAL_STEP_COST
            } else {
                STRAIGHT_STEP_COST
            };
            let cost = step * (here + multiplier(field, class, neighbour)) / (2 * MULTIPLIER_ONE);
            let total = self.current + cost;
            if total < self.costs[neighbour as usize] {
                self.costs[neighbour as usize] = total;
                self.buckets[total as usize % RING].push(neighbour);
                self.queued += 1;
            }
        }
    }

    /// The finished field.
    ///
    /// # Errors
    /// [`FieldError::BuildUnfinished`] while points are still queued.
    pub fn finish(self) -> Result<CostField, FieldError> {
        if self.queued > 0 {
            return Err(FieldError::BuildUnfinished);
        }
        Ok(CostField {
            lattice: self.lattice,
            class: self.class,
            goal: self.goal,
            costs: self.costs,
        })
    }
}

/// A cost-to-go field restricted to a corridor of tiles, built in slices of points expanded
/// and extendable by more tiles (plan Amendment 2 "What WP-C4 ports", Amendment 6 (b); the
/// prototype's `RField`).
///
/// The search is the cost field's own (same steps, wall cost and corner rule), but only points
/// of the corridor's tiles are entered; a diagonal step also needs both orthogonal points in
/// the corridor. Equal costs settle in point order (a binary heap keyed by cost, then point),
/// so a sliced build expands the same points in the same slices on every target. Once
/// [`Self::is_ready`], [`Self::field`] holds the exact shortest costs **within the corridor**;
/// points outside it are unreached.
#[derive(Debug, Clone)]
pub struct CorridorFieldBuilder {
    field: CostField,
    grid: TileGrid,
    region: Vec<bool>,
    closed: Vec<bool>,
    // PERFORMANCE RATIONALE:
    // Why: An extension re-queues settled points whose costs lie below the search front, which
    // Dial's bucket ring (sized by the largest step) cannot hold.
    // What: A binary heap of (cost, point) pairs, smallest first.
    // Trade-off: O(log n) per push and pop instead of the ring's O(1).
    heap: BinaryHeap<Reverse<(u32, u32)>>,
    expanded: u64,
}

impl CorridorFieldBuilder {
    /// Starts a build towards `goal` for `class`, entering only the points of `tiles` and of
    /// the goal's own tile.
    ///
    /// # Errors
    /// [`FieldError::PointOffLattice`] for a goal off the lattice and
    /// [`FieldError::GoalBlocked`] for a goal not passable for `class`.
    pub fn new(
        walls: &WallDistanceField,
        class: RadiusClass,
        goal: u32,
        tiles: &[u32],
    ) -> Result<Self, FieldError> {
        let lattice = walls.lattice();
        if goal as usize >= lattice.len() {
            return Err(FieldError::PointOffLattice { index: goal });
        }
        if !class.passable(walls, goal) {
            return Err(FieldError::GoalBlocked { goal });
        }
        let grid = TileGrid::new(lattice);
        let mut region = vec![false; grid.len()];
        region[grid.tile_of(goal) as usize] = true;
        for &tile in tiles {
            if let Some(slot) = region.get_mut(tile as usize) {
                *slot = true;
            }
        }
        let mut costs = vec![u32::MAX; lattice.len()];
        costs[goal as usize] = 0;
        let mut heap = BinaryHeap::new();
        heap.push(Reverse((0, goal)));
        Ok(Self {
            field: CostField {
                lattice,
                class,
                goal,
                costs,
            },
            grid,
            region,
            closed: vec![false; lattice.len()],
            heap,
            expanded: 0,
        })
    }

    /// Whether the queue is empty: every corridor point the goal reaches has its final cost.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.heap.is_empty()
    }

    /// The field as built so far: final costs for the whole corridor once [`Self::is_ready`],
    /// partial (some costs too high, some points unreached) before.
    #[must_use]
    pub const fn field(&self) -> &CostField {
        &self.field
    }

    /// Points expanded over the whole build, extensions included.
    #[must_use]
    pub const fn expanded(&self) -> u64 {
        self.expanded
    }

    /// Whether tile `tile` belongs to the corridor.
    #[must_use]
    pub fn contains_tile(&self, tile: u32) -> bool {
        self.region.get(tile as usize).copied().unwrap_or(false)
    }

    /// Number of corridor tiles.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.region.iter().filter(|&&t| t).count()
    }

    /// Expands at most `budget` more points; returns how many it expanded. `walls` must be the
    /// field the build started on.
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when `walls` covers another lattice.
    pub fn run(&mut self, walls: &WallDistanceField, budget: u64) -> Result<u64, FieldError> {
        if walls.lattice() != self.field.lattice {
            return Err(FieldError::LatticeMismatch);
        }
        let mut spent = 0_u64;
        while spent < budget {
            let Some(Reverse((cost, point))) = self.heap.pop() else {
                break;
            };
            if cost > self.field.costs[point as usize] {
                continue;
            }
            self.expand(walls, point, cost);
            spent += 1;
        }
        self.expanded += spent;
        Ok(spent)
    }

    fn allowed(&self, walls: &WallDistanceField, point: u32) -> bool {
        self.region[self.grid.tile_of(point) as usize] && self.field.class.passable(walls, point)
    }

    fn expand(&mut self, walls: &WallDistanceField, point: u32, cost: u32) {
        self.closed[point as usize] = true;
        let lattice = self.field.lattice;
        let class = self.field.class;
        for (neighbour, diagonal) in lattice.neighbours(point) {
            if !step_allowed(
                lattice,
                |p| self.allowed(walls, p),
                point,
                neighbour,
                diagonal,
            ) {
                continue;
            }
            let total = cost + step_cost(walls, class, point, neighbour, diagonal);
            if total < self.field.costs[neighbour as usize] {
                self.field.costs[neighbour as usize] = total;
                self.heap.push(Reverse((total, neighbour)));
            }
        }
    }

    /// Adds `tiles` to the corridor and re-queues every settled point beside them, so the next
    /// [`Self::run`] carries the costs into the new tiles. Returns the points re-queued.
    pub fn extend(&mut self, tiles: &[u32]) -> u32 {
        let lattice = self.field.lattice;
        let mut requeued = 0;
        let mut added = Vec::new();
        for &tile in tiles {
            if let Some(slot) = self.region.get_mut(tile as usize) {
                if !*slot {
                    *slot = true;
                    added.push(tile);
                }
            }
        }
        for tile in added {
            let b = self.grid.bounds(tile);
            let (x0, y0) = (i64::from(b.x0) - 1, i64::from(b.y0) - 1);
            let (x1, y1) = (i64::from(b.x0 + b.width), i64::from(b.y0 + b.height));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let ring = x == x0 || x == x1 || y == y0 || y == y1;
                    let Some(point) = lattice.index(x, y).filter(|_| ring) else {
                        continue;
                    };
                    if self.closed[point as usize] {
                        self.closed[point as usize] = false;
                        self.heap
                            .push(Reverse((self.field.costs[point as usize], point)));
                        requeued += 1;
                    }
                }
            }
        }
        requeued
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::lattice::WallMask;

    fn open_field(w: u32, h: u32) -> Result<WallDistanceField, FieldError> {
        Ok(WallDistanceField::build(&WallMask::open(
            FineLattice::with_points(w, h)?,
        )))
    }

    fn zero() -> RadiusClass {
        RadiusClass::from_terrain_radius(SimScalar::ZERO).unwrap_or(RadiusClass::ZERO)
    }

    #[test]
    fn the_ring_holds_every_step_cost() {
        assert_eq!(MAX_STEP_COST, 35);
        assert_eq!(RING, 36);
    }

    #[test]
    fn far_from_walls_steps_cost_ten_and_fourteen() -> Result<(), FieldError> {
        let field = open_field(7, 7)?;
        let costs = CostField::build(&field, zero(), 3 * 7 + 3)?;
        assert_eq!(costs.cost(3 * 7 + 3), Some(0));
        assert_eq!(costs.cost(3 * 7 + 4), Some(10));
        assert_eq!(costs.cost(4 * 7 + 4), Some(14));
        assert_eq!(costs.cost(3 * 7 + 6), Some(30));
        assert_eq!(costs.cost(6 * 7 + 6), Some(42));
        assert_eq!(costs.cost(6 * 7 + 5), Some(38));
        assert_eq!(
            costs.remaining(3 * 7 + 4),
            Some(SimScalar::from_raw(1 << 30))
        );
        Ok(())
    }

    #[test]
    fn the_wall_term_is_one_and_a_half_at_the_wall_and_zero_past_the_fade() -> Result<(), FieldError>
    {
        let lattice = FineLattice::with_points(12, 3)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..3 {
            mask.set(y * 12);
        }
        let field = WallDistanceField::build(&mask);
        // Point x has 16·x units of clearance: k = (64 − 16x)·64/64.
        assert_eq!(multiplier(&field, zero(), 12), MULTIPLIER_MAX);
        assert_eq!(multiplier(&field, zero(), 12 + 1), 1024 + 24 * 48);
        assert_eq!(multiplier(&field, zero(), 12 + 4), MULTIPLIER_ONE);
        assert_eq!(multiplier(&field, zero(), 12 + 9), MULTIPLIER_ONE);
        Ok(())
    }

    #[test]
    fn errors_for_blocked_or_off_lattice_goals() -> Result<(), FieldError> {
        let lattice = FineLattice::with_points(3, 3)?;
        let mut mask = WallMask::open(lattice);
        mask.set(4);
        let field = WallDistanceField::build(&mask);
        assert_eq!(
            CostField::build(&field, zero(), 4),
            Err(FieldError::GoalBlocked { goal: 4 })
        );
        assert_eq!(
            CostField::build(&field, zero(), 9),
            Err(FieldError::PointOffLattice { index: 9 })
        );
        Ok(())
    }

    #[test]
    fn no_corner_cutting_between_two_walls() -> Result<(), FieldError> {
        // Walls at (1, 0) and (0, 1): the diagonal from (0, 0) to (1, 1) is refused, and (0, 0)
        // is cut off entirely.
        let lattice = FineLattice::with_points(4, 4)?;
        let mut mask = WallMask::open(lattice);
        mask.set(1);
        mask.set(4);
        let field = WallDistanceField::build(&mask);
        let costs = CostField::build(&field, zero(), 15)?;
        assert_eq!(costs.cost(0), None);
        assert!(costs.cost(5).is_some());
        Ok(())
    }

    #[test]
    fn sliced_builds_equal_the_unsliced_build_and_finish_checks() -> Result<(), FieldError> {
        let field = open_field(9, 9)?;
        let whole = CostField::build(&field, zero(), 40)?;
        for budget in [1_u64, 2, 7, 80] {
            let mut builder = CostFieldBuilder::new(&field, zero(), 40)?;
            assert_eq!(builder.clone().finish(), Err(FieldError::BuildUnfinished));
            let mut slices = 0;
            let expanded = loop {
                match builder.run(&field, budget)? {
                    BuildProgress::Pending { .. } => slices += 1,
                    BuildProgress::Finished { expanded } => break expanded,
                }
            };
            assert_eq!(builder.finish()?, whole, "budget {budget}");
            assert_eq!(expanded, 81, "every point is expanded exactly once");
            assert!(
                slices >= 81 / budget.min(81) - 1,
                "budget {budget}: {slices} slices"
            );
        }
        let other = open_field(5, 5)?;
        let mut builder = CostFieldBuilder::new(&field, zero(), 40)?;
        assert_eq!(builder.run(&other, 1), Err(FieldError::LatticeMismatch));
        Ok(())
    }

    #[test]
    fn downhill_prefers_the_lowest_cost_then_the_lowest_index() -> Result<(), FieldError> {
        let field = open_field(5, 5)?;
        let costs = CostField::build(&field, zero(), 12)?;
        // From the corner (0, 0) the diagonal (1, 1) is the cheapest.
        assert_eq!(costs.downhill(0), Some(6));
        assert_eq!(costs.downhill(12), None);
        // From (2, 0): (1, 1) and (3, 1) cost 14, (2, 1) costs 10.
        assert_eq!(costs.downhill(2), Some(7));
        Ok(())
    }

    fn walled_room() -> Result<WallDistanceField, FieldError> {
        let mut mask = WallMask::open(FineLattice::with_points(40, 40)?);
        for y in 0..30 {
            mask.set(y * 40 + 18);
        }
        Ok(WallDistanceField::build(&mask))
    }

    #[test]
    fn a_corridor_of_every_tile_equals_the_whole_field_in_any_slices() -> Result<(), FieldError> {
        let walls = walled_room()?;
        let goal = 5 * 40 + 30;
        let whole = CostField::build(&walls, zero(), goal)?;
        let all: Vec<u32> = (0..9).collect();
        for budget in [1_u64, 17, 256, u64::MAX] {
            let mut corridor = CorridorFieldBuilder::new(&walls, zero(), goal, &all)?;
            let mut slices = 0_u32;
            while !corridor.is_ready() {
                assert!(corridor.run(&walls, budget)? <= budget);
                slices += 1;
            }
            assert_eq!(corridor.field().costs, whole.costs, "budget {budget}");
            assert_eq!(
                corridor.expanded(),
                corridor.run(&walls, 0)? + corridor.expanded()
            );
            assert!(slices >= 1);
        }
        Ok(())
    }

    #[test]
    fn an_extended_corridor_equals_one_built_with_the_tiles_at_once() -> Result<(), FieldError> {
        let walls = walled_room()?;
        let goal = 5 * 40 + 30;
        let mut grown = CorridorFieldBuilder::new(&walls, zero(), goal, &[1, 2])?;
        grown.run(&walls, u64::MAX)?;
        assert_eq!(
            grown.field().cost(5 * 40 + 2),
            None,
            "tile 0 is outside the corridor"
        );
        assert!(!grown.contains_tile(0));
        assert!(grown.extend(&[0, 3, 4, 5]) > 0);
        assert!(!grown.is_ready());
        grown.run(&walls, u64::MAX)?;
        let mut once = CorridorFieldBuilder::new(&walls, zero(), goal, &[0, 1, 2, 3, 4, 5])?;
        once.run(&walls, u64::MAX)?;
        assert_eq!(grown.field().costs, once.field().costs);
        assert_eq!(grown.tile_count(), 6);
        assert_eq!(
            grown.extend(&[0]),
            0,
            "a tile already in the corridor adds nothing"
        );
        assert_eq!(
            CorridorFieldBuilder::new(&walls, zero(), 18, &[]).map(|c| c.tile_count()),
            Err(FieldError::GoalBlocked { goal: 18 })
        );
        Ok(())
    }
}
