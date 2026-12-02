//! A creep source's growth order (plan `2026-12-02-creep` D-4).
//!
//! # Responsibility
//! Computes, once per activation, the row-major cells a source supports in the order it claims
//! them: first its seed mask's eligible cells (sorted by squared distance from the anchor cell,
//! then row-major index), then, for a growing source, a Dijkstra search from them over the
//! eligible cells of its grown mask, 8-connected, 10 per straight step and 14 per diagonal,
//! ties by row-major index.
//!
//! A source present when the match starts seeds the search with its birth mask, as a source
//! that completes does, and claims its start mask's cells at once: the order is stably
//! partitioned so that the start cells the search reached lead it. Start creep therefore keeps
//! to the cliff rule below exactly as grown creep does, and recedes farthest first.
//!
//! A cell is eligible when it is ground-pathable or under a structure, and no resource node
//! stands on it. A step keeps to one cliff level: the two cells' cliff spans
//! ([`sim_map::CliffSpan`]) must overlap, so creep changes level only over a ramp. A diagonal
//! step also needs both cells beside it eligible, so creep does not slip between two blocked
//! corners.
//!
//! # How it fits
//! [`super::CreepWorld::activate`] calls [`growth_order`] with buffers it keeps; the result
//! is the source's `order`, its claimed prefix the seed count.
//!
//! # Invariants
//! - Each cell appears at most once, every cell lies on the map and in the grown mask.
//! - The search reads the map only; the same map, anchor and masks give the same order on
//!   every platform (integer costs, a total order on the heap).

use super::CreepError;
use crate::catalog::CreepMask;
use sim_map::{CellFlags, CliffSpan, MapCell, SimMap};
use sim_types::CreepSourceId;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Cost of a straight step.
const STRAIGHT: u32 = 10;
/// Cost of a diagonal step (10 × √2, rounded).
const DIAGONAL: u32 = 14;

/// The eight neighbour offsets with their step costs.
const NEIGHBOURS: [(i32, i32, u32); 8] = [
    (1, 0, STRAIGHT),
    (-1, 0, STRAIGHT),
    (0, 1, STRAIGHT),
    (0, -1, STRAIGHT),
    (1, 1, DIAGONAL),
    (1, -1, DIAGONAL),
    (-1, 1, DIAGONAL),
    (-1, -1, DIAGONAL),
];

// PERFORMANCE RATIONALE:
// Why: A source's order is computed whenever a structure starts, completes or spawns; fresh
//      vectors and a fresh heap per search would allocate in the tick.
// What: The search's distance, mask and visited grids (over the grown mask's bounding box) and
//       its heap live here and are cleared, not dropped, between searches.
// Trade-off: A few kilobytes held per world after its first creep source.
/// Buffers the search reuses.
#[derive(Debug, Clone, Default)]
pub(super) struct OrderScratch {
    /// Best known cost per local cell; `u32::MAX` when unreached.
    dist: Vec<u32>,
    /// Whether each local cell lies in the grown mask.
    in_mask: Vec<bool>,
    /// Whether each local cell is already in the order.
    done: Vec<bool>,
    /// Frontier: cost, then row-major cell index, smallest first.
    heap: BinaryHeap<Reverse<(u32, u32)>>,
    /// Initial cells: squared distance from the anchor, then row-major cell index.
    seeds: Vec<(i32, u32)>,
    /// Cells moved behind the claimed ones by [`lead_with`].
    rest: Vec<u32>,
}

/// What one search is asked for.
#[derive(Clone, Copy)]
pub(super) struct OrderRequest<'a> {
    /// The anchor grid cell the masks are offset from.
    pub(super) anchor: (u32, u32),
    /// The rule, named in errors.
    pub(super) rule: CreepSourceId,
    /// The mask the search starts from; `None` for a source with no cells at this stage.
    pub(super) seeds: Option<&'a CreepMask>,
    /// The mask whose reached cells are claimed at once and lead the order (a start mask);
    /// `None` to claim the seeds.
    pub(super) claimed: Option<&'a CreepMask>,
    /// The mask growth fills, at most.
    pub(super) grown: &'a CreepMask,
    /// Whether to continue past the initial cells (a growing source) or stop there (a source
    /// under construction).
    pub(super) grow: bool,
}

/// The bounding box of the grown mask, in offsets from the anchor.
#[derive(Clone, Copy)]
struct Frame {
    anchor: (i64, i64),
    min: (i64, i64),
    size: (i64, i64),
    map: (i64, i64),
}

