//! Authoritative ground-surface connectivity and exact continuous grid traversal.
//!
//! Navigation and physical movement share these predicates so neither smoothing nor
//! steering can turn a ramp into permission to cross a cliff. Geometry is symmetric,
//! uses integer coordinates and fixed-point positions, and allocates no memory.
//! Occupancy, clearance and player knowledge remain policy supplied by the caller.
//!
//! # Diagonal cuts and convex bevels
//! The walkable set excludes the outer triangle `T(X)` of every diagonal cut (plan
//! `2026-12-02-diagonal-cliff-walkability` D-2, D-5) and the triangle `T_V` beyond the toe of
//! every convex bevel (the same plan's Amendment 3, D-2′, D-5′), as the navigation mesh does. A
//! segment between two points outside every outer triangle meets one only by crossing one of the
//! cut cell's two cliff edges (the plan's Lemma L-1), which the cell-edge rule already refuses.
//! A segment between two points outside every `T_V` meets one only by crossing one of the
//! bevelled cell's two cliff edges between its toe and its corner `C`, or by passing through `C`
//! (Lemma L-1′); the grid walk takes `C` as one diagonal step, which needs all four cardinal
//! edges round it connected, and the bevelled cell's edge towards each lower neighbour is not.
//! So [`GameMap::ground_segment_is_connected`] tests only its endpoints against the cut and the
//! bevels of their cells. [`GameMap::terrain_step_is_connected`] stays a predicate on whole
//! cells.
//!
//! # Terrain classes
//! A [`TerrainClass`] names how far a mover may step between flat cells of different cliff
//! levels (plan `2026-12-10-cliff-walkers-and-jumpers` D-2). [`TerrainClass::GROUND`] steps
//! nowhere: the names without a class ([`GameMap::terrain_step_is_connected`],
//! [`GameMap::ground_segment_is_connected`]) are the class-taking forms called with it, so every
//! ground caller keeps its answer bit for bit. A class with step `s` also crosses an edge between
//! two flat cells whose levels differ by at most `s`; `UNPASSABLE_CLIFF`, the abyss and every
//! ramp edge (its profile rule, so a ramp's side walls stay walls) are the same for every class.
//!
//! A cut's or bevel's triangle is open to a class exactly when the class crosses both of the
//! clipped cell's edges towards the two lower cells it faces ([`GameMap::clip_is_open_in`]). Where
//! the class crosses only one of them, the triangle stays closed, and Lemmas L-1 and L-1′ no
//! longer keep a segment out of it: a segment can now enter it across the open part of that edge
//! (a cut's whole edge, a bevel's half edge from the corner `C` to the edge's midpoint). The walk
//! of [`GameMap::ground_segment_is_connected_in`] refuses exactly those crossings, so a segment
//! between two points outside every closed triangle meets none. A step-0 class never crosses
//! either edge, so ground pays nothing for the test.

use crate::grid::{CellFlags, GameMap, RampDir, RampProfile, MAX_RAMP_RUN_CELLS};
use sim_types::SimVec2;

type Cell = (u32, u32);

/// How a mover crosses cliffs (plan `2026-12-10-cliff-walkers-and-jumpers` D-2): the largest
/// difference of cliff levels it may step between two adjacent flat cells.
///
/// Ordered by step, so a list of classes sorts from ground upwards. The simulation derives its
/// classes from the catalog and hands them to [`crate::Pathfinder::with_classes`]; `sim_map`
/// knows no catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TerrainClass {
    /// The largest cliff-level difference, in levels, crossed between two adjacent flat cells.
    /// `0` is ground: only equal levels connect.
    pub max_cliff_step: u8,
}

impl TerrainClass {
    /// The class of every ground unit: no cliff step at all.
    pub const GROUND: Self = Self { max_cliff_step: 0 };

    /// The class that steps at most `max_cliff_step` levels between adjacent flat cells.
    #[must_use]
    pub const fn with_step(max_cliff_step: u8) -> Self {
        Self { max_cliff_step }
    }

    /// Whether this is [`Self::GROUND`].
    #[must_use]
    #[inline]
    pub const fn is_ground(self) -> bool {
        self.max_cliff_step == 0
    }
}

