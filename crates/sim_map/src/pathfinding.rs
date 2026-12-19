//! The pathfinder: routes on the navigation mesh, and the hashed clearance field.
//!
//! [`Pathfinder`] owns the map's triangle navigation mesh ([`crate::navmesh`]) and answers every
//! route question of the simulation from it (plan `2026-11-09-sc2-pathfinding`, D-4 to D-7,
//! `StarCraft` II's reported design): triangle A* with each triangle's width for the unit's own
//! radius, the radius funnel, and one segment predicate shared by routes and movement. It
//! rebuilds the mesh whenever structures change, together with the clearance field.
//!
//! # Clearance model
//! The clearance field answers one question for each cell: how large a disc can stand somewhere
//! inside this cell without overlapping a wall? Walls are blocked cells, cliff edges, the map
//! border, the foot of every diagonal cut (plan `2026-12-02-diagonal-cliff-walkability` D-4,
//! marked at the cut cell's centre, the one lattice point of the foot that is not a cell corner)
//! and the toe of every convex bevel (the same plan's Amendment 3, D-4′). The answer is a
//! Euclidean distance field over the half-cell lattice, so it is symmetric: it cannot depend on
//! which side of a unit a wall lies, and mirroring a map mirrors its clearance. Routes no longer
//! read it; it is part of the simulation's checksum and of the map tools' diagnostics.
//!
//! A toe's ends `B` and `L` and its corner `C` are lattice points on cliff edges, already marked,
//! but the nearest point of a bevel's triangle to a lattice point can lie inside the toe, between
//! lattice points. By Lemma L-3 that happens only for the points `p_j = C − j·(dx, dy)/2`
//! (`j ≥ 1`) on the diagonal through `C`, which lie `(2j − 1)/(2√2)` cells from the toe's
//! midpoint: `8·(2j − 1)²` squared eighths. Each such point carries that value as a **cap**, and
//! a cell's clearance takes the smaller of a point's distance and its cap. The caps are terrain
//! only, so both fields use them.
//!
//! # Invariants
//! - `clearance_at` is zero on every cell no unit may enter; a cell cut by a structure's contour
//!   may report zero although a disc reaches into it. Structures are rasterised conservatively
//!   (plan `2026-11-18-contour-footprints` D-6): the field can only underestimate beside a
//!   chamfer, never claim a disc that does not fit, and a full-box shape marks exactly its cells.
//! - The mesh and the clearance field always describe the same map state, and `nav_version`
//!   changes whenever either is rebuilt.
//! - The diagonal cuts and the convex bevels (plan `2026-12-02-diagonal-cliff-walkability` D-1,
//!   Amendment 3 D-1′) are built once from the terrain, as the lane cuts are.
//! - The lane cuts (plan `2026-11-10-group-routing`, D-2) are built once from the terrain and
//!   kept across structure rebuilds; `K`, the most cuts any mesh edge crosses, is recomputed
//!   with every mesh.
//! - **One mesh per terrain class** (plan `2026-12-10-cliff-walkers-and-jumpers` D-3): the
//!   pathfinder holds a mesh for [`TerrainClass::GROUND`] and for every class it was built with
//!   ([`Pathfinder::with_classes`]), sorted by step, all rebuilt together with the clearance
//!   fields; `nav_version` bumps once per rebuild. Every query selects its request's class's mesh,
//!   and a class the pathfinder holds no mesh for is [`MapError::UnknownTerrainClass`] where the
//!   query returns a `Result`, never another class's answer. The clearance fields and the lane cuts
//!   stay ground-only: no route reads the clearance, and cliff-class movers join no ground lane.
//!   The clearance early-out of [`Pathfinder::is_clear_within_in`] holds for every class, because
//!   a class's blocking edges lie on lines that block ground too: a class only turns walls into
//!   seams and closed clip triangles into open ones.
//! - Every route of one pathfinder shares its [`CornerRule`] ([`Pathfinder::set_corner_rule`];
//!   `Uniform` by default, so a caller that does not opt in routes with the uniform corner margin).

use crate::diagonal::{BevelCorners, DiagonalCut};
use crate::error::{MapError, Result};
use crate::grid::{GameMap, PlacedStructure};
use crate::navmesh::lanes::{LaneCuts, LaneWord};
use crate::navmesh::search::{LaneRestriction, MeshRoute, MeshSearch};
use crate::navmesh::segment::{WallContact, WallSegment};
use crate::navmesh::shadow::{SearchShadow, ShadowReport};
use crate::navmesh::{self, NavMesh};
use crate::traversal::TerrainClass;
use crate::vision::PlayerVisionMap;
use sim_types::{SimScalar, SimVec2};

/// Safety margin added to unit radius when rounding obstacle corners.
pub const CORNER_SAFETY_MARGIN: SimScalar = SimScalar::from_raw(214_748_365); // ~0.05 in Q32.32 (0.05 * 2^32)

/// How far a route keeps from the corners it rounds (plan `2026-11-28-unified-crowd-horizon` §24,
/// rule `D-H8`). Every route of a pathfinder shares its rule ([`Pathfinder::set_corner_rule`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerRule {
    /// Every corner is rounded at `r + CORNER_SAFETY_MARGIN` (the radius funnel's own margin;
    /// the default, and the rule of the `Solver` and `Legacy` pipelines).
    #[default]
    Uniform,
    /// `D-H8`: after the pull, each corner with open space on the far side of the route is rounded
    /// at `r + m`, `m = min(r · per_radius_permille / 1000, max(CORNER_SAFETY_MARGIN,
    /// ⌊(c − 4r) / 2⌋))` world units, `c` the distance from the corner to the nearest wall in the
    /// half-plane where the route passes it; a corner with too little room keeps
    /// `CORNER_SAFETY_MARGIN`. Only routes of the full-margin pulls are re-emitted (never the
    /// fitted, zero-room or midpoint routes), and every widened offset is validated or given back
    /// ([`crate::navmesh::search`]'s invariants).
    Open {
        /// The largest margin, in thousandths of the disc's radius (shipped 500: half the body
        /// radius). 0 rounds every corner at the uniform margin.
        per_radius_permille: u16,
    },
}

