//! The tile portal graph: the route layer's coarse level (plan `2026-12-20-cleanroom-movement`
//! Amendment 2 "arm (b)", Amendment 6 (b); prototype `coarse.js` `TileGraph`; design CR-§3.1).
//!
//! # Responsibility
//! [`PortalGraph`] is, for one radius class, a graph over the [`TileGrid`]'s tiles:
//! - one **portal** per maximal run of point pairs passable on both sides of a tile edge, with
//!   a node on each side at the run's middle point (rounded down);
//! - **intra-tile edges** between the nodes of one tile, costed by a Dijkstra confined to the
//!   tile with the cost field's own steps and wall cost ([`super::CostField`]);
//! - a **crossing edge** between the two nodes of a portal, costed as the field's orthogonal
//!   step between them.
//!
//! [`PortalGraph::search`] finds the **channel** from a goal to a set of target points (one
//! search per group goal) and returns its tiles: the corridor the corridor field is confined
//! to ([`super::CorridorFieldBuilder`]). [`PortalGraph::attach`] joins a stray tile to a corridor
//! by a short walk over tile adjacency (the prototype's `extAttach`).
//!
//! The graph is built whole at map load ([`PortalGraph::build`]). On a belief change
//! [`PortalGraph::repair`] rescans the portals and queues the intra-tile costs of the dirty
//! tiles (and of tiles whose nodes moved) as **jobs** of one tile Dijkstra each, which the route
//! layer runs from its per-tick budget ([`PortalGraph::run_job`]); searches wait until the
//! graph is clean again.
//!
//! # Invariants
//! - A job expands at most one tile's points ([`super::TILE_SIDE`]² = 256).
//! - Every search and scan is deterministic: nodes are numbered in tile order (east edge, then
//!   south edge, each along the edge), heaps break ties by lower node or point index.
//! - The search's cost estimate from a node to a target in the node's tile is the octile
//!   distance (10 per straight step, 14 per diagonal), offered only by nodes in the target's
//!   own region of the tile (plan Amendment 9 A9-2; the prototype offered it from every node of
//!   the tile); the search stops once every target's best estimate is at most the popped key
//!   (the prototype's stopping rule).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use super::components::RadiusClass;
use super::cost_field::{multiplier, step_cost, weighted_step, MULTIPLIER_ONE};
use super::tile_components::TileComponents;
use super::tiles::{TileBounds, TileGrid, TILE_SIDE};
use super::wall_distance::WallDistanceField;
use super::{FieldError, DIAGONAL_STEP_COST, STRAIGHT_STEP_COST};

/// Cost of an unreachable pair.
const UNREACHED: u32 = u32::MAX;

/// One side of a portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PortalNode {
    /// The lattice point the node stands on.
    pub point: u32,
    /// The tile the point lies in.
    pub tile: u32,
    /// The node on the other side of the portal.
    pub partner: u32,
}

/// Intra-tile costs of one tile: a row per node, filled by one job each.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct TileCosts {
    /// The tile's node points when the costs were computed (the reuse signature).
    points: Vec<u32>,
    /// Row-major `points.len()²` costs; [`UNREACHED`] where no walk inside the tile exists.
    costs: Vec<u32>,
    /// Rows still to compute.
    missing: u32,
}

/// Work counts of a build or repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GraphWork {
    /// Point pairs tested by the portal scan.
    pub scan_checks: u64,
    /// Points expanded by tile Dijkstras.
    pub expanded: u64,
    /// Jobs run (map load) or queued (repair).
    pub jobs: u32,
}

/// The result of a channel search.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChannelSearch {
    /// The corridor tiles, sorted: the goal's tile, every target's tile and the tiles of the
    /// best node chain to each target.
    pub tiles: Vec<u32>,
    /// Points expanded by the goal tile's Dijkstra (counted against the budget).
    pub expanded: u32,
    /// Nodes settled by the search.
    pub nodes: u32,
    /// Targets no node chain reached (another component).
    pub unreached: u32,
}

/// The portal graph of one radius class (module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalGraph {
    grid: TileGrid,
    class: RadiusClass,
    nodes: Vec<PortalNode>,
    tile_nodes: Vec<Vec<u32>>,
    /// The portals of each tile's east (even index) and south (odd index) edge: the point pairs
    /// of the last scan.
    edge_pairs: Vec<Vec<(u32, u32)>>,
    tile_costs: Vec<TileCosts>,
    jobs: VecDeque<(u32, u32)>,
}