impl Frame {
    fn of(grown: &CreepMask, anchor: (u32, u32), map: &SimMap) -> Self {
        let (mut min, mut max) = ((0_i64, 0_i64), (0_i64, 0_i64));
        for (index, &(dx, dy)) in grown.cells().iter().enumerate() {
            let (dx, dy) = (i64::from(dx), i64::from(dy));
            if index == 0 {
                (min, max) = ((dx, dy), (dx, dy));
            }
            min = (min.0.min(dx), min.1.min(dy));
            max = (max.0.max(dx), max.1.max(dy));
        }
        Self {
            anchor: (i64::from(anchor.0), i64::from(anchor.1)),
            min,
            size: (max.0 - min.0 + 1, max.1 - min.1 + 1),
            map: (i64::from(map.width()), i64::from(map.height())),
        }
    }

    fn cells(self) -> usize {
        usize::try_from(self.size.0 * self.size.1).unwrap_or(0)
    }

    /// The local index of the cell `(dx, dy)` from the anchor, if inside the box.
    fn local(self, dx: i64, dy: i64) -> Option<usize> {
        let (lx, ly) = (dx - self.min.0, dy - self.min.1);
        if lx < 0 || ly < 0 || lx >= self.size.0 || ly >= self.size.1 {
            return None;
        }
        usize::try_from(ly * self.size.0 + lx).ok()
    }

    /// The map's row-major index of grid cell `(x, y)`, if on the map.
    fn global(self, x: i64, y: i64) -> Option<u32> {
        if x < 0 || y < 0 || x >= self.map.0 || y >= self.map.1 {
            return None;
        }
        u32::try_from(y * self.map.0 + x).ok()
    }

    /// Grid cell `(x, y)` of row-major index `index`.
    fn cell(self, index: u32) -> (i64, i64) {
        let index = i64::from(index);
        (index % self.map.0, index / self.map.0)
    }
}

/// Whether creep may lie on `cell`.
fn eligible(cell: &MapCell) -> bool {
    let open = cell.flags.contains(CellFlags::GROUND_PATHABLE)
        || cell.flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE);
    open && !cell.flags.contains(CellFlags::OCCUPIED_BY_RESOURCE)
        && cell.occupying_resource.is_none()
}

/// The cliff levels `cell` belongs to: its level, and the level above on a ramp.
fn span(cell: &MapCell) -> CliffSpan {
    let low = cell.cliff_level;
    if cell.ramp.is_some() {
        CliffSpan {
            low,
            high: sim_map::CliffLevel(low.0.saturating_add(1).min(sim_map::CliffLevel::MAX.0)),
        }
    } else {
        CliffSpan::single(low)
    }
}

/// Writes `request`'s growth order into `out` (cleared first) and returns the number of cells
/// claimed at once, which lead it: the seeds, or the reached cells of `request.claimed`.
///
/// # Errors
/// [`CreepError::MaskOutsideGrown`] when an initial cell lies outside the grown mask.
pub(super) fn growth_order(
    map: &SimMap,
    request: OrderRequest<'_>,
    scratch: &mut OrderScratch,
    out: &mut Vec<u32>,
) -> Result<usize, CreepError> {
    out.clear();
    let frame = Frame::of(request.grown, request.anchor, map);
    prepare(scratch, frame, request.grown);
    collect_seeds(map, &request, frame, scratch)?;
    for &(_, cell) in &scratch.seeds {
        out.push(cell);
    }
    let seeds = out.len();
    if !request.grow {
        return Ok(seeds);
    }
    for index in 0..seeds {
        if let Some(&cell) = out.get(index) {
            relax(map, frame, scratch, cell, 0);
        }
    }
    while let Some(Reverse((cost, cell))) = scratch.heap.pop() {
        let (x, y) = frame.cell(cell);
        let Some(local) = frame.local(x - frame.anchor.0, y - frame.anchor.1) else {
            continue;
        };
        let stale = scratch.dist.get(local).is_none_or(|&best| cost > best);
        if stale || scratch.done.get(local).copied().unwrap_or(true) {
            continue;
        }
        if let Some(done) = scratch.done.get_mut(local) {
            *done = true;
        }
        out.push(cell);
        relax(map, frame, scratch, cell, cost);
    }
    Ok(match request.claimed {
        Some(mask) => lead_with(mask, frame, scratch, out),
        None => seeds,
    })
}