/// Request parameters for a pathfinding query.
#[derive(Debug, Clone, Copy)]
pub struct PathRequest {
    /// Starting position in continuous world space.
    pub start: SimVec2,
    /// Goal position in continuous world space.
    pub goal: SimVec2,
    /// The unit's own collision radius in world units: the route keeps the whole disc clear of
    /// walls, and corner waypoints lie at this radius plus [`CORNER_SAFETY_MARGIN`] from the
    /// vertex they round.
    pub radius: SimScalar,
}

/// Extended pathfinding request supporting optional player fog-of-war perception.
#[derive(Debug, Clone, Copy)]
pub struct PathRequestWithVision<'a> {
    /// Starting continuous world position.
    pub start: SimVec2,
    /// Destination continuous world position.
    pub goal: SimVec2,
    /// The unit's own collision radius in world units: the route keeps the whole disc clear of
    /// walls, and corner waypoints lie at this radius plus [`CORNER_SAFETY_MARGIN`] from the
    /// vertex they round.
    pub radius: SimScalar,
    /// Optional player vision map. If `Some`, unexplored ramps and fogged obstacles
    /// are evaluated through the player's knowledge.
    pub vision: Option<&'a PlayerVisionMap>,
    /// If true, ramps or higher-ground cells that are `VisibilityState::Unexplored` cannot be traversed.
    pub block_unexplored_ramps: bool,
    /// Optional mask of cells known by the player to contain structures.
    pub known_structures: Option<&'a [bool]>,
    /// The mover's terrain class (plan `2026-12-10-cliff-walkers-and-jumpers` D-3): the query
    /// reads that class's mesh. [`TerrainClass::GROUND`] for every ground unit.
    pub class: TerrainClass,
}

impl From<PathRequest> for PathRequestWithVision<'_> {
    fn from(r: PathRequest) -> Self {
        Self {
            start: r.start,
            goal: r.goal,
            radius: r.radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: None,
            class: TerrainClass::GROUND,
        }
    }
}

/// Resulting path consisting of smooth, corner-rounded waypoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathResult {
    /// Ordered Euclidean waypoints from start to goal.
    pub waypoints: Vec<SimVec2>,
    /// Total Euclidean length of the string-pulled path.
    pub total_length: SimScalar,
    /// Whether the first leg departs from inside the rounding circle of the first corner the
    /// path rounds ([`MeshRoute::departed`], plan `2026-12-03-movement-work-on-solver` D-A3). A
    /// diagnostic; it never changes the waypoints.
    pub departed: bool,
}

/// Reusable storage for the clearance distance transform.
///
/// Works on a lattice with a point every half cell, `2w + 1` by `2h + 1` points. Lattice
/// coordinates are therefore half-cell units, and `(2x, 2y)` is the corner of cell `(x, y)`.
struct ClearanceWorkspace {
    lattice_width: usize,
    lattice_height: usize,
    /// Lattice points lying on a wall.
    walls: Vec<bool>,
    /// Per lattice point, the most a disc standing there may claim beside a convex bevel's toe,
    /// in squared eighths of a cell (Lemma L-3); `u32::MAX` for no cap. Terrain only.
    caps: Vec<u32>,
    /// Squared distance to the nearest wall, in squared half-cell units.
    squared_distance: Vec<u32>,
    /// One-dimensional distance to the nearest wall along each column.
    column_distance: Vec<u32>,
    /// Column index of each parabola in the row's lower envelope.
    envelope_column: Vec<usize>,
    /// First row position at which each parabola is the minimum.
    envelope_start: Vec<usize>,
}

impl ClearanceWorkspace {
    fn new(width: usize, height: usize) -> Self {
        let lattice_width = 2 * width + 1;
        let lattice_height = 2 * height + 1;
        let points = lattice_width * lattice_height;
        Self {
            lattice_width,
            lattice_height,
            walls: vec![false; points],
            caps: vec![u32::MAX; points],
            squared_distance: vec![0; points],
            column_distance: vec![0; points],
            envelope_column: vec![0; lattice_width],
            envelope_start: vec![0; lattice_width],
        }
    }

    fn mark_wall(&mut self, x: usize, y: usize) {
        self.walls[y * self.lattice_width + x] = true;
    }

    /// Marks the map border and every wall that belongs to terrain, a diagonal cut's foot
    /// included: the centre `(2x + 1, 2y + 1)` of every cut cell lies on its foot, so with the
    /// cell's two cliff edges every lattice point of its closed outer triangle is a wall (plan
    /// `2026-12-02-diagonal-cliff-walkability` D-4).
    fn mark_terrain_walls(&mut self, map: &GameMap) {
        self.walls.fill(false);
        for x in 0..self.lattice_width {
            self.mark_wall(x, 0);
            self.mark_wall(x, self.lattice_height - 1);
        }
        for y in 0..self.lattice_height {
            self.mark_wall(0, y);
            self.mark_wall(self.lattice_width - 1, y);
        }
        let (width, height) = (map.width(), map.height());
        for y in 0..height {
            for x in 0..width {
                let cell = (x, y);
                if !map.terrain_step_is_connected(cell, cell) {
                    self.mark_cell_wall(x as usize, y as usize);
                    continue;
                }
                if map.diagonal_cut(x, y).is_some() {
                    self.mark_wall(2 * x as usize + 1, 2 * y as usize + 1);
                }
                let east = (x + 1, y);
                if x + 1 < width
                    && map.terrain_step_is_connected(east, east)
                    && !map.terrain_step_is_connected(cell, east)
                {
                    let edge = 2 * x as usize + 2;
                    for offset in 0..=2 {
                        self.mark_wall(edge, 2 * y as usize + offset);
                    }
                }
                let north = (x, y + 1);
                if y + 1 < height
                    && map.terrain_step_is_connected(north, north)
                    && !map.terrain_step_is_connected(cell, north)
                {
                    let edge = 2 * y as usize + 2;
                    for offset in 0..=2 {
                        self.mark_wall(2 * x as usize + offset, edge);
                    }
                }
            }
        }
        self.cap_bevel_rays(map);
    }

