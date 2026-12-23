//! Connected components from the tile graph (plan `2026-12-20-cleanroom-movement` Amendment 7,
//! prototype step P-1c `CompLabels`; design CR-§3.1 route rule 1).
//!
//! # Responsibility
//! [`TileComponents`] answers "are these two points connected for this radius class?" for the
//! route layer, in place of a whole-map flood per belief version ([`super::ComponentLabels`]
//! stays as the test oracle). Per radius class:
//! - a 4-neighbour flood inside each [`TileGrid`] tile gives **local regions** (4- and 8-step
//!   reachability agree because a diagonal step needs both orthogonal points passable);
//! - every maximal run of point pairs passable on both sides of a tile edge is one **portal**
//!   (the portal graph's own definition, [`super::PortalGraph`]); along a run both sides stay
//!   in one region each, so a portal joins one region on either side;
//! - a **union–find** over all regions joins the two ends of every portal; the component of a
//!   point is the root of its region.
//!
//! On a belief change only the dirty tiles are re-flooded ([`TileComponents::relabel`]); the
//! portals of their edges are rebuilt from the stored local labels, so a clean tile's points
//! are never tested for passability again, and then the region numbering, the union over every
//! portal and the roots are redone.
//!
//! # Invariants
//! - The partition of passable points equals [`super::ComponentLabels::build`]'s on the same
//!   field (property-tested in `fields_tests.rs` after load and after random belief changes).
//! - Component values are only compared for equality and are not stable across a relabel;
//!   every scan that picks a point breaks ties by lower point index, so no result depends on
//!   the values.
//! - [`TileComponents::component`] is 0 exactly for impassable points.

use sim_types::SimVec2;

use super::components::{squared_raw_distance, RadiusClass};
use super::tiles::{TileBounds, TileGrid};
use super::wall_distance::WallDistanceField;

/// Work done by one labelling pass (map load or one belief change).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LabelWork {
    /// Points visited by the per-tile floods (each point of each relabelled tile once).
    pub point_visits: u64,
    /// Tiles relabelled.
    pub tiles: u32,
    /// Regions over the whole map after the pass.
    pub regions: u32,
    /// Portals joined by the union pass (all of them, every pass).
    pub portals: u32,
}

/// Component labels of one radius class built on the tiles (module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileComponents {
    grid: TileGrid,
    class: RadiusClass,
    /// Per point: its region within its tile, from 1; 0 for impassable.
    local: Vec<u16>,
    /// Per tile: number of regions.
    regions: Vec<u16>,
    /// Per tile and side (`2·t` the east edge, `2·t + 1` the south edge): one entry per portal,
    /// the local region on this tile's side and on the neighbour's.
    portals: Vec<Vec<(u16, u16)>>,
    /// Per tile: global index of its first region.
    base: Vec<u32>,
    /// Per global region: the union–find root.
    root: Vec<u32>,
}

impl TileComponents {
    /// Labels every tile of `field` for `class` (map load: one visit per point) and joins them.
    #[must_use]
    pub fn build(field: &WallDistanceField, class: RadiusClass) -> (Self, LabelWork) {
        let grid = TileGrid::new(field.lattice());
        let tiles = grid.len();
        let mut labels = Self {
            grid,
            class,
            local: vec![0; field.lattice().len()],
            regions: vec![0; tiles],
            portals: vec![Vec::new(); 2 * tiles],
            base: vec![0; tiles],
            root: Vec::new(),
        };
        let all: Vec<u32> = (0..u32::try_from(tiles).unwrap_or(u32::MAX)).collect();
        let work = labels.relabel(field, &all);
        (labels, work)
    }

    /// The radius class.
    #[must_use]
    pub const fn class(&self) -> RadiusClass {
        self.class
    }

    /// The tiles.
    #[must_use]
    pub const fn grid(&self) -> TileGrid {
        self.grid
    }