/// Stably moves the cells of `out` inside `mask` to its front and returns their number.
fn lead_with(
    mask: &CreepMask,
    frame: Frame,
    scratch: &mut OrderScratch,
    out: &mut Vec<u32>,
) -> usize {
    scratch.rest.clear();
    let rest = &mut scratch.rest;
    out.retain(|&cell| {
        let (x, y) = frame.cell(cell);
        let inside = mask.covers(x - frame.anchor.0, y - frame.anchor.1);
        if !inside {
            rest.push(cell);
        }
        inside
    });
    let lead = out.len();
    out.extend_from_slice(rest);
    lead
}

/// Sizes and clears the grids for `frame` and marks the grown mask's cells.
fn prepare(scratch: &mut OrderScratch, frame: Frame, grown: &CreepMask) {
    let cells = frame.cells();
    scratch.dist.clear();
    scratch.dist.resize(cells, u32::MAX);
    scratch.in_mask.clear();
    scratch.in_mask.resize(cells, false);
    scratch.done.clear();
    scratch.done.resize(cells, false);
    scratch.heap.clear();
    scratch.seeds.clear();
    for &(dx, dy) in grown.cells() {
        if let Some(slot) = frame
            .local(i64::from(dx), i64::from(dy))
            .and_then(|local| scratch.in_mask.get_mut(local))
        {
            *slot = true;
        }
    }
}

/// Gathers the initial mask's eligible cells into `scratch.seeds`, sorted, and marks them done
/// at cost 0.
fn collect_seeds(
    map: &SimMap,
    request: &OrderRequest<'_>,
    frame: Frame,
    scratch: &mut OrderScratch,
) -> Result<(), CreepError> {
    let Some(mask) = request.seeds else {
        return Ok(());
    };
    for &(dx, dy) in mask.cells() {
        let outside = CreepError::MaskOutsideGrown {
            rule: request.rule,
            dx,
            dy,
        };
        let (wx, wy) = (i64::from(dx), i64::from(dy));
        let local = frame.local(wx, wy).ok_or_else(|| outside.clone())?;
        if !scratch.in_mask.get(local).copied().unwrap_or(false) {
            return Err(outside);
        }
        let Some(cell) = frame.global(frame.anchor.0 + wx, frame.anchor.1 + wy) else {
            continue;
        };
        if map.cells().get(cell as usize).is_some_and(eligible) {
            let distance = i32::from(dx) * i32::from(dx) + i32::from(dy) * i32::from(dy);
            scratch.seeds.push((distance, cell));
            if let Some(slot) = scratch.dist.get_mut(local) {
                *slot = 0;
            }
            if let Some(slot) = scratch.done.get_mut(local) {
                *slot = true;
            }
        }
    }
    scratch.seeds.sort_unstable();
    Ok(())
}