impl GameMap {
    /// Tests ground terrain connectivity between the same cell or immediate neighbors:
    /// [`Self::terrain_step_is_connected_in`] for [`TerrainClass::GROUND`].
    ///
    /// Coordinates are grid cells. Cardinal ramps join only matching ramp surfaces
    /// and their lower/upper landings. Both cardinal routes must connect at diagonal
    /// corners. Structure occupancy is ignored here and must be checked separately.
    /// Unsupported legacy diagonal ramps and malformed profiles are not traversable.
    #[must_use]
    #[inline]
    pub fn terrain_step_is_connected(&self, from: Cell, to: Cell) -> bool {
        self.terrain_step_is_connected_in(TerrainClass::GROUND, from, to)
    }

    /// Tests terrain connectivity for movers of `class` between the same cell or immediate
    /// neighbors (grid cells).
    ///
    /// As [`Self::terrain_step_is_connected`], except that two adjacent flat cells (no ramp in
    /// either) whose cliff levels differ by at most `class.max_cliff_step` also connect (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-2). Unusable cells, `UNPASSABLE_CLIFF`, the abyss
    /// and every edge touching a ramp follow the ground rule for every class. A diagonal step
    /// needs both cardinal routes round its corner, each under `class`.
    #[must_use]
    pub fn terrain_step_is_connected_in(&self, class: TerrainClass, from: Cell, to: Cell) -> bool {
        let dx = i64::from(to.0) - i64::from(from.0);
        let dy = i64::from(to.1) - i64::from(from.1);
        if dx.abs() > 1 || dy.abs() > 1 {
            return false;
        }
        if dx != 0 && dy != 0 {
            let x_corner = (to.0, from.1);
            let y_corner = (from.0, to.1);
            return self.cardinal_edge_is_connected(class, from, x_corner)
                && self.cardinal_edge_is_connected(class, x_corner, to)
                && self.cardinal_edge_is_connected(class, from, y_corner)
                && self.cardinal_edge_is_connected(class, y_corner, to);
        }
        self.cardinal_edge_is_connected(class, from, to)
    }

    /// Tests an entire ground-motion segment in fixed-point world units.
    ///
    /// The policy receives each entered `(previous, next)` cell pair, beginning with
    /// `(start, start)`. It may reject structures, footprints, unexplored cells or
    /// diagonal obstacle pinches. Terrain is always checked independently. A corner
    /// crossing is one diagonal step; cells merely touched at that point are checked
    /// for terrain continuity, while their occupancy follows the supplied policy.
    /// Out-of-bounds endpoints fail. Grid-boundary endpoints use floor/half-open cells.
    /// An endpoint in the outer triangle of its cell's diagonal cut, beyond the foot, or in the
    /// triangle beyond the toe of one of its cell's convex bevels, fails (module docs,
    /// "Diagonal cuts and convex bevels").
    /// The query is allocation-free and examines every crossed cell, even for long moves.
    ///
    /// This is [`Self::ground_segment_is_connected_in`] for [`TerrainClass::GROUND`].
    #[must_use]
    #[inline]
    pub fn ground_segment_is_connected(
        &self,
        start: SimVec2,
        end: SimVec2,
        step_allowed: impl FnMut(Cell, Cell) -> bool,
    ) -> bool {
        self.ground_segment_is_connected_in(TerrainClass::GROUND, start, end, step_allowed)
    }