    /// Re-floods `dirty` (sorted, deduplicated tile indices) on the changed `field`, rebuilds
    /// the portals of their edges and redoes the union over every portal.
    // PERFORMANCE RATIONALE:
    // Why: A whole-map flood per belief change costs one visit per point (about a million on a
    // 256×256 map) for every reveal of every player and radius class.
    // What: Only the dirty tiles' points are visited; the union pass is O(portals + regions +
    // tiles), about 15,000 entries on the 256×256 map (P-1c: 1.1 % of a flood on average).
    // Trade-off: The local labels of every point and the portal lists stay in memory (two bytes
    // per point), and the union is redone whole instead of incrementally.
    pub fn relabel(&mut self, field: &WallDistanceField, dirty: &[u32]) -> LabelWork {
        let mut work = LabelWork::default();
        for &tile in dirty {
            work.point_visits += u64::from(self.label_tile(field, tile));
            work.tiles += 1;
        }
        let columns = self.grid.columns();
        for &tile in dirty {
            self.rebuild_edge(tile, 0);
            self.rebuild_edge(tile, 1);
            if tile % columns > 0 {
                self.rebuild_edge(tile - 1, 0);
            }
            if tile >= columns {
                self.rebuild_edge(tile - columns, 1);
            }
        }
        let (regions, portals) = self.union();
        work.regions = regions;
        work.portals = portals;
        work
    }

    /// The region of point `index` within its own tile, from 1; 0 when it is impassable or off
    /// the lattice. Two points of one tile can walk to each other without leaving it exactly
    /// when their regions are equal and non-zero.
    #[must_use]
    pub fn local_region(&self, index: u32) -> u16 {
        self.local.get(index as usize).copied().unwrap_or(0)
    }

    /// The component of point `index`: 0 when it is impassable or off the lattice. Values are
    /// only meaningful for equality (module invariants).
    #[must_use]
    pub fn component(&self, index: u32) -> u32 {
        let Some(&local) = self.local.get(index as usize) else {
            return 0;
        };
        if local == 0 {
            return 0;
        }
        let tile = self.grid.tile_of(index) as usize;
        self.root[(self.base[tile] + u32::from(local) - 1) as usize] + 1
    }

    /// The point of component `component` nearest to world position `target` (squared
    /// Euclidean distance on raw coordinates, ties by lower index), or `None` for no such
    /// component: route rule 1's goal snap.
    // PERFORMANCE RATIONALE:
    // Why: A snap happens once per (goal, component) and belief version, and the route layer
    // caches it; a bounded ring search would need a fallback for far goals anyway.
    // What: Tiles holding no region of the component are skipped by their region roots; the
    // others are visited nearest first, until the next one lies farther away than the best point.
    // Trade-off: one sort of the tiles per uncached snap, against a scan of every point of the
    // component (a fifth of the simulation's time on a 96-cell map while beliefs change).
    #[must_use]
    pub fn nearest_in_component(&self, component: u32, target: SimVec2) -> Option<u32> {
        if component == 0 {
            return None;
        }
        let lattice = self.grid.lattice();
        let mut best: Option<(i128, u32)> = None;
        let tiles = 0..u32::try_from(self.grid.len()).unwrap_or(u32::MAX);
        let mut tiles: Vec<(i128, u32)> = tiles
            .map(|tile| (self.squared_distance_to_tile(tile, target), tile))
            .collect();
        tiles.sort_unstable();
        for (nearest, tile) in tiles {
            if best.is_some_and(|(distance, _)| nearest > distance) {
                break;
            }
            let t = tile as usize;
            let first = self.base[t] as usize;
            let roots = &self.root[first..first + usize::from(self.regions[t])];
            if !roots.iter().any(|&r| r + 1 == component) {
                continue;
            }
            let b = self.grid.bounds(tile);
            for y in b.y0..b.y0 + b.height {
                for x in b.x0..b.x0 + b.width {
                    let index = y * lattice.width() + x;
                    if self.component(index) != component {
                        continue;
                    }
                    let d = squared_raw_distance(lattice, index, target);
                    if best.is_none_or(|(bd, bi)| d < bd || (d == bd && index < bi)) {
                        best = Some((d, index));
                    }
                }
            }
        }
        best.map(|(_, index)| index)
    }