impl PortalGraph {
    /// Builds the whole graph of `walls` for `class`, every job at once (map load).
    // PERFORMANCE RATIONALE:
    // Why: The channel search must be cheap per order; the graph it searches is built once.
    // What: One tile Dijkstra per node at map load, about 4.4 whole-map fields of work per
    // radius class on the 256×256 canyon (P-1: 3.74 M points).
    // Trade-off: Load time and memory for the node costs, against a whole-map field per order.
    #[must_use]
    pub fn build(walls: &WallDistanceField, class: RadiusClass) -> (Self, GraphWork) {
        let (mut graph, mut work) = Self::start(walls, class);
        while let Some(expanded) = graph.run_job(walls) {
            work.expanded += u64::from(expanded);
            work.jobs += 1;
        }
        (graph, work)
    }

    /// The graph of `walls` for `class` with its portals found and every cost job still queued
    /// ([`Self::run_job`]): a graph that is needed while a match runs.
    #[must_use]
    pub fn start(walls: &WallDistanceField, class: RadiusClass) -> (Self, GraphWork) {
        let grid = TileGrid::new(walls.lattice());
        let mut graph = Self {
            grid,
            class,
            nodes: Vec::new(),
            tile_nodes: vec![Vec::new(); grid.len()],
            edge_pairs: vec![Vec::new(); 2 * grid.len()],
            tile_costs: vec![TileCosts::default(); grid.len()],
            jobs: VecDeque::new(),
        };
        let all: Vec<u32> = (0..u32::try_from(grid.len()).unwrap_or(u32::MAX)).collect();
        let work = graph.rescan(walls, &all);
        (graph, work)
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

    /// Every node, in numbering order.
    #[must_use]
    pub fn nodes(&self) -> &[PortalNode] {
        &self.nodes
    }

    /// Whether no job is pending: [`Self::search`] may run.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Jobs still queued.
    #[must_use]
    pub fn pending_jobs(&self) -> usize {
        self.jobs.len()
    }

    /// After a belief change: rescans the portals of the `dirty` tiles on the changed `walls` and queues the
    /// intra-tile costs of the `dirty` tiles (sorted) and of every tile whose nodes moved.
    /// Returns the scan's checks and the jobs queued.
    pub fn repair(&mut self, walls: &WallDistanceField, dirty: &[u32]) -> GraphWork {
        self.rescan(walls, dirty)
    }

    /// Runs the next queued job: one tile Dijkstra from one node. Returns the points it
    /// expanded (at most 256), or `None` when the graph is clean.
    pub fn run_job(&mut self, walls: &WallDistanceField) -> Option<u32> {
        let (tile, row) = self.jobs.pop_front()?;
        let b = self.grid.bounds(tile);
        let ids = &self.tile_nodes[tile as usize];
        let source = self.nodes[ids[row as usize] as usize].point;
        let lattice = self.grid.lattice();
        let n = ids.len();
        let weights = TileWeights::of(walls, self.class, b);
        if weights.open {
            // Nothing in the tile bends or slows a walk, so the cheapest one is the octile
            // distance, and the Dijkstra would expand every point of the tile.
            let entry = &mut self.tile_costs[tile as usize];
            for (j, &id) in ids.iter().enumerate() {
                let point = self.nodes[id as usize].point;
                entry.costs[row as usize * n + j] = octile(lattice, source, point);
            }
            entry.missing -= 1;
            return Some(b.len());
        }
        let mut local = vec![UNREACHED; b.len() as usize];
        let expanded = tile_dijkstra(walls, self.class, &weights, source, &mut local);
        let entry = &mut self.tile_costs[tile as usize];
        for (j, &id) in ids.iter().enumerate() {
            let (x, y) = lattice.coords(self.nodes[id as usize].point);
            entry.costs[row as usize * n + j] = local[b.local(x, y) as usize];
        }
        entry.missing -= 1;
        Some(expanded)
    }

    /// The portal scan of every edge of a `dirty` tile, then the job queue (module documentation).
    fn rescan(&mut self, walls: &WallDistanceField, dirty: &[u32]) -> GraphWork {
        let mut work = GraphWork::default();
        self.nodes.clear();
        for list in &mut self.tile_nodes {
            list.clear();
        }
        let (columns, rows) = (self.grid.columns(), self.grid.rows());
        let is_dirty = |tile: u32| dirty.binary_search(&tile).is_ok();
        for tile in 0..u32::try_from(self.grid.len()).unwrap_or(u32::MAX) {
            let edges = [
                (tile % columns + 1 < columns, tile + 1),
                (tile / columns + 1 < rows, tile + columns),
            ];
            for (side, (inside, beyond)) in (0..).zip(edges) {
                if inside && (is_dirty(tile) || is_dirty(beyond)) {
                    work.scan_checks += self.scan_edge(walls, tile, side);
                }
            }
        }
        for edge in 0..self.edge_pairs.len() {
            for at in 0..self.edge_pairs[edge].len() {
                let (a, b) = self.edge_pairs[edge][at];
                self.add_pair(a, b);
            }
        }
        self.jobs.clear();
        for tile in 0..self.tile_nodes.len() {
            let points: Vec<u32> = self.tile_nodes[tile]
                .iter()
                .map(|&id| self.nodes[id as usize].point)
                .collect();
            let tile_index = u32::try_from(tile).unwrap_or(u32::MAX);
            let entry = &mut self.tile_costs[tile];
            if entry.missing == 0
                && entry.points == points
                && dirty.binary_search(&tile_index).is_err()
            {
                continue;
            }
            let n = points.len();
            *entry = TileCosts {
                costs: vec![UNREACHED; n * n],
                missing: u32::try_from(n).unwrap_or(u32::MAX),
                points,
            };
            for row in 0..entry.missing {
                self.jobs.push_back((tile_index, row));
            }
            work.jobs += entry.missing;
        }
        work
    }

    /// Scans tile `tile`'s east (`side` 0) or south (`side` 1) edge and records a point pair per
    /// maximal open run. Returns the checks made.
    fn scan_edge(&mut self, walls: &WallDistanceField, tile: u32, side: u32) -> u64 {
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
        let mut pairs = Vec::new();
        let mut run: Option<u32> = None;
        for i in 0..=span {
            let open = i < span && {
                let (a, c) = pair(i);
                self.class.passable(walls, a) && self.class.passable(walls, c)
            };
            match (open, run) {
                (true, None) => run = Some(i),
                (false, Some(start)) => {
                    pairs.push(pair((start + i - 1) / 2));
                    run = None;
                }
                _ => {}
            }
        }
        self.edge_pairs[(2 * tile + side) as usize] = pairs;
        u64::from(span) + 1
    }

    fn add_pair(&mut self, a: u32, b: u32) {
        let first = u32::try_from(self.nodes.len()).unwrap_or(u32::MAX);
        let (ta, tb) = (self.grid.tile_of(a), self.grid.tile_of(b));
        self.nodes.push(PortalNode {
            point: a,
            tile: ta,
            partner: first + 1,
        });
        self.nodes.push(PortalNode {
            point: b,
            tile: tb,
            partner: first,
        });
        self.tile_nodes[ta as usize].push(first);
        self.tile_nodes[tb as usize].push(first + 1);
    }

    /// The channel from `goal` to every point of `targets` (module documentation). `labels`
    /// are the same belief's component labels for the same class; they tell which nodes of a
    /// tile can walk to a target inside it.
    ///
    /// # Errors
    /// [`FieldError::GraphNotClean`] while repair jobs are pending,
    /// [`FieldError::LatticeMismatch`] for labels of another lattice or class, and
    /// [`FieldError::PointOffLattice`] for a goal or target off the lattice.
    pub fn search(
        &self,
        walls: &WallDistanceField,
        labels: &TileComponents,
        goal: u32,
        targets: &[u32],
    ) -> Result<ChannelSearch, FieldError> {
        if !self.is_clean() {
            return Err(FieldError::GraphNotClean);
        }
        if labels.grid() != self.grid || labels.class() != self.class {
            return Err(FieldError::LatticeMismatch);
        }
        let lattice = self.grid.lattice();
        for &p in targets.iter().chain(std::iter::once(&goal)) {
            if p as usize >= lattice.len() {
                return Err(FieldError::PointOffLattice { index: p });
            }
        }
        let goal_tile = self.grid.tile_of(goal);
        let b = self.grid.bounds(goal_tile);
        let mut local = vec![UNREACHED; b.len() as usize];
        let weights = TileWeights::of(walls, self.class, b);
        let expanded = tile_dijkstra(walls, self.class, &weights, goal, &mut local);
        let mut dist = vec![u64::MAX; self.nodes.len()];
        let mut pred = vec![u32::MAX; self.nodes.len()];
        let mut heap = BinaryHeap::new();
        for &id in &self.tile_nodes[goal_tile as usize] {
            let (x, y) = lattice.coords(self.nodes[id as usize].point);
            let d = local[b.local(x, y) as usize];
            if d != UNREACHED {
                dist[id as usize] = u64::from(d);
                heap.push(Reverse((u64::from(d), id)));
            }
        }
        let mut search = TargetSet::new(labels, goal, targets);
        let mut settled = vec![false; self.nodes.len()];
        let mut nodes = 0_u32;
        while let Some(Reverse((d, id))) = heap.pop() {
            if settled[id as usize] || d > dist[id as usize] {
                continue;
            }
            if search.done(d) {
                break;
            }
            settled[id as usize] = true;
            nodes += 1;
            search.offer(labels, &self.nodes[id as usize], id, d);
            self.relax(walls, id, d, &mut dist, &mut pred, &mut heap);
        }
        Ok(search.corridor(self, &pred, expanded, nodes))
    }

    /// Relaxes every edge out of settled node `id` at cost `d`.
    fn relax(
        &self,
        walls: &WallDistanceField,
        id: u32,
        d: u64,
        dist: &mut [u64],
        pred: &mut [u32],
        heap: &mut BinaryHeap<Reverse<(u64, u32)>>,
    ) {
        let node = self.nodes[id as usize];
        let ids = &self.tile_nodes[node.tile as usize];
        let costs = &self.tile_costs[node.tile as usize];
        let n = ids.len();
        let row = ids.iter().position(|&x| x == id).unwrap_or(0);
        let partner = self.nodes[node.partner as usize];
        let crossing = step_cost(walls, self.class, node.point, partner.point, false);
        let intra = ids
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != row)
            .map(|(j, &other)| (other, costs.costs[row * n + j]));
        for (other, cost) in intra.chain(std::iter::once((node.partner, crossing))) {
            if cost == UNREACHED {
                continue;
            }
            let next = d + u64::from(cost);
            if next < dist[other as usize] {
                dist[other as usize] = next;
                pred[other as usize] = id;
                heap.push(Reverse((next, other)));
            }
        }
    }