    /// Tests an entire motion segment in fixed-point world units for a mover of `class`.
    ///
    /// As [`Self::ground_segment_is_connected`], with every crossed cell edge tested by
    /// [`Self::terrain_step_is_connected_in`] under `class` (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-2). An endpoint in the triangle of a cut or bevel
    /// that is closed to `class` ([`Self::clip_is_open_in`]) fails; one in an open triangle does
    /// not. A crossing of a cell edge that borders a closed triangle along the open part of one
    /// of its legs fails (module docs, "Terrain classes"); for ground no such edge is crossable,
    /// so the test is skipped.
    #[must_use]
    pub fn ground_segment_is_connected_in(
        &self,
        class: TerrainClass,
        start: SimVec2,
        end: SimVec2,
        mut step_allowed: impl FnMut(Cell, Cell) -> bool,
    ) -> bool {
        let (Ok(mut current), Ok(goal)) = (self.world_to_cell(start), self.world_to_cell(end))
        else {
            return false;
        };
        if !self.terrain_step_is_connected_in(class, current, current)
            || !step_allowed(current, current)
        {
            return false;
        }
        // PERFORMANCE RATIONALE:
        // Why: Body pairs, steering and locomotion ask this tens of thousands of times a tick,
        // mostly on ground without a diagonal cut or a bevel; the endpoint test cost 1.2 % of the
        // 64x64, 400-unit throughput row inlined here, and 5.5 % of the canyon row out of line.
        // What: The map's summary of clipped cells clears both endpoint cells from one bit each;
        // otherwise the out-of-line `endpoint_beyond_a_foot` asks each endpoint's cell once, a
        // shared cell once.
        // Trade-off: A call when an endpoint lies in a clipped cell, against code in this hot
        // body.
        if (self.may_be_clipped(current.0, current.1) || self.may_be_clipped(goal.0, goal.1))
            && self.endpoint_beyond_a_foot(class, (current, start), (goal, end))
        {
            return false;
        }

        // PERFORMANCE RATIONALE:
        // Why: Motion and smoothing must inspect narrow crossed cells without sampling gaps.
        // What: Compare exact boundary times as integer cross products, with no division.
        // Trade-off: i128 arithmetic per crossed cell replaces floating-point DDA and
        // temporary ray buffers. Nonnegative in-map raw coordinates are at most i64::MAX;
        // each product is below 2^126, so signed i128 intermediates cannot overflow.
        let sx = i128::from(start.x.0.to_bits());
        let sy = i128::from(start.y.0.to_bits());
        let dx = i128::from(end.x.0.to_bits()) - sx;
        let dy = i128::from(end.y.0.to_bits()) - sy;
        let unit = 1_i128 << 32;
        let mut remaining =
            u64::from(current.0.abs_diff(goal.0)) + u64::from(current.1.abs_diff(goal.1));

        while current != goal && remaining > 0 {
            let boundary_x = (i128::from(current.0) + i128::from(dx > 0)) * unit;
            let boundary_y = (i128::from(current.1) + i128::from(dy > 0)) * unit;
            let time_x = (boundary_x - sx).abs() * dy.abs();
            let time_y = (boundary_y - sy).abs() * dx.abs();
            let advance_x = current.0 != goal.0 && (current.1 == goal.1 || time_x <= time_y);
            let advance_y = current.1 != goal.1 && (current.0 == goal.0 || time_y <= time_x);
            let mut next = current;
            if advance_x {
                next.0 = if dx > 0 { current.0 + 1 } else { current.0 - 1 };
                remaining -= 1;
            }
            if advance_y {
                next.1 = if dy > 0 { current.1 + 1 } else { current.1 - 1 };
                remaining -= 1;
            }
            if !self.terrain_step_is_connected_in(class, current, next)
                || (!class.is_ground()
                    && advance_x != advance_y
                    && self.crosses_a_closed_leg(class, current, next, (sx, sy), (dx, dy)))
                || !step_allowed(current, next)
            {
                return false;
            }
            current = next;
        }
        current == goal
    }