/// Offers each neighbour of `cell` (reached at `cost`) to the frontier.
fn relax(map: &SimMap, frame: Frame, scratch: &mut OrderScratch, cell: u32, cost: u32) {
    let cells = map.cells();
    let (x, y) = frame.cell(cell);
    let Some(from) = cells.get(cell as usize) else {
        return;
    };
    let open = |cx: i64, cy: i64| {
        frame
            .global(cx, cy)
            .and_then(|index| cells.get(index as usize))
            .filter(|next| eligible(next))
    };
    for (ox, oy, step) in NEIGHBOURS {
        let (nx, ny) = (x + i64::from(ox), y + i64::from(oy));
        let Some(to) = open(nx, ny) else {
            continue;
        };
        if !span(from).overlaps(span(to)) {
            continue;
        }
        if ox != 0 && oy != 0 && (open(nx, y).is_none() || open(x, ny).is_none()) {
            continue;
        }
        let Some(local) = frame.local(nx - frame.anchor.0, ny - frame.anchor.1) else {
            continue;
        };
        if !scratch.in_mask.get(local).copied().unwrap_or(false)
            || scratch.done.get(local).copied().unwrap_or(true)
        {
            continue;
        }
        let Some(index) = frame.global(nx, ny) else {
            continue;
        };
        let next = cost.saturating_add(step);
        if let Some(best) = scratch.dist.get_mut(local) {
            if next < *best {
                *best = next;
                scratch.heap.push(Reverse((next, index)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::CreepRules;
    use sim_map::{CliffLevel, GameMap};
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    /// Rules with one source of the given birth and grown masks; its start mask is the grown
    /// one, or the 3 × 3 square for [`THREE_IN_FIVE`].
    fn rules(birth: &str, grown: &str) -> Result<CreepRules, Box<dyn Error>> {
        let (grown, start) = if grown == THREE_IN_FIVE {
            (FIVE, THREE)
        } else {
            (grown, grown)
        };
        let text = format!(
            "(sources: [(name: \"s\", build_mask: None, birth_mask: {birth}, \
             grown_mask: {grown}, start_mask: {start}, period_ticks: 1.0, delay_ticks: 0.0, \
             cells_per_period: 1)], decay: (step_ticks: 1.0, cells_per_step: 1))"
        );
        Ok(CreepRules::from_ron_str(&text)?)
    }

    fn flat(side: u32) -> Result<GameMap, Box<dyn Error>> {
        let cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
        Ok(GameMap::from_cells(
            side,
            side,
            cells,
            Vec::new(),
            Vec::new(),
        )?)
    }

    const ONE: &str = "(area: (0, 0, 1, 1), rows: [\"o\"])";
    const THREE: &str = "(area: (-1, -1, 2, 2), rows: [\"ooo\", \"ooo\", \"ooo\"])";
    /// A marker for [`rules`]: grown [`FIVE`] with start [`THREE`].
    const THREE_IN_FIVE: &str = "three in five";
    const FIVE: &str =
        "(area: (-2, -2, 3, 3), rows: [\"ooooo\", \"ooooo\", \"ooooo\", \"ooooo\", \"ooooo\"])";

    fn order_of(
        map: &GameMap,
        rules: &CreepRules,
        anchor: (u32, u32),
    ) -> Result<(Vec<u32>, usize), Box<dyn Error>> {
        let rule = rules.sources().first().ok_or("no rule")?;
        let mut scratch = OrderScratch::default();
        let mut out = Vec::new();
        let seeds = growth_order(
            map,
            OrderRequest {
                anchor,
                rule: CreepSourceId(0),
                seeds: Some(&rule.birth),
                claimed: None,
                grown: &rule.grown,
                grow: true,
            },
            &mut scratch,
            &mut out,
        )?;
        Ok((out, seeds))
    }

    #[test]
    fn straight_neighbours_come_before_diagonals_and_ties_go_by_index() -> TestResult {
        let map = flat(9)?;
        let rules = rules(ONE, FIVE)?;
        let (order, seeds) = order_of(&map, &rules, (4, 4))?;
        assert_eq!(seeds, 1);
        assert_eq!(order.len(), 25);
        let index = |x: u32, y: u32| y * 9 + x;
        assert_eq!(order[0], index(4, 4));
        // Cost 10: the four straight neighbours by row-major index.
        assert_eq!(
            &order[1..5],
            &[index(4, 3), index(3, 4), index(5, 4), index(4, 5)]
        );
        // Cost 14: the four diagonals by index.
        assert_eq!(
            &order[5..9],
            &[index(3, 3), index(5, 3), index(3, 5), index(5, 5)]
        );
        let mut sorted = order.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), order.len(), "every cell once");
        Ok(())
    }

    #[test]
    fn a_cliff_blocks_growth_and_a_ramp_passes_it() -> TestResult {
        // Column x = 6 and beyond is one level up; growth from (4, 4) stops at x = 5.
        let mut map = flat(9)?;
        for y in 0..9 {
            for x in 6..9 {
                map.cells_mut()[y * 9 + x].cliff_level = CliffLevel(1);
            }
        }
        let rules = rules(ONE, FIVE)?;
        let (order, _) = order_of(&map, &rules, (4, 4))?;
        assert!(order.iter().all(|&cell| cell % 9 < 6), "{order:?}");
        // A ramp cell at (5, 4) rising east joins the two levels.
        map.cells_mut()[4 * 9 + 5].ramp = Some(sim_map::RampDir::East);
        let (order, _) = order_of(&map, &rules, (4, 4))?;
        assert!(order.contains(&(4 * 9 + 6)), "{order:?}");
        Ok(())
    }

    #[test]
    fn resource_and_unpathable_cells_are_skipped_but_structures_are_not() -> TestResult {
        let mut map = flat(9)?;
        let at = |x: u32, y: u32| y * 9 + x;
        map.cells_mut()[at(5, 4) as usize]
            .flags
            .insert(CellFlags::OCCUPIED_BY_RESOURCE);
        map.cells_mut()[at(3, 4) as usize]
            .flags
            .remove(CellFlags::GROUND_PATHABLE);
        let structure = &mut map.cells_mut()[at(4, 5) as usize];
        structure.flags.remove(CellFlags::GROUND_PATHABLE);
        structure.flags.insert(CellFlags::OCCUPIED_BY_STRUCTURE);
        let rules = rules(ONE, FIVE)?;
        let (order, _) = order_of(&map, &rules, (4, 4))?;
        assert!(!order.contains(&at(5, 4)));
        assert!(!order.contains(&at(3, 4)));
        assert!(order.contains(&at(4, 5)));
        Ok(())
    }

    #[test]
    fn a_diagonal_step_needs_both_side_cells_open() -> TestResult {
        // Only (5, 5) is diagonal to the seed at (4, 4) and its sides are walls, as are the
        // other neighbours: the order is the seed alone.
        let mut map = flat(9)?;
        let at = |x: u32, y: u32| (y * 9 + x) as usize;
        for (x, y) in [(5, 4), (4, 5), (3, 4), (4, 3), (3, 3), (5, 3), (3, 5)] {
            map.cells_mut()[at(x, y)]
                .flags
                .remove(CellFlags::GROUND_PATHABLE);
        }
        let rules = rules(ONE, FIVE)?;
        let (order, _) = order_of(&map, &rules, (4, 4))?;
        assert_eq!(order, vec![4 * 9 + 4]);
        Ok(())
    }

    #[test]
    fn seeds_lead_sorted_by_distance_and_cells_off_the_map_are_dropped() -> TestResult {
        let map = flat(9)?;
        let rules = rules(FIVE, FIVE)?;
        let (order, seeds) = order_of(&map, &rules, (0, 0))?;
        // Only the 3 × 3 quarter of the mask lies on the map.
        assert_eq!((order.len(), seeds), (9, 9));
        assert_eq!(&order[..3], &[0, 1, 9]);
        assert_eq!(order[8], 2 * 9 + 2);
        Ok(())
    }

    #[test]
    fn an_initial_cell_outside_the_grown_mask_is_an_error() -> TestResult {
        let map = flat(9)?;
        let inner = rules(ONE, FIVE)?;
        let outer = rules(FIVE, ONE);
        // Loading refuses it, so build the request by hand from two rule sets.
        assert!(outer.is_err());
        let small = rules(ONE, ONE)?;
        let (Some(big), Some(one)) = (inner.sources().first(), small.sources().first()) else {
            return Err("no rule".into());
        };
        let mut scratch = OrderScratch::default();
        let mut out = Vec::new();
        let error = growth_order(
            &map,
            OrderRequest {
                anchor: (4, 4),
                rule: CreepSourceId(3),
                seeds: Some(&big.grown),
                claimed: None,
                grown: &one.grown,
                grow: true,
            },
            &mut scratch,
            &mut out,
        );
        assert!(matches!(
            error,
            Err(CreepError::MaskOutsideGrown {
                rule: CreepSourceId(3),
                ..
            })
        ));
        Ok(())
    }

    #[test]
    fn a_start_mask_leads_the_order_and_keeps_to_the_cliff_rule() -> TestResult {
        // The grown mask is the start mask; x = 6 and beyond is a plateau with no ramp.
        let mut map = flat(9)?;
        for y in 0..9 {
            for x in 6..9 {
                map.cells_mut()[y * 9 + x].cliff_level = CliffLevel(1);
            }
        }
        let five = rules(ONE, FIVE)?;
        let rule = five.sources().first().ok_or("no rule")?;
        let mut scratch = OrderScratch::default();
        let mut out = Vec::new();
        let claimed = growth_order(
            &map,
            OrderRequest {
                anchor: (4, 4),
                rule: CreepSourceId(0),
                seeds: Some(&rule.birth),
                claimed: Some(&rule.start),
                grown: &rule.grown,
                grow: true,
            },
            &mut scratch,
            &mut out,
        )?;
        // 5 × 5 less the column on the plateau.
        assert_eq!((claimed, out.len()), (20, 20));
        assert_eq!(out.first(), Some(&(4 * 9 + 4)));
        assert!(out.iter().all(|&cell| cell % 9 < 6));
        // A smaller claimed mask leads, the rest follows in search order.
        let small = rules(ONE, THREE_IN_FIVE)?;
        let rule = small.sources().first().ok_or("no rule")?;
        let claimed = growth_order(
            &flat(9)?,
            OrderRequest {
                anchor: (4, 4),
                rule: CreepSourceId(0),
                seeds: Some(&rule.birth),
                claimed: Some(&rule.start),
                grown: &rule.grown,
                grow: true,
            },
            &mut scratch,
            &mut out,
        )?;
        assert_eq!((claimed, out.len()), (9, 25));
        let index = |x: u32, y: u32| y * 9 + x;
        assert!(out[..9].iter().all(|&cell| {
            let (x, y) = (cell % 9, cell / 9);
            (3..=5).contains(&x) && (3..=5).contains(&y)
        }));
        assert_eq!(out[9], index(4, 2));
        Ok(())
    }
}