    /// Fills [`Self::caps`] for every convex bevel of `map` (plan
    /// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-4′): along the inner ray
    /// `p_j = 2C − j·(dx, dy)` of the half-cell lattice, from `j = 1` (the bevelled cell's centre)
    /// to the first marked wall point or the lattice's edge, each point's cap is at most
    /// `8·(2j − 1)²`. Past a wall on the ray the cap cannot bind, since that wall is nearer than
    /// the toe. Called after every terrain wall is marked.
    // PERFORMANCE RATIONALE:
    // Why: The clearance rebuild runs on every structure change, and the cap of Lemma L-3 needs
    // only the few lattice points on each bevel's inner diagonal.
    // What: One walk per bevel along its ray into the retained `caps` buffer, stopping at the
    // first wall, with the bevels read from the cells' clip summary.
    // Trade-off: A second per-point buffer of the lattice's size, filled on terrain marks only,
    // against an exact distance to each toe segment for every point.
    fn cap_bevel_rays(&mut self, map: &GameMap) {
        self.caps.fill(u32::MAX);
        for y in 0..map.height() {
            for x in 0..map.width() {
                let bevels: BevelCorners = map.convex_bevels(x, y);
                for bevel in bevels.bevels((x, y)) {
                    let (cx, cy) = bevel.corner();
                    let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
                    let mut j = 1_i64;
                    loop {
                        let (px, py) = (2 * cx - j * dx, 2 * cy - j * dy);
                        let (Ok(px), Ok(py)) = (usize::try_from(px), usize::try_from(py)) else {
                            break;
                        };
                        if px >= self.lattice_width || py >= self.lattice_height {
                            break;
                        }
                        let at = py * self.lattice_width + px;
                        if self.walls[at] {
                            break;
                        }
                        let cap = u32::try_from(8 * (2 * j - 1).pow(2)).unwrap_or(u32::MAX);
                        self.caps[at] = self.caps[at].min(cap);
                        j += 1;
                    }
                }
            }
        }
    }

    fn mark_cell_wall(&mut self, x: usize, y: usize) {
        for offset_y in 0..=2 {
            for offset_x in 0..=2 {
                self.mark_wall(2 * x + offset_x, 2 * y + offset_y);
            }
        }
    }

    /// Adds every structure's and every standing resource node's shape to the walls: the four
    /// corners of every half-cell whose open interior meets the shape's open interior (D-6; plan
    /// `2026-11-20-resource-footprints` D-5 M4). For a full-box shape that is every lattice point
    /// of its closed cells. Returns whether there were any such shapes.
    fn mark_structure_walls(&mut self, map: &GameMap) -> bool {
        let mut any = false;
        // An open footprint (plan `2026-12-15-swarm-playable` D-8) walls nothing.
        let structures = map
            .ground_blocking_structures()
            .map(PlacedStructure::footprint);
        let nodes = map
            .resources()
            .iter()
            .filter_map(|resource| resource.placed.map(|placed| placed.footprint));
        for footprint in structures.chain(nodes) {
            any = true;
            let (left, bottom) = (
                i64::from(footprint.top_left.0) * 2,
                i64::from(footprint.top_left.1) * 2,
            );
            let (right, top) = (
                left + 2 * i64::from(footprint.width),
                bottom + 2 * i64::from(footprint.height),
            );
            for hy in bottom..top {
                for hx in left..right {
                    if footprint.meets_open_half_cell(hx, hy) {
                        let (x, y) = (
                            usize::try_from(hx).unwrap_or(0),
                            usize::try_from(hy).unwrap_or(0),
                        );
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            self.mark_wall(x + dx, y + dy);
                        }
                    }
                }
            }
        }
        any
    }

    /// Computes the exact squared Euclidean distance from every lattice point to a wall.
    // PERFORMANCE RATIONALE:
    // Why: Clearance is recomputed for the whole map whenever a structure changes, and a naive
    // nearest-wall search visits O(points * walls) pairs.
    // What: The two-pass transform of Meijster et al. runs in O(points). The first pass finds
    // the nearest wall along each column; the second takes the lower envelope of the resulting
    // parabolas along each row. All arithmetic is integer, so the result is deterministic.
    // Trade-off: Retained scratch buffers and an algorithm that needs explaining, in exchange
    // for an exact field with no heap allocation per recomputation.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        reason = "lattice coordinates are at most twice a map side, far below i64::MAX, and \
                  `first` is past a valid start and below `columns` where it is converted"
    )]
    fn run_distance_transform(&mut self) {
        let (columns, rows) = (self.lattice_width, self.lattice_height);
        // The border is always a wall, so every distance below is finite.
        for x in 0..columns {
            let mut distance = u32::MAX;
            for y in 0..rows {
                distance = if self.walls[y * columns + x] {
                    0
                } else {
                    distance.saturating_add(1)
                };
                self.column_distance[y * columns + x] = distance;
            }
            for y in (0..rows - 1).rev() {
                let above = self.column_distance[(y + 1) * columns + x].saturating_add(1);
                let here = &mut self.column_distance[y * columns + x];
                *here = (*here).min(above);
            }
        }

        for y in 0..rows {
            let row = y * columns;
            let height = |x: usize| i64::from(self.column_distance[row + x]);
            let parabola = |at: usize, x: usize| {
                let across = at as i64 - x as i64;
                across * across + height(x) * height(x)
            };
            let crossing = |left: usize, right: usize| {
                let (l, r) = (left as i64, right as i64);
                (r * r - l * l + height(right) * height(right) - height(left) * height(left))
                    .div_euclid(2 * (r - l))
            };

            let mut top = 0_usize;
            self.envelope_column[0] = 0;
            self.envelope_start[0] = 0;
            for x in 1..columns {
                loop {
                    let start = self.envelope_start[top];
                    if parabola(start, self.envelope_column[top]) <= parabola(start, x) {
                        let first = crossing(self.envelope_column[top], x) + 1;
                        if first < columns as i64 {
                            top += 1;
                            self.envelope_column[top] = x;
                            self.envelope_start[top] = first as usize;
                        }
                        break;
                    }
                    if top == 0 {
                        self.envelope_column[0] = x;
                        break;
                    }
                    top -= 1;
                }
            }
            for x in (0..columns).rev() {
                let squared = parabola(x, self.envelope_column[top]);
                self.squared_distance[row + x] = u32::try_from(squared).unwrap_or(u32::MAX);
                if top > 0 && x == self.envelope_start[top] {
                    top -= 1;
                }
            }
        }
    }

    /// Writes the clearance of each cell: the best clearance at any lattice point in the cell,
    /// each point's own clearance capped beside a convex bevel's toe ([`Self::caps`]).
    fn write_cell_clearance(&self, grid: &mut [u8], width: usize) {
        for (index, clearance) in grid.iter_mut().enumerate() {
            let (x, y) = (index % width, index / width);
            let mut best = 0_u64;
            for offset_y in 0..=2 {
                for offset_x in 0..=2 {
                    let point = (2 * y + offset_y) * self.lattice_width + 2 * x + offset_x;
                    // Squared eighths of a cell are 16 times squared half cells.
                    let own = 16 * u64::from(self.squared_distance[point]);
                    best = best.max(own.min(u64::from(self.caps[point])));
                }
            }
            *clearance = u8::try_from(best.isqrt()).unwrap_or(u8::MAX);
        }
    }
}