    /// Whether either endpoint of a segment lies beyond the foot of its cell's diagonal cut, in
    /// the cut cell's outer triangle, or in the open triangle beyond the toe of one of its cell's
    /// convex bevels (module docs, "Diagonal cuts and convex bevels"; a point on a bevel's leg,
    /// the cliff edge from its corner, is no endpoint beyond it). Each endpoint is given with its
    /// cell; an end in the start's cell reuses the start cell's clip. Only clips closed to
    /// `class` count ([`Self::clip_is_open_in`]); for ground every clip is closed.
    #[inline(never)]
    fn endpoint_beyond_a_foot(
        &self,
        class: TerrainClass,
        start: (Cell, SimVec2),
        end: (Cell, SimVec2),
    ) -> bool {
        let clip = |cell: Cell| {
            (
                self.diagonal_cut(cell.0, cell.1),
                self.convex_bevels(cell.0, cell.1),
            )
        };
        let closed = |cell: Cell, dir: (i8, i8)| {
            class.is_ground() || !self.clip_is_open_in(class, cell, dir)
        };
        let beyond = |(cut, bevels): (Option<crate::DiagonalCut>, crate::BevelCorners),
                      cell: Cell,
                      p: SimVec2| {
            cut.is_some_and(|cut| closed(cell, cut.dir) && cut.beyond(p))
                || bevels
                    .bevels(cell)
                    .any(|v| closed(cell, v.dir) && v.contains(p))
        };
        let start_clip = clip(start.0);
        let end_clip = if end.0 == start.0 {
            start_clip
        } else {
            clip(end.0)
        };
        beyond(start_clip, start.0, start.1) || beyond(end_clip, end.0, end.1)
    }

    /// Whether the cardinal step of a segment from cell `current` to its neighbour `next` crosses
    /// their shared edge along the open part of a leg of a triangle closed to `class` (module
    /// docs, "Terrain classes"): the whole edge for a cut, the half from the corner `C` to the
    /// edge's midpoint for a bevel. The segment starts at raw Q32.32 point `s` and runs along raw
    /// vector `d`; the crossing is found exactly from the edge's line, with no division.
    fn crosses_a_closed_leg(
        &self,
        class: TerrainClass,
        current: Cell,
        next: Cell,
        s: (i128, i128),
        d: (i128, i128),
    ) -> bool {
        if !self.may_be_clipped(current.0, current.1) && !self.may_be_clipped(next.0, next.1) {
            return false;
        }
        let unit = 1_i128 << 32;
        // The crossing of the edge's line, as the coordinate along the edge: `along_s +
        // along_d · t` at `t = (line − across_s) / across_d`, compared against a value `v` by
        // the sign of `(along_s − v)·across_d + along_d·(line − across_s)` times the sign of
        // `across_d`. Each raw coordinate is nonnegative and below 2^63 and each difference below
        // 2^63 in magnitude, so each product is below 2^126 and the sum below 2^127.
        let vertical = current.0 != next.0;
        let (across_s, across_d, along_s, along_d) = if vertical {
            (s.0, d.0, s.1, d.1)
        } else {
            (s.1, d.1, s.0, d.0)
        };
        let line = if vertical {
            i128::from(current.0.max(next.0)) * unit
        } else {
            i128::from(current.1.max(next.1)) * unit
        };
        let side_of = |v: i128| {
            let value = (along_s - v) * across_d + along_d * (line - across_s);
            value.signum() * across_d.signum()
        };
        [(current, next), (next, current)]
            .into_iter()
            .any(|(cell, other)| {
                let toward = if vertical {
                    (i8::from(other.0 > cell.0) * 2 - 1, 0)
                } else {
                    (0, i8::from(other.1 > cell.1) * 2 - 1)
                };
                let faces = |dir: (i8, i8)| {
                    if vertical {
                        dir.0 == toward.0
                    } else {
                        dir.1 == toward.1
                    }
                };
                let cut_leg = self.diagonal_cut(cell.0, cell.1).is_some_and(|cut| {
                    faces(cut.dir) && !self.clip_is_open_in(class, cell, cut.dir)
                });
                cut_leg
                    || self
                        .convex_bevels(cell.0, cell.1)
                        .bevels(cell)
                        .any(|bevel| {
                            if !faces(bevel.dir) || self.clip_is_open_in(class, cell, bevel.dir) {
                                return false;
                            }
                            // The leg runs along the edge from the corner `C` to the midpoint, on
                            // the coordinate along the edge: strictly between them is inside it.
                            let (cx, cy) = bevel.corner();
                            let (c, sign) = if vertical {
                                (i128::from(cy) * unit, bevel.dir.1)
                            } else {
                                (i128::from(cx) * unit, bevel.dir.0)
                            };
                            let mid = c - i128::from(sign) * (unit / 2);
                            let to_c = side_of(c);
                            let to_mid = side_of(mid);
                            to_c != 0 && to_mid != 0 && to_c != to_mid
                        })
            })
    }