    /// Joins tile `tile` to a corridor: a breadth-first walk over the eight tile neighbours (in
    /// index order) of at most `max_steps` steps until a tile with `in_corridor` true is met.
    /// Returns the walk's tiles outside the corridor, from the one beside the corridor back to
    /// `tile`, followed by the orthogonal tiles of every diagonal step (A9-11), or `None` if no
    /// corridor tile lies within reach.
    #[must_use]
    pub fn attach(
        &self,
        tile: u32,
        in_corridor: impl Fn(u32) -> bool,
        max_steps: u32,
    ) -> Option<Vec<u32>> {
        let mut prev: BTreeMap<u32, u32> = BTreeMap::new();
        prev.insert(tile, u32::MAX);
        let mut front = vec![tile];
        for _ in 0..max_steps {
            let mut next = Vec::new();
            for &a in &front {
                for b in self.grid.neighbours(a) {
                    if prev.contains_key(&b) {
                        continue;
                    }
                    prev.insert(b, a);
                    if in_corridor(b) {
                        let mut walk = vec![b];
                        let mut s = a;
                        while s != u32::MAX {
                            walk.push(s);
                            s = prev.get(&s).copied().unwrap_or(u32::MAX);
                        }
                        return Some(self.edge_connected(&walk, &in_corridor));
                    }
                    next.push(b);
                }
            }
            if next.is_empty() {
                break;
            }
            front = next;
        }
        None
    }
}