/// The navigation mesh of one terrain class and its lane bound.
struct ClassMesh {
    /// The class the mesh describes.
    class: TerrainClass,
    /// The class's mesh of the current map state; `None` for a map beyond the mesh's size limit,
    /// which has no routes.
    mesh: Option<NavMesh>,
    /// `K` of group-routing D-5 for this mesh: the most ground lane cuts any of its edges crosses.
    lane_edge_bound: u32,
}

/// The entry of `class` in `meshes` (sorted by class), or [`MapError::UnknownTerrainClass`].
fn class_mesh(meshes: &[ClassMesh], class: TerrainClass) -> Result<&ClassMesh> {
    meshes
        .binary_search_by_key(&class, |entry| entry.class)
        .map(|index| &meshes[index])
        .map_err(|_| MapError::UnknownTerrainClass { class })
}

/// Dynamic pathfinder operating over `GameMap`.
pub struct Pathfinder {
    width: u32,
    height: u32,
    /// Clearance per cell in eighths of a world unit, counting every structure as a wall.
    clearance_grid: Vec<u8>,
    /// Clearance per cell in eighths of a world unit, ignoring structures.
    static_clearance_grid: Vec<u8>,
    clearance_workspace: ClearanceWorkspace,
    /// Incremented whenever obstacles change, invalidating cached paths.
    nav_version: u32,
    /// The triangle navigation meshes of the current map state (plan D-2, D-8), one per terrain
    /// class, sorted by class with ground first, rebuilt together with the clearance fields
    /// (plan `2026-12-10-cliff-walkers-and-jumpers` D-3).
    meshes: Vec<ClassMesh>,
    mesh_search: MeshSearch,
    /// The class of the mesh whose triangles the search's channel holds: the class of the last
    /// route returned ([`Self::last_channel_midpoints`]).
    channel_class: TerrainClass,
    /// The terrain's lane cuts (group-routing D-2): structure-independent, built once.
    lane_cuts: LaneCuts,
    /// The map's diagonal cuts in row-major order (plan `2026-12-02-diagonal-cliff-walkability`
    /// D-1): terrain only, so built once, as the lane cuts are.
    diagonal_cuts: Vec<DiagonalCut>,
    /// The map's bevelled cells in row-major order, each with its bevelled corners (the same
    /// plan's Amendment 3, D-1′, A3.5): terrain only, so built once.
    convex_bevels: Vec<((u32, u32), BevelCorners)>,
}

impl Pathfinder {
    /// Constructs a pathfinder for `map` with the ground mesh only, and computes initial
    /// clearance: [`Self::with_classes`] with no further class.
    #[must_use]
    pub fn new(map: &GameMap) -> Self {
        Self::with_classes(map, &[])
    }

    /// Constructs a pathfinder for `map` with a mesh for [`TerrainClass::GROUND`] and for every
    /// distinct class of `classes` (plan `2026-12-10-cliff-walkers-and-jumpers` D-3), and computes
    /// initial clearance. The simulation passes the classes of its catalog; order and repeats in
    /// `classes` do not matter.
    #[must_use]
    pub fn with_classes(map: &GameMap, classes: &[TerrainClass]) -> Self {
        let mut classes: Vec<TerrainClass> = classes
            .iter()
            .copied()
            .chain([TerrainClass::GROUND])
            .collect();
        classes.sort_unstable();
        classes.dedup();
        let width = map.width();
        let height = map.height();
        let size = (width as usize) * (height as usize);
        let mut pathfinder = Self {
            width,
            height,
            clearance_grid: vec![0; size],
            static_clearance_grid: vec![0; size],
            clearance_workspace: ClearanceWorkspace::new(width as usize, height as usize),
            nav_version: 1,
            meshes: classes
                .into_iter()
                .map(|class| ClassMesh {
                    class,
                    mesh: None,
                    lane_edge_bound: 0,
                })
                .collect(),
            mesh_search: MeshSearch::default(),
            channel_class: TerrainClass::GROUND,
            lane_cuts: LaneCuts::build(map),
            diagonal_cuts: (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .filter_map(|(x, y)| map.diagonal_cut(x, y))
                .collect(),
            convex_bevels: (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|cell| (cell, map.convex_bevels(cell.0, cell.1)))
                .filter(|(_, bevels)| !bevels.is_empty())
                .collect(),
        };
        pathfinder.recompute_clearance(map);
        pathfinder
    }

    /// The map's diagonal cuts in row-major order of their cells, as the pathfinder was built
    /// with them (plan `2026-12-02-diagonal-cliff-walkability` D-1, §7.1). Terrain only, so they
    /// do not change with structures; the checksum hashes them.
    #[must_use]
    pub fn diagonal_cuts(&self) -> &[DiagonalCut] {
        &self.diagonal_cuts
    }

    /// The map's bevelled cells in row-major order, each with its bevelled corners, as the
    /// pathfinder was built with them (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3,
    /// D-1′, A3.5). Terrain only, so they do not change with structures; the checksum hashes
    /// them.
    #[must_use]
    pub fn convex_bevels(&self) -> &[((u32, u32), BevelCorners)] {
        &self.convex_bevels
    }

    /// Navigation version incremented on clearance changes.
    #[must_use]
    #[inline]
    pub fn nav_version(&self) -> u32 {
        self.nav_version
    }

    /// Radius of the largest disc that fits somewhere in cell `(x, y)`, counting structures.
    ///
    /// Measured in eighths of a world unit, rounded down and saturating at 255 (31.875 units).
    /// Zero means no unit can enter the cell. Out-of-bounds cells report zero.
    #[must_use]
    pub fn clearance_at(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            0
        } else {
            self.clearance_grid[(y as usize) * (self.width as usize) + (x as usize)]
        }
    }