    fn cardinal_edge_is_connected(&self, class: TerrainClass, from: Cell, to: Cell) -> bool {
        let (Ok(a), Ok(b)) = (self.cell(from.0, from.1), self.cell(to.0, to.1)) else {
            return false;
        };
        // A placed structure or resource node removes GROUND_PATHABLE from otherwise usable
        // terrain. Physical and perceived occupancy are deliberately enforced by the caller.
        let terrain_usable = |flags: CellFlags| {
            flags.intersects(
                CellFlags::GROUND_PATHABLE
                    | CellFlags::OCCUPIED_BY_STRUCTURE
                    | CellFlags::OCCUPIED_BY_RESOURCE,
            ) && !flags.contains(CellFlags::UNPASSABLE_CLIFF)
        };
        if !terrain_usable(a.flags) || !terrain_usable(b.flags) {
            return false;
        }
        // PERFORMANCE RATIONALE:
        // Why: Portal widening repeatedly checks ordinary flat-cell edges.
        // What: Use the already-loaded cells before computing two ramp profiles.
        // Trade-off: One metadata branch avoids repeated cell lookups for flat
        // terrain while every edge involving a ramp keeps full profile validation.
        if a.ramp.is_none() && b.ramp.is_none() {
            // The one rule a terrain class changes (plan `2026-12-10-cliff-walkers-and-jumpers`
            // D-2): ground needs equal levels, a class with step `s` a difference of at most `s`.
            return a.cliff_level.0.abs_diff(b.cliff_level.0) <= class.max_cliff_step;
        }
        let ap = self.ramp_profile(from.0, from.1);
        let bp = self.ramp_profile(to.0, to.1);
        if ap.is_some_and(|p| !self.profile_run_is_bounded(from, p))
            || bp.is_some_and(|p| !self.profile_run_is_bounded(to, p))
        {
            return false;
        }
        if from == to {
            return true;
        }
        let displacement = (
            i64::from(to.0) - i64::from(from.0),
            i64::from(to.1) - i64::from(from.1),
        );
        match (ap, bp) {
            (None, None) => a.cliff_level == b.cliff_level,
            (Some(ramp), None) => ramp_joins_landing(ramp, displacement, b.cliff_level.0),
            (None, Some(ramp)) => {
                ramp_joins_landing(ramp, (-displacement.0, -displacement.1), a.cliff_level.0)
            }
            (Some(a), Some(b)) => {
                let Some(axis) = cardinal_axis(a.dir) else {
                    return false;
                };
                a.dir == b.dir
                    && a.low_level == b.low_level
                    && a.run_len == b.run_len
                    && i64::from(b.index) - i64::from(a.index)
                        == displacement.0 * axis.0 + displacement.1 * axis.1
            }
        }
    }

    fn profile_run_is_bounded(&self, cell: Cell, profile: RampProfile) -> bool {
        if !valid_profile(profile) {
            return false;
        }
        let Some(axis) = cardinal_axis(profile.dir) else {
            return false;
        };
        // ramp_profile deliberately bounds its scan. Inspect one cell beyond each
        // reported end so a clipped profile cannot disguise an overlong run.
        for offset in [
            -i64::from(profile.index) - 1,
            i64::from(profile.run_len) - i64::from(profile.index),
        ] {
            let (Ok(x), Ok(y)) = (
                u32::try_from(i64::from(cell.0) + axis.0 * offset),
                u32::try_from(i64::from(cell.1) + axis.1 * offset),
            ) else {
                continue;
            };
            if self.cell(x, y).is_ok_and(|neighbor| {
                neighbor.ramp == Some(profile.dir) && neighbor.cliff_level == profile.low_level
            }) {
                return false;
            }
        }
        true
    }
}

fn valid_profile(profile: RampProfile) -> bool {
    cardinal_axis(profile.dir).is_some()
        && profile.run_len > 0
        && profile.run_len <= MAX_RAMP_RUN_CELLS
        && profile.index < profile.run_len
        && profile.low_level.0.checked_add(1).is_some()
}