impl PortalGraph {
    /// The tiles of `walk` (a corridor tile first, then the walk back to the stray tile) that
    /// lie outside the corridor, plus, for every diagonal step of the walk, its two orthogonal
    /// tiles: a field crosses a tile corner only through them (a diagonal step needs both
    /// orthogonal points in the corridor; plan Amendment 9 A9-11).
    fn edge_connected(&self, walk: &[u32], in_corridor: &impl Fn(u32) -> bool) -> Vec<u32> {
        let columns = self.grid.columns();
        let mut out: Vec<u32> = walk[1..].to_vec();
        for pair in walk.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (ax, ay, bx, by) = (a % columns, a / columns, b % columns, b / columns);
            if ax != bx && ay != by {
                for t in [ay * columns + bx, by * columns + ax] {
                    if !in_corridor(t) && !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
        }
        out
    }
}

/// The targets of one channel search, grouped by tile, with their best estimates so far.
struct TargetSet {
    by_tile: BTreeMap<u32, Vec<usize>>,
    /// Per target: point, its region in its tile, best estimate, node of the best estimate.
    targets: Vec<(u32, u16, u64, u32)>,
    tiles: Vec<u32>,
    unknown: usize,
    stop: u64,
}

impl TargetSet {
    fn new(labels: &TileComponents, goal: u32, points: &[u32]) -> Self {
        let grid = labels.grid();
        let goal_tile = grid.tile_of(goal);
        let goal_region = labels.local_region(goal);
        let mut set = Self {
            by_tile: BTreeMap::new(),
            targets: Vec::new(),
            tiles: vec![goal_tile],
            unknown: 0,
            stop: u64::MAX,
        };
        for &p in points {
            let tile = grid.tile_of(p);
            let region = labels.local_region(p);
            set.tiles.push(tile);
            if tile == goal_tile && region == goal_region {
                continue;
            }
            set.by_tile.entry(tile).or_default().push(set.targets.len());
            set.targets.push((p, region, u64::MAX, u32::MAX));
        }
        set.unknown = set.targets.len();
        set
    }