    /// Same as [`Self::clearance_at`] but ignoring structures, in eighths of a world unit.
    #[must_use]
    pub fn static_clearance_at(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            0
        } else {
            self.static_clearance_grid[(y as usize) * (self.width as usize) + (x as usize)]
        }
    }

    /// Recomputes both clearance grids across the entire map and rebuilds the mesh of every
    /// terrain class.
    pub fn recompute_clearance(&mut self, map: &GameMap) {
        let width = self.width as usize;
        let workspace = &mut self.clearance_workspace;

        workspace.mark_terrain_walls(map);
        workspace.run_distance_transform();
        workspace.write_cell_clearance(&mut self.static_clearance_grid, width);

        if workspace.mark_structure_walls(map) {
            workspace.run_distance_transform();
            workspace.write_cell_clearance(&mut self.clearance_grid, width);
        } else {
            self.clearance_grid
                .copy_from_slice(&self.static_clearance_grid);
        }

        for entry in &mut self.meshes {
            entry.mesh = NavMesh::build_for(map, entry.class).ok();
            entry.lane_edge_bound = entry
                .mesh
                .as_ref()
                .map_or(0, |mesh| self.lane_cuts.max_edge_crossings(mesh));
        }
        self.nav_version = self.nav_version.wrapping_add(1);
    }

    /// The ground navigation mesh of the current map state, if the map is within the mesh's
    /// limits.
    #[must_use]
    pub fn navmesh(&self) -> Option<&NavMesh> {
        self.meshes.first().and_then(|entry| entry.mesh.as_ref())
    }

    /// The navigation mesh of terrain class `class` for the current map state: `Ok(None)` for a
    /// map beyond the mesh's limits.
    ///
    /// # Errors
    /// [`MapError::UnknownTerrainClass`] when the pathfinder was built without `class`.
    pub fn navmesh_for(&self, class: TerrainClass) -> Result<Option<&NavMesh>> {
        class_mesh(&self.meshes, class).map(|entry| entry.mesh.as_ref())
    }

    /// The terrain classes this pathfinder holds a mesh for, sorted by step, ground first.
    pub fn classes(&self) -> impl Iterator<Item = TerrainClass> + '_ {
        self.meshes.iter().map(|entry| entry.class)
    }

    /// Funnel routes that failed the segment predicate and fell back to portal midpoints since
    /// this pathfinder was built (plan D-6 diagnostic).
    #[must_use]
    pub fn mesh_funnel_fallbacks(&self) -> u64 {
        self.mesh_search.fallbacks
    }

    /// Funnel pulls whose refinement stopped at its round bound rather than on a converged
    /// anchor list since this pathfinder was built (plan `2026-12-16-refine-cycle-closure` D-3).
    /// A diagnostic that no route reads, as [`Self::mesh_funnel_fallbacks`].
    #[must_use]
    pub fn mesh_refine_bound_hits(&self) -> u64 {
        self.mesh_search.refine_bound_hits()
    }

    /// Cycles the funnel refinement closed since this pathfinder was built (plan
    /// `2026-12-16-refine-cycle-closure` D-1, D-3): pulls that repeated a well-turned anchor
    /// list and went on from the cycle's list with the shortest emitted route. A diagnostic that
    /// no route reads, as [`Self::mesh_funnel_fallbacks`].
    #[must_use]
    pub fn mesh_refine_closures(&self) -> u64 {
        self.mesh_search.refine_closures()
    }

    /// Finds a route on the navigation mesh for a disc of `request.radius` (plan D-4 to D-7):
    /// triangle A* with Demyen widths, the radius funnel, and the mesh segment predicate; the
    /// details of the route are in [`MeshRoute`].
    ///
    /// # Errors
    /// [`MapError::InvalidStart`], [`MapError::InvalidGoal`] or [`MapError::NoPathFound`], as
    /// [`navmesh::search::find_route`] documents; [`MapError::NoPathFound`] also when the map has
    /// no mesh (a side above [`navmesh::NAV_MESH_MAX_DIMENSION`] cells);
    /// [`MapError::UnknownTerrainClass`] when the pathfinder holds no mesh for `request.class`.
    pub fn find_route_mesh(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
    ) -> Result<MeshRoute> {
        let mesh = class_mesh(&self.meshes, request.class)?
            .mesh
            .as_ref()
            .ok_or(MapError::NoPathFound {
                start: request.start,
                goal: request.goal,
            })?;
        self.channel_class = request.class;
        navmesh::search::find_route(mesh, &mut self.mesh_search, map, request)
    }

    /// Sets how every later route of this pathfinder rounds corners (plan
    /// `2026-11-28-unified-crowd-horizon` §24.5): [`CornerRule::Uniform`] by default.
    pub fn set_corner_rule(&mut self, rule: CornerRule) {
        self.mesh_search.corner_rule = rule;
    }

    /// The corner rule of this pathfinder's routes ([`Self::set_corner_rule`]).
    #[must_use]
    pub fn corner_rule(&self) -> CornerRule {
        self.mesh_search.corner_rule
    }

    /// Sets the shadow search of every later TA* pass (plan `2026-12-17-b154-visit-cap-cost`
    /// §3.5, adopted by Q0244 (c)), or clears it with `None`; either way its tally starts afresh.
    /// A measurement instrument: each pass also runs the shadow's candidate and throws its
    /// result away, so every route, and so the world, stays exactly as without it. Off unless
    /// set; no simulation path sets it.
    pub fn set_search_shadow(&mut self, shadow: Option<SearchShadow>) {
        self.mesh_search.set_shadow(shadow);
    }

    /// The shadow search set by [`Self::set_search_shadow`], if any.
    #[must_use]
    pub fn search_shadow(&self) -> Option<SearchShadow> {
        self.mesh_search.shadow()
    }

    /// What the shadow search has measured since it was set: per TA* pass, the candidate's
    /// route and expansions against production's. `None` when no shadow is set.
    #[must_use]
    pub fn search_shadow_report(&self) -> Option<&ShadowReport> {
        self.mesh_search.shadow_report()
    }

    /// The terrain's lane cuts (plan `2026-11-10-group-routing`, D-2), one per terrain obstacle.
    #[must_use]
    pub fn lane_cuts(&self) -> &LaneCuts {
        &self.lane_cuts
    }

    /// Number of lane cuts, which is the number of terrain obstacles (a diagnostic).
    #[must_use]
    pub fn lane_cut_count(&self) -> usize {
        self.lane_cuts.len()
    }

    /// `K` of the current ground mesh: the largest number of lane cuts any of its edges crosses
    /// (0 when the map has no mesh or no obstacle).
    #[must_use]
    pub fn lane_edge_bound(&self) -> u32 {
        self.meshes.first().map_or(0, |entry| entry.lane_edge_bound)
    }

    /// The lane word of the polyline through `polyline`, in world units: the reduced sequence of
    /// the cuts it crosses (D-2). Two routes with the same endpoints are in the same lane exactly
    /// when their words are equal.
    #[must_use]
    pub fn lane_word(&self, polyline: &[SimVec2]) -> LaneWord {
        self.lane_cuts.word(polyline)
    }

    /// The portal-midpoint polyline of the channel of the last route this pathfinder returned
    /// (`start`, the midpoint of every portal crossed, `goal`), for a route from `start` to
    /// `goal`: `[start, goal]` after a straight route. A diagnostic: the route and this polyline
    /// lie in one sleeve of triangles, so their lane words agree (group-routing D-2).
    #[must_use]
    pub fn last_channel_midpoints(&self, start: SimVec2, goal: SimVec2) -> Vec<SimVec2> {
        let mesh = class_mesh(&self.meshes, self.channel_class)
            .ok()
            .and_then(|entry| entry.mesh.as_ref());
        mesh.map_or_else(
            || vec![start, goal],
            |mesh| navmesh::funnel::portal_midpoints(mesh, start, goal, self.mesh_search.channel()),
        )
    }

    /// Finds a route for a disc of `request.radius` from `request.start` to `request.goal`,
    /// seeing every structure (no player knowledge). See [`Self::find_path_with_vision`].
    ///
    /// # Errors
    /// As [`Self::find_path_with_vision`].
    pub fn find_path(&mut self, map: &GameMap, request: &PathRequest) -> Result<PathResult> {
        self.find_path_with_vision(map, &(*request).into())
    }

    /// Finds the route a unit of radius `request.radius` walks, on the navigation mesh (plan
    /// D-4 to D-7, `StarCraft` II's reported design): the waypoints are the start, points on the
    /// circles of radius `radius + CORNER_SAFETY_MARGIN` round the vertices the route turns
    /// around, and the goal, in world units. Every leg passes [`Self::segment_is_passable`].
    ///
    /// A unit standing where its body does not fit may always leave (D-3): the start triangle
    /// is entered whatever its width. The goal must fit the whole disc, as in `StarCraft` II
    /// (plan Amendment 2); a goal that does not is reported as invalid, and the caller walks to
    /// [`Self::nearest_reachable_point`] instead.
    ///
    /// # Invariants
    /// 1. If `request.vision` is `Some` and `block_unexplored_ramps == true`, ramp or higher-ground
    ///    triangles with an unexplored cell of their terrain are closed (per triangle, coarser than
    ///    a per-cell rule; no production caller sets the flag).
    /// 2. A structure the request does not know (not in `known_structures`, or not `Visible` in
    ///    `vision`) is walked through until revealed.
    ///
    /// # Errors
    /// [`MapError::InvalidStart`] when the start is off the map or in a triangle the request may
    /// not enter; [`MapError::InvalidGoal`] likewise, or when the disc does not fit at the goal;
    /// [`MapError::NoPathFound`] when no channel admits the disc, or the map has no mesh.
    pub fn find_path_with_vision(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
    ) -> Result<PathResult> {
        self.find_route_mesh(map, request).map(|route| PathResult {
            waypoints: route.waypoints,
            total_length: route.total_length,
            departed: route.departed,
        })
    }

    /// Finds the route of [`Self::find_route_mesh`] restricted to the lane `lane` (plan
    /// `2026-11-10-group-routing`, D-5): the shortest route the search finds whose lane word is
    /// `lane`. With `lane` equal to the word of the unrestricted route, it returns that route.
    ///
    /// The lane cuts are the ground terrain's; a request of another class searches its own
    /// class's mesh with them, bounded by that mesh's own `K`.
    ///
    /// # Errors
    /// As [`Self::find_path_with_vision`]; [`MapError::NoPathFound`] also when no route of that
    /// lane admits the disc.
    pub fn find_route_mesh_in_lane(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        lane: &LaneWord,
    ) -> Result<MeshRoute> {
        let entry = class_mesh(&self.meshes, request.class)?;
        let mesh = entry.mesh.as_ref().ok_or(MapError::NoPathFound {
            start: request.start,
            goal: request.goal,
        })?;
        let restriction = LaneRestriction {
            cuts: &self.lane_cuts,
            bound: entry.lane_edge_bound,
            word: lane,
        };
        self.channel_class = request.class;
        navmesh::search::find_route_in_lane(mesh, &mut self.mesh_search, map, request, &restriction)
    }

    /// Finds the route a unit walks, as [`Self::find_path_with_vision`] does, restricted to the
    /// lane `lane` (plan `2026-11-10-group-routing`, D-5). See [`Self::find_route_mesh_in_lane`].
    ///
    /// # Errors
    /// As [`Self::find_route_mesh_in_lane`].
    pub fn find_path_in_lane(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        lane: &LaneWord,
    ) -> Result<PathResult> {
        self.find_route_mesh_in_lane(map, request, lane)
            .map(|route| PathResult {
                waypoints: route.waypoints,
                total_length: route.total_length,
                departed: route.departed,
            })
    }

    /// The segment predicate of routes and movement (plan D-7): whether a disc of
    /// `request.radius` may sweep from `start` to `goal` through triangles the request may enter,
    /// keeping `radius` from every edge that blocks it, on `request.class`'s mesh. `false` when
    /// the map has no mesh, or the pathfinder none for `request.class`: an unknown class is
    /// refused, never answered from another class's mesh ([`Self::navmesh_for`] names it).
    ///
    /// Takes `&mut self` for the mesh's reusable flood buffers, so it allocates nothing.
    pub fn segment_is_passable(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        start: SimVec2,
        goal: SimVec2,
    ) -> bool {
        // PERFORMANCE RATIONALE:
        // Why: Engagement-ring slot probing (`disc_fits_at`) calls `segment_is_passable` with
        //      `start == goal` up to 24 times per ringed target; scanning a cell box on every
        //      point probe repeats work already answered by the 1-byte clearance transform.
        // What: When `start == goal` and the request knows the whole map, return `true` in O(1)
        //       whenever `is_clear_within` proves zero blocking edges within `request.radius`.
        // Trade-off: One branch and table read before `navmesh::search::segment_is_passable`;
        //            `false` falls through to the exact mesh query, keeping behaviour identical.
        let all_known = request.vision.is_none()
            && request.known_structures.is_none()
            && !request.block_unexplored_ramps;
        if start == goal
            && all_known
            && self.is_clear_within_in(request.class, map, start, request.radius)
        {
            return true;
        }
        let Ok(entry) = class_mesh(&self.meshes, request.class) else {
            return false;
        };
        entry.mesh.as_ref().is_some_and(|mesh| {
            navmesh::search::segment_is_passable(
                mesh,
                &mut self.mesh_search,
                map,
                request,
                start,
                goal,
            )
        })
    }

    /// The contact query of disc physics (plan `2026-11-11-contact-and-missiles` D-5, bug
    /// B-113): the nearest point of the mesh edges that block `request` (walls, cliffs, the
    /// map's border, structures and closed triangles) within `request.radius` world units of
    /// `point`, with its exact squared distance and the edge's open-side normal. `None` when no
    /// such edge lies within the radius, when `point` is off the mesh or in a closed triangle,
    /// or when the map has no mesh. Which triangles are open follows `request` as for routes
    /// (its `start` decides the level), on `request.class`'s mesh; a class the pathfinder holds
    /// no mesh for has no mesh, so `None` (callers name the class from the pathfinder's own list,
    /// [`Self::classes`]). Exact on the fixed-point grid.
    ///
    /// Takes `&mut self` for the mesh's reusable flood buffer, so it allocates nothing.
    pub fn wall_contact(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        point: SimVec2,
    ) -> Option<WallContact> {
        let mesh = class_mesh(&self.meshes, request.class)
            .ok()?
            .mesh
            .as_ref()?;
        navmesh::search::wall_contact(mesh, &mut self.mesh_search, map, request, point)
    }

    /// [`Self::wall_contact`] computed from every blocking edge of the mesh with no flood: the
    /// reference the flood is tested against. Equal distance; of two equally near edges it may
    /// name the other. O(triangles), for tests and diagnostic tools.
    #[must_use]
    pub fn wall_contact_exhaustive(
        &self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        point: SimVec2,
    ) -> Option<WallContact> {
        let mesh = class_mesh(&self.meshes, request.class)
            .ok()?
            .mesh
            .as_ref()?;
        navmesh::search::wall_contact_exhaustive(mesh, map, request, point)
    }

    /// Collects one [`WallContact`] per blocking triangle edge within `request.radius` world units
    /// of `point` reachable across open portals within `request.radius`, sorted and deduplicated
    /// by wall point so results are deterministic and independent of triangulation numbering.
    ///
    /// Uses the mesh's reusable flood buffers and writes into `out` without allocating once `out`
    /// has capacity. Clears `out` when `point` is off the mesh, in a closed triangle, or no
    /// blocking edge lies within `request.radius`. Reads `request.class`'s mesh; a class the
    /// pathfinder holds no mesh for has no mesh, so `out` stays empty.
    pub fn blocking_contacts_within(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        point: SimVec2,
        out: &mut Vec<WallContact>,
    ) {
        out.clear();
        let all_known = request.vision.is_none()
            && request.known_structures.is_none()
            && !request.block_unexplored_ramps;
        if all_known && self.is_clear_within_in(request.class, map, point, request.radius) {
            return;
        }
        let Some(mesh) = class_mesh(&self.meshes, request.class)
            .ok()
            .and_then(|entry| entry.mesh.as_ref())
        else {
            return;
        };
        navmesh::search::blocking_contacts_within(
            mesh,
            &mut self.mesh_search,
            map,
            request,
            point,
            out,
        );
    }

    /// Unpruned fixed-point reference of [`Self::blocking_contacts_within`], for tests and
    /// diagnostic tools.
    #[must_use]
    pub fn blocking_contacts_within_exhaustive(
        &self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        point: SimVec2,
    ) -> Vec<WallContact> {
        let Some(mesh) = class_mesh(&self.meshes, request.class)
            .ok()
            .and_then(|entry| entry.mesh.as_ref())
        else {
            return Vec::new();
        };
        navmesh::search::blocking_contacts_within_exhaustive(mesh, map, request, point)
    }

    /// Exact open-ground early-out for all-known ground radius queries around `point`:
    /// [`Self::is_clear_within_in`] for [`TerrainClass::GROUND`].
    #[must_use]
    pub fn is_clear_within(&self, map: &GameMap, point: SimVec2, radius: SimScalar) -> bool {
        self.is_clear_within_in(TerrainClass::GROUND, map, point, radius)
    }

    /// Exact open-ground early-out for all-known radius queries of movers of `class` around
    /// `point`, on `class`'s mesh. `false` for a class the pathfinder holds no mesh for.
    ///
    /// Returns `true` when `point` lies on open walkable ground and no blocking terrain, border,
    /// structure, or resource edge lies within `radius` world units of `point`; `false` decides
    /// nothing and callers run the mesh query.
    // PERFORMANCE RATIONALE:
    // Why: Horizon wall-shadow scans query a ~4.1-unit lookahead around all 400 units each tick,
    //      for which `contact_free_near` alone would scan an 81-cell square (32,400 cell checks).
    // What: Read the 1-byte `clearance_at(cx, cy)` distance transform first; because any point in
    //      cell `(cx, cy)` lies within `sqrt(2)` of the cell's best lattice point and every
    //      blocking edge lies within `sqrt(2)/4` of a marked wall lattice point (`sqrt(2) +
    //      sqrt(2)/4 < 2` world units = 16 eighths), `c - 16 > ceil(radius * 8)` proves zero
    //      blocking edges in O(1), falling back to `contact_free_near` closer to walls.
    // Trade-off: One integer comparison on the existing clearance grid before `contact_free_near`,
    //      verified against `blocking_contacts_within_exhaustive` in `wall_contact_tests.rs`.
    #[must_use]
    pub fn is_clear_within_in(
        &self,
        class: TerrainClass,
        map: &GameMap,
        point: SimVec2,
        radius: SimScalar,
    ) -> bool {
        let Some(mesh) = class_mesh(&self.meshes, class)
            .ok()
            .and_then(|entry| entry.mesh.as_ref())
        else {
            return false;
        };
        if radius < SimScalar::ZERO {
            return false;
        }
        let Ok((cx, cy)) = map.world_to_cell(point) else {
            return false;
        };
        let c = i128::from(self.clearance_at(cx, cy));
        let eighths_ceil = (i128::from(radius.raw()) + ((1_i128 << 29) - 1)) >> 29;
        if c - 16 > eighths_ceil {
            return true;
        }
        mesh.contact_free_near(map, point, radius)
    }

    /// Collects every blocking mesh edge segment within `request.radius` world units of `point`
    /// reachable across open portals within `request.radius`, carrying canonical endpoints and
    /// [`WallContact`] in deterministic order without allocating once `out` has capacity.
    pub fn blocking_segments_within(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
        point: SimVec2,
        out: &mut Vec<WallSegment>,
    ) {
        out.clear();
        let all_known = request.vision.is_none()
            && request.known_structures.is_none()
            && !request.block_unexplored_ramps;
        if all_known && self.is_clear_within_in(request.class, map, point, request.radius) {
            return;
        }
        let Some(mesh) = class_mesh(&self.meshes, request.class)
            .ok()
            .and_then(|entry| entry.mesh.as_ref())
        else {
            return;
        };
        navmesh::search::blocking_segments_within(
            mesh,
            &mut self.mesh_search,
            map,
            request,
            point,
            out,
        );
    }

    /// Finds the world point closest to `request.goal` that a disc of `request.radius` can reach
    /// from `request.start`, on the mesh.
    ///
    /// A blocked goal, or one cut off from the start, is the normal case for a click on a cliff
    /// or behind a wall. The answer is the centre of the reachable cell nearest the goal cell
    /// where the disc fits, ties to the lowest cell index, so every unit of one size in one
    /// region gets the same point. `Ok(None)` when the unit already stands in that cell.
    ///
    /// # Errors
    /// [`MapError::InvalidStart`] if the start is off the map or in a closed triangle, or the map
    /// has no mesh; [`MapError::InvalidGoal`] if the goal is off the map;
    /// [`MapError::UnknownTerrainClass`] when the pathfinder holds no mesh for `request.class`.
    // PERFORMANCE RATIONALE:
    // Why: The answer needs the whole region the disc reaches, and a group asks the same question.
    // What: One flood over the triangles, then one pass over the cells, into reused buffers.
    // Trade-off: O(map area) per call, so callers cache per goal and throttle by unit.
    pub fn nearest_reachable_point(
        &mut self,
        map: &GameMap,
        request: &PathRequestWithVision<'_>,
    ) -> Result<Option<SimVec2>> {
        let mesh = class_mesh(&self.meshes, request.class)?
            .mesh
            .as_ref()
            .ok_or(MapError::InvalidStart(request.start))?;
        navmesh::search::nearest_reachable_point(mesh, &mut self.mesh_search, map, request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{CliffLevel, MapCell};

    /// The mesh lookup by class (plan `2026-12-10-cliff-walkers-and-jumpers` D-3): every held
    /// class finds its own entry, any other is the typed error.
    #[test]
    fn a_class_finds_its_own_mesh_or_the_typed_error() -> Result<()> {
        let map = GameMap::new(8, 8, MapCell::default_ground(CliffLevel(1)))?;
        let pathfinder =
            Pathfinder::with_classes(&map, &[TerrainClass::with_step(2), TerrainClass::GROUND]);
        for class in [TerrainClass::GROUND, TerrainClass::with_step(2)] {
            assert_eq!(class_mesh(&pathfinder.meshes, class)?.class, class);
        }
        let missing = TerrainClass::with_step(1);
        assert!(matches!(
            class_mesh(&pathfinder.meshes, missing),
            Err(MapError::UnknownTerrainClass { class }) if class == missing
        ));
        assert_eq!(pathfinder.meshes.len(), 2);
        assert_eq!(
            pathfinder.lane_edge_bound(),
            pathfinder.meshes[0].lane_edge_bound
        );
        Ok(())
    }
}