fn cardinal_axis(direction: RampDir) -> Option<(i64, i64)> {
    match direction {
        RampDir::North => Some((0, 1)),
        RampDir::South => Some((0, -1)),
        RampDir::East => Some((1, 0)),
        RampDir::West => Some((-1, 0)),
        RampDir::NorthEast | RampDir::NorthWest | RampDir::SouthEast | RampDir::SouthWest => None,
    }
}

fn ramp_joins_landing(profile: RampProfile, displacement: (i64, i64), level: u8) -> bool {
    let Some(axis) = cardinal_axis(profile.dir) else {
        return false;
    };
    if displacement == axis {
        profile.index + 1 == profile.run_len && profile.low_level.0.checked_add(1) == Some(level)
    } else if displacement == (-axis.0, -axis.1) {
        profile.index == 0 && profile.low_level.0 == level
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CliffLevel, MapCell};
    use sim_types::SimScalar;

    #[test]
    fn profile_boundaries_and_landing_orientation() {
        let profile = RampProfile {
            dir: RampDir::North,
            low_level: CliffLevel(1),
            index: 0,
            run_len: 1,
        };
        assert!(valid_profile(profile));
        assert!(ramp_joins_landing(profile, (0, -1), 1));
        assert!(ramp_joins_landing(profile, (0, 1), 2));
        assert!(!ramp_joins_landing(profile, (1, 0), 1));
        for invalid in [
            RampProfile {
                run_len: 0,
                ..profile
            },
            RampProfile {
                run_len: MAX_RAMP_RUN_CELLS + 1,
                ..profile
            },
            RampProfile {
                index: 1,
                ..profile
            },
            RampProfile {
                low_level: CliffLevel(u8::MAX),
                ..profile
            },
            RampProfile {
                dir: RampDir::NorthEast,
                ..profile
            },
        ] {
            assert!(!valid_profile(invalid));
        }
    }

    #[test]
    fn exact_corner_and_boundary_reverse_traversal() -> crate::Result<()> {
        let map = GameMap::new(8, 8, MapCell::default_ground(CliffLevel(1)))?;
        let start = SimVec2::new(SimScalar::from_num(1), SimScalar::from_num(1));
        let end = SimVec2::new(SimScalar::from_num(4), SimScalar::from_num(4));
        let mut forward = Vec::new();
        assert!(map.ground_segment_is_connected(start, end, |a, b| {
            forward.push((a, b));
            true
        }));
        assert_eq!(
            forward,
            [
                ((1, 1), (1, 1)),
                ((1, 1), (2, 2)),
                ((2, 2), (3, 3)),
                ((3, 3), (4, 4))
            ]
        );
        let mut backward = Vec::new();
        assert!(map.ground_segment_is_connected(end, start, |a, b| {
            backward.push((a, b));
            true
        }));
        assert_eq!(
            backward,
            [
                ((4, 4), (4, 4)),
                ((4, 4), (3, 3)),
                ((3, 3), (2, 2)),
                ((2, 2), (1, 1))
            ]
        );
        let invalid = SimVec2::new(SimScalar::from_raw(i64::MAX), SimScalar::ZERO);
        assert!(!map.ground_segment_is_connected(start, invalid, |_, _| true));
        Ok(())
    }

    /// A row map of flat cells at the given levels, `y = 0`, with cell `abyss` (if any) made
    /// unusable by `UNPASSABLE_CLIFF`.
    fn row(levels: &[u8], abyss: Option<u32>) -> crate::Result<GameMap> {
        let width = u32::try_from(levels.len()).unwrap_or(u32::MAX);
        let mut map = GameMap::new(width, 1, MapCell::default_ground(CliffLevel(0)))?;
        for (x, &level) in (0_u32..).zip(levels) {
            map.cell_mut(x, 0)?.cliff_level = CliffLevel(level);
        }
        if let Some(x) = abyss {
            map.cell_mut(x, 0)?.flags = CellFlags::UNPASSABLE_CLIFF;
        }
        Ok(map)
    }

    /// The class rule's branches on flat edges (plan `2026-12-10-cliff-walkers-and-jumpers` D-2):
    /// equal levels connect for every class, a difference of `d` for a step of at least `d`, and
    /// an unusable cell for none.
    #[test]
    fn a_flat_edge_connects_within_the_class_step() -> crate::Result<()> {
        let map = row(&[1, 1, 2, 0, 3, 3], Some(5))?;
        let classes = [0, 1, 2, 3].map(TerrainClass::with_step);
        let expect = |a: u32, b: u32, from_step: u8| {
            for class in classes {
                assert_eq!(
                    map.terrain_step_is_connected_in(class, (a, 0), (b, 0)),
                    class.max_cliff_step >= from_step,
                    "({a}, 0) -> ({b}, 0) under {class:?}"
                );
            }
        };
        expect(0, 1, 0);
        expect(1, 2, 1);
        expect(2, 3, 2);
        expect(3, 4, 3);
        for class in classes {
            assert!(!map.terrain_step_is_connected_in(class, (4, 0), (5, 0)));
            assert!(!map.terrain_step_is_connected_in(class, (5, 0), (5, 0)));
            assert!(map.terrain_step_is_connected_in(class, (2, 0), (2, 0)));
            assert!(
                !map.terrain_step_is_connected_in(class, (0, 0), (2, 0)),
                "not adjacent"
            );
        }
        assert!(TerrainClass::GROUND.is_ground());
        assert_eq!(TerrainClass::default(), TerrainClass::GROUND);
        assert!(!TerrainClass::with_step(1).is_ground());
        assert!(TerrainClass::with_step(1) < TerrainClass::with_step(2));
        Ok(())
    }

    /// An edge touching a ramp follows the ramp's profile rule under every class: a ramp's side
    /// wall stays a wall (B-352), its landings stay joined.
    #[test]
    fn a_ramp_edge_is_the_same_for_every_class() -> crate::Result<()> {
        // A 3x2 map: a one-cell ramp at (1, 0) ascending north from level 0 to level 1 at (1, 1),
        // level-1 cells beside the ramp at (0, 0) and (2, 0).
        let mut map = GameMap::new(3, 2, MapCell::default_ground(CliffLevel(1)))?;
        let ramp = map.cell_mut(1, 0)?;
        ramp.cliff_level = CliffLevel(0);
        ramp.ramp = Some(RampDir::North);
        ramp.flags |= CellFlags::RAMP;
        for step in 0..=3 {
            let class = TerrainClass::with_step(step);
            assert!(
                map.terrain_step_is_connected_in(class, (1, 0), (1, 1)),
                "{class:?}"
            );
            assert!(
                !map.terrain_step_is_connected_in(class, (1, 0), (0, 0)),
                "{class:?}"
            );
            assert!(
                !map.terrain_step_is_connected_in(class, (2, 0), (1, 0)),
                "{class:?}"
            );
            assert!(
                !map.terrain_step_is_connected_in(class, (0, 0), (1, 1)),
                "{class:?}"
            );
        }
        Ok(())
    }

    /// A segment of a cliff class steps a cliff its class may cross and is refused one it may
    /// not, exactly as the cell predicate says, in both directions; ground is unchanged.
    #[test]
    fn a_segment_crosses_the_cliffs_of_its_class() -> crate::Result<()> {
        let map = row(&[1, 2, 2, 4], None)?;
        let at = |x: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(0.5));
        let crosses = |step: u8, a: f64, b: f64| {
            map.ground_segment_is_connected_in(
                TerrainClass::with_step(step),
                at(a),
                at(b),
                |_, _| true,
            )
        };
        assert!(!crosses(0, 0.5, 1.5));
        assert!(crosses(1, 0.5, 1.5) && crosses(1, 1.5, 0.5));
        assert!(crosses(1, 0.5, 2.5));
        assert!(!crosses(1, 2.5, 3.5) && !crosses(1, 3.5, 2.5));
        assert!(crosses(2, 0.5, 3.5));
        assert_eq!(
            map.ground_segment_is_connected(at(1.5), at(2.5), |_, _| true),
            crosses(0, 1.5, 2.5)
        );
        Ok(())
    }
}