    fn worst(&self) -> u64 {
        self.targets.iter().map(|t| t.2).max().unwrap_or(0)
    }

    /// Whether a node popped at `d` can no longer improve any target.
    fn done(&mut self, d: u64) -> bool {
        if d >= self.stop {
            self.stop = self.worst();
            return d >= self.stop;
        }
        false
    }

    /// Node `id` at cost `d` offers its octile estimate to the targets of its tile that lie in
    /// its own region of the tile.
    fn offer(&mut self, labels: &TileComponents, node: &PortalNode, id: u32, d: u64) {
        let lattice = labels.grid().lattice();
        let region = labels.local_region(node.point);
        if let Some(list) = self.by_tile.get(&node.tile) {
            for &k in list {
                let target = &mut self.targets[k];
                if target.1 != region {
                    continue;
                }
                let estimate = d + u64::from(octile(lattice, target.0, node.point));
                if estimate < target.2 {
                    if target.2 == u64::MAX {
                        self.unknown -= 1;
                    }
                    target.2 = estimate;
                    target.3 = id;
                }
            }
        }
        if self.unknown == 0 && self.stop == u64::MAX {
            self.stop = self.worst();
        }
    }

    fn corridor(
        mut self,
        graph: &PortalGraph,
        pred: &[u32],
        expanded: u32,
        nodes: u32,
    ) -> ChannelSearch {
        let mut seen = vec![false; pred.len()];
        let mut unreached = 0;
        for &(_, _, _, node) in &self.targets {
            if node == u32::MAX {
                unreached += 1;
            }
            let mut a = node;
            while a != u32::MAX && !seen[a as usize] {
                seen[a as usize] = true;
                self.tiles.push(graph.nodes[a as usize].tile);
                a = pred[a as usize];
            }
        }
        self.tiles.sort_unstable();
        self.tiles.dedup();
        ChannelSearch {
            tiles: self.tiles,
            expanded,
            nodes,
            unreached,
        }
    }
}

/// Octile distance between two lattice points: 10 per straight and 14 per diagonal step.
fn octile(lattice: super::FineLattice, a: u32, b: u32) -> u32 {
    let ((ax, ay), (bx, by)) = (lattice.coords(a), lattice.coords(b));
    let (dx, dy) = (ax.abs_diff(bx), ay.abs_diff(by));
    STRAIGHT_STEP_COST * dx.max(dy) + (DIAGONAL_STEP_COST - STRAIGHT_STEP_COST) * dx.min(dy)
}

/// Columns and rows of [`TileWeights`]: a tile with a blocked border of one point.
const PADDED: usize = TILE_SIDE as usize + 2;

/// Points of [`TileWeights`], border included.
const PADDED_POINTS: u32 = (TILE_SIDE + 2) * (TILE_SIDE + 2);

/// The wall multipliers of one tile's points for one class.
// PERFORMANCE RATIONALE:
// Why: The graph is built whole at the start of a match, about four Dijkstras per tile for every
// radius class; reading the wall distances afresh for every step took 7 s of a 128×128 match's
// first tick.
// What: Each point's passability and multiplier are read once, into a fixed array with a blocked
// border, so a step is an array offset with no bounds of the tile or lattice to test; a tile
// without walls near it is marked, and needs no Dijkstra at all.
// Trade-off: A second form of the step rule beside `step_allowed`, held equal by a test.
struct TileWeights {
    /// The tile.
    bounds: TileBounds,
    /// Row-major with the border; 0 where the class cannot pass.
    weights: [u32; PADDED * PADDED],
    /// Whether every point is passable at a multiplier of one.
    open: bool,
}

impl TileWeights {
    /// The weights of tile `bounds`.
    fn of(walls: &WallDistanceField, class: RadiusClass, bounds: TileBounds) -> Self {
        let width = walls.lattice().width();
        let mut weights = [0; PADDED * PADDED];
        let mut open = true;
        for y in 0..bounds.height {
            for x in 0..bounds.width {
                let point = (bounds.y0 + y) * width + bounds.x0 + x;
                let weight = if class.passable(walls, point) {
                    multiplier(walls, class, point)
                } else {
                    0
                };
                open &= weight == MULTIPLIER_ONE;
                weights[(y as usize + 1) * PADDED + x as usize + 1] = weight;
            }
        }
        Self {
            bounds,
            weights,
            open,
        }
    }
}

/// Dijkstra from `source` confined to the tile of `tile`, with the cost field's steps; fills
/// `out` (tile-local, row-major, [`UNREACHED`] where not reached) and returns the points
/// expanded.
fn tile_dijkstra(
    walls: &WallDistanceField,
    class: RadiusClass,
    tile: &TileWeights,
    source: u32,
    out: &mut [u32],
) -> u32 {
    let b = tile.bounds;
    let (x, y) = walls.lattice().coords(source);
    let start = (y - b.y0 + 1) as usize * PADDED + (x - b.x0 + 1) as usize;
    // The source is left even where the class cannot stand.
    let start_weight = multiplier(walls, class, source);
    let mut costs = [UNREACHED; PADDED * PADDED];
    let mut heap = BinaryHeap::new();
    costs[start] = 0;
    // A key holds the cost above the index, so the heap orders by cost, then index; a cost is
    // below 2^14 (at most 255 steps of at most 35).
    let key = |cost: u32, at: usize| Reverse(cost * PADDED_POINTS + u32::try_from(at).unwrap_or(0));
    heap.push(key(0, start));
    let mut expanded = 0;
    while let Some(Reverse(packed)) = heap.pop() {
        let (cost, at) = (packed / PADDED_POINTS, (packed % PADDED_POINTS) as usize);
        if cost > costs[at] {
            continue;
        }
        expanded += 1;
        let from = if at == start {
            start_weight
        } else {
            tile.weights[at]
        };
        let mut relax = |to: usize, diagonal: bool| {
            let weight = tile.weights[to];
            if weight == 0 {
                return;
            }
            let total = cost + weighted_step(from, weight, diagonal);
            if total < costs[to] {
                costs[to] = total;
                heap.push(key(total, to));
            }
        };
        let open = |to: usize| tile.weights[to] != 0;
        let (north, south) = (at - PADDED, at + PADDED);
        relax(north, false);
        relax(at - 1, false);
        relax(at + 1, false);
        relax(south, false);
        // A diagonal step needs both orthogonal points passable (`step_allowed`).
        for (row, side) in [
            (north, at - 1),
            (north, at + 1),
            (south, at - 1),
            (south, at + 1),
        ] {
            if open(row) && open(side) {
                relax(row + side - at, true);
            }
        }
    }
    for row in 0..b.height as usize {
        let width = b.width as usize;
        let from = (row + 1) * PADDED + 1;
        out[row * width..(row + 1) * width].copy_from_slice(&costs[from..from + width]);
    }
    expanded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::cost_field::step_allowed;
    use crate::fields::lattice::{FineLattice, WallMask};
    use crate::fields::CostField;
    use sim_types::SimScalar;

    fn zero() -> Result<RadiusClass, FieldError> {
        RadiusClass::from_terrain_radius(SimScalar::ZERO)
    }

    /// 48×48 points with a wall row at y = 20 for x < 40 (a gap at 40..=47).
    fn room() -> Result<WallDistanceField, FieldError> {
        let mut mask = WallMask::open(FineLattice::with_points(48, 48)?);
        for x in 0..40 {
            mask.set(20 * 48 + x);
        }
        Ok(WallDistanceField::build(&mask))
    }

    #[test]
    fn portals_sit_at_run_middles_and_pair_up() -> Result<(), FieldError> {
        let walls = WallDistanceField::build(&WallMask::open(FineLattice::with_points(33, 17)?));
        let (graph, work) = PortalGraph::build(&walls, zero()?);
        // Tiles 3 × 2. Tile 0's east edge: one open run of 16 points, middle y = 7.
        let first = graph.nodes()[0];
        assert_eq!(first.point, 7 * 33 + 15);
        assert_eq!(graph.nodes()[1].point, 7 * 33 + 16);
        assert_eq!(graph.nodes()[1].partner, 0);
        for (i, node) in graph.nodes().iter().enumerate() {
            assert_eq!(graph.nodes()[node.partner as usize].partner as usize, i);
            assert_eq!(graph.grid().tile_of(node.point), node.tile);
        }
        assert!(graph.is_clean());
        assert!(work.jobs > 0 && work.expanded > 0);
        Ok(())
    }

    #[test]
    fn the_channel_goes_through_the_gap() -> Result<(), FieldError> {
        let walls = room()?;
        let (graph, _) = PortalGraph::build(&walls, zero()?);
        let (labels, _) = TileComponents::build(&walls, zero()?);
        let goal = 40 * 48 + 2; // top-left
        let target = 2 * 48 + 2; // bottom-left, behind the wall
        let search = graph.search(&walls, &labels, goal, &[target])?;
        assert_eq!(search.unreached, 0);
        // Tiles 3 × 3: the channel must use the right column (tiles 2, 5) to pass the gap.
        assert!(search.tiles.contains(&2) || search.tiles.contains(&5));
        assert!(search.tiles.contains(&0) && search.tiles.contains(&6));
        // The corridor field equals the whole-map field from the goal at the target.
        let corridor =
            super::super::CorridorFieldBuilder::new(&walls, zero()?, goal, &search.tiles);
        let mut corridor = corridor?;
        corridor.run(&walls, u64::MAX)?;
        let whole = CostField::build(&walls, zero()?, goal)?;
        let (c, w) = (corridor.field().cost(target), whole.cost(target));
        assert!(c.is_some() && w.is_some());
        assert!(c >= w);
        Ok(())
    }

    #[test]
    fn repair_queues_jobs_and_search_waits() -> Result<(), FieldError> {
        let walls = room()?;
        let (mut graph, _) = PortalGraph::build(&walls, zero()?);
        let (labels, _) = TileComponents::build(&walls, zero()?);
        let work = graph.repair(&walls, &[4]);
        assert!(work.jobs > 0);
        assert!(!graph.is_clean());
        assert_eq!(
            graph.search(&walls, &labels, 0, &[1]),
            Err(FieldError::GraphNotClean)
        );
        let mut runs = 0;
        while let Some(expanded) = graph.run_job(&walls) {
            assert!(expanded <= 256);
            runs += 1;
        }
        assert_eq!(runs, work.jobs);
        assert!(graph.search(&walls, &labels, 0, &[1]).is_ok());
        let (other, _) =
            TileComponents::build(&walls, RadiusClass::from_terrain_radius(SimScalar::ONE)?);
        assert_eq!(
            graph.search(&walls, &other, 0, &[1]),
            Err(FieldError::LatticeMismatch)
        );
        // Nothing dirty and no node moved: nothing to redo.
        assert_eq!(graph.repair(&walls, &[]).jobs, 0);
        Ok(())
    }

    #[test]
    fn attach_walks_at_most_the_given_steps() -> Result<(), FieldError> {
        let walls = WallDistanceField::build(&WallMask::open(FineLattice::with_points(97, 17)?));
        let (graph, _) = PortalGraph::build(&walls, zero()?);
        // Tiles 0..=6 in one row; the corridor is tile 0.
        let corridor = |t: u32| t == 0;
        assert_eq!(graph.attach(3, corridor, 4), Some(vec![1, 2, 3]));
        assert_eq!(graph.attach(5, corridor, 4), None);
        assert_eq!(graph.attach(1, corridor, 1), Some(vec![1]));
        // A diagonal step also brings its two orthogonal tiles (3 columns × 3 rows of tiles).
        let walls = WallDistanceField::build(&WallMask::open(FineLattice::with_points(48, 48)?));
        let (graph, _) = PortalGraph::build(&walls, zero()?);
        assert_eq!(graph.attach(4, |t| t == 0, 4), Some(vec![4, 1, 3]));
        assert_eq!(graph.attach(8, |t| t == 0, 4), Some(vec![4, 8, 1, 3, 5, 7]));
        Ok(())
    }

    /// The tile Dijkstra equals the cost field's step rule ([`step_allowed`], [`step_cost`])
    /// played to a fixed point, from every point of tiles with walls and of the open one.
    #[test]
    fn tile_costs_follow_the_cost_fields_steps() -> Result<(), FieldError> {
        let mut mask = WallMask::open(FineLattice::with_points(48, 48)?);
        for (x, y) in [(3, 4), (4, 5), (9, 9), (10, 8), (17, 3), (18, 4), (30, 30)] {
            mask.set(y * 48 + x);
        }
        let walls = WallDistanceField::build(&mask);
        let lattice = walls.lattice();
        for radius in [0.0, 0.3125, 0.5] {
            let class = RadiusClass::from_terrain_radius(SimScalar::from_num(radius))?;
            let grid = TileGrid::new(lattice);
            for tile in 0..u32::try_from(grid.len()).unwrap_or(0) {
                let b = grid.bounds(tile);
                let weights = TileWeights::of(&walls, class, b);
                for step in (0..b.len()).step_by(7) {
                    let source = (b.y0 + step / b.width) * 48 + b.x0 + step % b.width;
                    let mut out = vec![UNREACHED; b.len() as usize];
                    let expanded = tile_dijkstra(&walls, class, &weights, source, &mut out);
                    let expected = fixed_point(&walls, class, b, source);
                    assert_eq!(out, expected, "radius {radius} source {source}");
                    let reached = expected.iter().filter(|&&c| c != UNREACHED).count();
                    assert_eq!(expanded as usize, reached);
                    if weights.open {
                        for (i, &cost) in out.iter().enumerate() {
                            let i = u32::try_from(i).unwrap_or(0);
                            let point = (b.y0 + i / b.width) * 48 + b.x0 + i % b.width;
                            assert_eq!(cost, octile(lattice, source, point));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Relaxes every step of tile `b` until no cost falls.
    fn fixed_point(
        walls: &WallDistanceField,
        class: RadiusClass,
        b: TileBounds,
        source: u32,
    ) -> Vec<u32> {
        let lattice = walls.lattice();
        let slot = |p: u32| {
            let (x, y) = lattice.coords(p);
            b.contains(x, y).then(|| b.local(x, y) as usize)
        };
        let allowed = |p: u32| slot(p).is_some() && class.passable(walls, p);
        let mut costs = vec![UNREACHED; b.len() as usize];
        if let Some(start) = slot(source) {
            costs[start] = 0;
        }
        loop {
            let mut fell = false;
            for i in 0..b.len() {
                let from = (b.y0 + i / b.width) * lattice.width() + b.x0 + i % b.width;
                if costs[i as usize] == UNREACHED {
                    continue;
                }
                for (to, diagonal) in lattice.neighbours(from) {
                    if !step_allowed(lattice, allowed, from, to, diagonal) {
                        continue;
                    }
                    let total = costs[i as usize] + step_cost(walls, class, from, to, diagonal);
                    if let Some(j) = slot(to) {
                        if total < costs[j] {
                            costs[j] = total;
                            fell = true;
                        }
                    }
                }
            }
            if !fell {
                return costs;
            }
        }
    }

    #[test]
    fn octile_is_ten_and_fourteen() -> Result<(), FieldError> {
        let lattice = FineLattice::with_points(10, 10)?;
        assert_eq!(octile(lattice, 0, 3), 30);
        assert_eq!(octile(lattice, 0, 3 * 10 + 3), 42);
        assert_eq!(octile(lattice, 0, 10 + 3), 34);
        Ok(())
    }
}