    /// The squared raw distance ([`squared_raw_distance`]) from `target` to the nearest point of
    /// the rectangle tile `tile` spans.
    fn squared_distance_to_tile(&self, tile: u32, target: SimVec2) -> i128 {
        let b = self.grid.bounds(tile);
        let off = |at: i64, first: u32, count: u32| {
            let last = first + count.saturating_sub(1);
            let clamped = i128::from(at).clamp(i128::from(first) << 30, i128::from(last) << 30);
            i128::from(at) - clamped
        };
        let dx = off(target.x.raw(), b.x0, b.width);
        let dy = off(target.y.raw(), b.y0, b.height);
        dx * dx + dy * dy
    }

    /// The passable point nearest to world position `pos` among the points within `reach`
    /// lattice steps (Chebyshev) of the point nearest to it, or `None` if none is passable
    /// (the prototype's ±2-cell start search; as [`super::ComponentLabels::nearest_passable_near`]).
    #[must_use]
    pub fn nearest_passable_near(&self, pos: SimVec2, reach: u32) -> Option<u32> {
        let lattice = self.grid.lattice();
        let centre = lattice.nearest_point(pos);
        if self.component(centre) != 0 {
            return Some(centre);
        }
        let (cx, cy) = lattice.coords(centre);
        let reach = i64::from(reach);
        let mut best: Option<(i128, u32)> = None;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let Some(index) = lattice.index(i64::from(cx) + dx, i64::from(cy) + dy) else {
                    continue;
                };
                if self.component(index) == 0 {
                    continue;
                }
                let d = squared_raw_distance(lattice, index, pos);
                if best.is_none_or(|(b, i)| d < b || (d == b && index < i)) {
                    best = Some((d, index));
                }
            }
        }
        best.map(|(_, index)| index)
    }

    /// Floods tile `tile` into local regions; returns the points visited.
    fn label_tile(&mut self, field: &WallDistanceField, tile: u32) -> u32 {
        let b = self.grid.bounds(tile);
        let width = self.grid.lattice().width();
        let class = self.class;
        for y in b.y0..b.y0 + b.height {
            for x in b.x0..b.x0 + b.width {
                self.local[(y * width + x) as usize] = 0;
            }
        }
        let mut count = 0_u16;
        let mut stack: Vec<(u32, u32)> = Vec::new();
        for y in b.y0..b.y0 + b.height {
            for x in b.x0..b.x0 + b.width {
                let index = y * width + x;
                if self.local[index as usize] != 0 || !class.passable(field, index) {
                    continue;
                }
                count += 1;
                self.local[index as usize] = count;
                stack.push((x, y));
                while let Some((px, py)) = stack.pop() {
                    for (nx, ny) in four_neighbours(b, px, py) {
                        let n = ny * width + nx;
                        if self.local[n as usize] == 0 && class.passable(field, n) {
                            self.local[n as usize] = count;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
        }
        self.regions[tile as usize] = count;
        b.len()
    }

    /// Rebuilds the portals of tile `tile`'s east (`side` 0) or south (`side` 1) edge from the
    /// stored local labels of the two tiles.
    fn rebuild_edge(&mut self, tile: u32, side: u32) {
        let (columns, rows) = (self.grid.columns(), self.grid.rows());
        let slot = (2 * tile + side) as usize;
        let mut portals = std::mem::take(&mut self.portals[slot]);
        portals.clear();
        let has_neighbour = if side == 0 {
            tile % columns + 1 < columns
        } else {
            tile / columns + 1 < rows
        };
        if has_neighbour {
            let width = self.grid.lattice().width();
            let b = self.grid.bounds(tile);
            let pair = |i: u32| -> (u32, u32) {
                if side == 0 {
                    let y = b.y0 + i;
                    (y * width + b.x0 + b.width - 1, y * width + b.x0 + b.width)
                } else {
                    let x = b.x0 + i;
                    let y = b.y0 + b.height - 1;
                    (y * width + x, (y + 1) * width + x)
                }
            };
            let span = if side == 0 { b.height } else { b.width };
            let mut run: Option<u32> = None;
            for i in 0..=span {
                let open = i < span && {
                    let (a, c) = pair(i);
                    self.local[a as usize] != 0 && self.local[c as usize] != 0
                };
                match (open, run) {
                    (true, None) => run = Some(i),
                    (false, Some(start)) => {
                        let (a, c) = pair(start);
                        portals.push((self.local[a as usize], self.local[c as usize]));
                        run = None;
                    }
                    _ => {}
                }
            }
        }
        self.portals[slot] = portals;
    }

    /// Region numbering, the union over every portal and the roots; returns (regions, portals).
    fn union(&mut self) -> (u32, u32) {
        let mut total = 0_u32;
        for (base, &count) in self.base.iter_mut().zip(&self.regions) {
            *base = total;
            total += u32::from(count);
        }
        let mut parent: Vec<u32> = (0..total).collect();
        let columns = self.grid.columns();
        let mut portals = 0_u32;
        for (slot, list) in self.portals.iter().enumerate() {
            let tile = u32::try_from(slot / 2).unwrap_or(u32::MAX);
            let neighbour = if slot % 2 == 0 {
                tile + 1
            } else {
                tile + columns
            };
            for &(here, there) in list {
                portals += 1;
                let a = find(&mut parent, self.base[tile as usize] + u32::from(here) - 1);
                let b = find(
                    &mut parent,
                    self.base[neighbour as usize] + u32::from(there) - 1,
                );
                if a != b {
                    let (low, high) = if a < b { (a, b) } else { (b, a) };
                    parent[high as usize] = low;
                }
            }
        }
        self.root = (0..total).map(|i| find(&mut parent, i)).collect();
        (total, portals)
    }
}

/// The 4-neighbours of `(x, y)` inside `b`.
fn four_neighbours(b: TileBounds, x: u32, y: u32) -> impl Iterator<Item = (u32, u32)> {
    let candidates = [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ];
    candidates
        .into_iter()
        .filter(move |&(nx, ny)| b.contains(nx, ny))
}

/// Union–find root of `i` with path halving.
fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let grand = parent[parent[i as usize] as usize];
        parent[i as usize] = grand;
        i = grand;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::components::ComponentLabels;
    use crate::fields::lattice::{FineLattice, WallMask};
    use crate::fields::FieldError;
    use sim_types::SimScalar;

    /// Whether two labelings induce the same partition of the lattice.
    fn same_partition(a: &[u32], b: &[u32]) -> bool {
        let mut a_to_b = std::collections::BTreeMap::new();
        let mut b_to_a = std::collections::BTreeMap::new();
        a.iter().zip(b).all(|(&x, &y)| {
            (x == 0) == (y == 0)
                && (x == 0
                    || (*a_to_b.entry(x).or_insert(y) == y && *b_to_a.entry(y).or_insert(x) == x))
        })
    }

    fn check(field: &WallDistanceField, labels: &TileComponents) -> bool {
        let oracle = ComponentLabels::build(field, labels.class());
        let n = u32::try_from(field.lattice().len()).unwrap_or(0);
        let a: Vec<u32> = (0..n).map(|i| oracle.label(i)).collect();
        let b: Vec<u32> = (0..n).map(|i| labels.component(i)).collect();
        same_partition(&a, &b)
    }

    /// Walls winding across tile borders: a column at x = 20 for y ≤ 25 and a row at y = 30
    /// for x ≤ 43, so the room `x < 20, y < 30` reaches the rest only through the gap
    /// `y = 26..=29` beside the column's end, and the top only past the row's end.
    fn winding() -> Result<WallMask, FieldError> {
        let lattice = FineLattice::with_points(50, 41)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..26 {
            mask.set(y * 50 + 20);
        }
        for x in 0..44 {
            mask.set(30 * 50 + x);
        }
        Ok(mask)
    }

    #[test]
    fn tile_labels_equal_the_flood_and_join_across_tiles() -> Result<(), FieldError> {
        let field = WallDistanceField::build(&winding()?);
        let class = RadiusClass::from_terrain_radius(SimScalar::ZERO)?;
        let (labels, work) = TileComponents::build(&field, class);
        assert!(check(&field, &labels));
        assert_eq!(work.point_visits, 50 * 41);
        assert_eq!(work.tiles, 12);
        // (0, 0) and (49, 0) are connected round both walls; (49, 40) too.
        assert_eq!(labels.component(0), labels.component(49));
        assert_eq!(labels.component(0), labels.component(40 * 50 + 49));
        assert_eq!(labels.component(20), 0);
        Ok(())
    }

    #[test]
    fn relabelling_dirty_tiles_follows_a_closed_gap() -> Result<(), FieldError> {
        let mask = winding()?;
        let field = WallDistanceField::build(&mask);
        let class = RadiusClass::from_terrain_radius(SimScalar::ZERO)?;
        let (mut labels, _) = TileComponents::build(&field, class);
        let mut closed = mask.clone();
        for y in 26..30 {
            closed.set(y * 50 + 20);
        }
        let new_field = WallDistanceField::build(&closed);
        let dirty = labels.grid().dirty_tiles(&mask, &closed, 2)?;
        let work = labels.relabel(&new_field, &dirty);
        assert!(work.tiles < 12);
        assert_eq!(work.point_visits, u64::from(work.tiles) * 256);
        assert!(check(&new_field, &labels));
        assert_ne!(labels.component(0), labels.component(49));
        Ok(())
    }

    #[test]
    fn a_dropped_portal_is_caught_by_the_oracle() -> Result<(), FieldError> {
        let field = WallDistanceField::build(&winding()?);
        let class = RadiusClass::from_terrain_radius(SimScalar::ZERO)?;
        let (mut labels, _) = TileComponents::build(&field, class);
        // Mutation: drop the portals joining tiles 0 and 4 (x < 16) to tiles 1 and 5, the
        // room's only way out, and redo the union.
        for slot in [0, 3, 8] {
            labels.portals[slot].clear();
        }
        labels.union();
        assert_ne!(labels.component(0), labels.component(49));
        assert!(
            !check(&field, &labels),
            "the mutation must change the partition"
        );
        Ok(())
    }

    #[test]
    fn snaps_match_the_flood_labels() -> Result<(), FieldError> {
        let field = WallDistanceField::build(&winding()?);
        let class = RadiusClass::from_terrain_radius(SimScalar::from_raw(1 << 30))?;
        let (labels, _) = TileComponents::build(&field, class);
        let oracle = ComponentLabels::build(&field, class);
        let lattice = field.lattice();
        for target in [(0, 0), (5, 9), (12, 3), (11, 11)] {
            let target = SimVec2::from_i32(target.0, target.1);
            for p in [0_u32, 49, 40 * 50 + 49, 35 * 50 + 10] {
                let ours = labels.nearest_in_component(labels.component(p), target);
                let theirs = oracle.nearest_in_component(oracle.label(p), target);
                assert_eq!(ours, theirs);
            }
            assert_eq!(
                labels.nearest_passable_near(target, 2),
                oracle.nearest_passable_near(target, 2)
            );
        }
        assert_eq!(labels.nearest_in_component(0, lattice.position(0)), None);
        Ok(())
    }
}
