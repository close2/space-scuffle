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
//!   Amendment 3 D-1′) are built once from the terrain.
//! - **One mesh per terrain class** (plan `2026-12-10-cliff-walkers-and-jumpers` D-3): the
//!   pathfinder holds a mesh for [`TerrainClass::GROUND`] and for every class it was built with
//!   ([`Pathfinder::with_classes`]), sorted by step, all rebuilt together with the clearance
//!   fields; `nav_version` bumps once per rebuild. Every query selects its request's class's mesh,
//!   and a class the pathfinder holds no mesh for is [`MapError::UnknownTerrainClass`] where the
//!   query returns a `Result`, never another class's answer. The clearance fields stay
//!   ground-only: no route reads the clearance.
//!   The clearance early-out of [`Pathfinder::is_clear_within_in`] holds for every class, because
//!   a class's blocking edges lie on lines that block ground too: a class only turns walls into
//!   seams and closed clip triangles into open ones.

use crate::diagonal::{BevelCorners, DiagonalCut};
use crate::error::{MapError, Result};
use crate::fields::edt::EdtScratch;
use crate::fields::lattice::{for_each_footprint_wall_point, for_each_terrain_wall_point};
use crate::grid::{GameMap, PlacedStructure};
use crate::navmesh::search::{MeshRoute, MeshSearch};
use crate::navmesh::segment::WallContact;
use crate::navmesh::{self, NavMesh};
use crate::traversal::TerrainClass;
use crate::vision::PlayerVisionMap;
use sim_types::{SimScalar, SimVec2};

/// Safety margin added to unit radius when rounding obstacle corners.
pub const CORNER_SAFETY_MARGIN: SimScalar = SimScalar::from_raw(214_748_365); // ~0.05 in Q32.32 (0.05 * 2^32)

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
    /// Retained buffers of the shared distance transform ([`crate::fields`]).
    transform: EdtScratch,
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
            transform: EdtScratch::new(lattice_width, lattice_height),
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
        let lattice_width = self.lattice_width;
        let walls = &mut self.walls;
        for_each_terrain_wall_point(map, 2, |x, y| walls[y * lattice_width + x] = true);
        for y in 0..map.height() {
            for x in 0..map.width() {
                if map.terrain_step_is_connected((x, y), (x, y)) && map.diagonal_cut(x, y).is_some()
                {
                    self.mark_wall(2 * x as usize + 1, 2 * y as usize + 1);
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
        let lattice_width = self.lattice_width;
        let walls = &mut self.walls;
        for footprint in structures.chain(nodes) {
            any = true;
            for_each_footprint_wall_point(&footprint, 2, |x, y| {
                walls[y * lattice_width + x] = true;
            });
        }
        any
    }

    /// Computes the exact squared Euclidean distance from every lattice point to a wall, with
    /// the transform shared with the clean-room wall-distance field ([`EdtScratch::run`]). The
    /// border is always a wall, so every distance is finite.
    fn run_distance_transform(&mut self) {
        let walls = &self.walls;
        self.transform
            .run(|point| walls[point], &mut self.squared_distance);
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

/// The navigation mesh of one terrain class.
struct ClassMesh {
    /// The class the mesh describes.
    class: TerrainClass,
    /// The class's mesh of the current map state; `None` for a map beyond the mesh's size limit,
    /// which has no routes.
    mesh: Option<NavMesh>,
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
    /// The map's diagonal cuts in row-major order (plan `2026-12-02-diagonal-cliff-walkability`
    /// D-1): terrain only, so built once.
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
                .map(|class| ClassMesh { class, mesh: None })
                .collect(),
            mesh_search: MeshSearch::default(),
            channel_class: TerrainClass::GROUND,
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

    /// Both clearance grids in row-major order, one value per map cell: [`Self::clearance_at`],
    /// then [`Self::static_clearance_at`], in eighths of a world unit.
    #[must_use]
    pub fn clearance_grids(&self) -> (&[u8], &[u8]) {
        (&self.clearance_grid, &self.static_clearance_grid)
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
    /// [`MapError::RouteWithPlayerKnowledge`], [`MapError::InvalidStart`],
    /// [`MapError::InvalidGoal`] or [`MapError::NoPathFound`], as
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

    /// The portal-midpoint polyline of the channel of the last route this pathfinder returned
    /// (`start`, the midpoint of every portal crossed, `goal`), for a route from `start` to
    /// `goal`: `[start, goal]` after a straight route. A diagnostic.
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
    /// The route is searched with every structure known. A request that carries player knowledge
    /// (`vision`, `known_structures` or `block_unexplored_ramps`) is refused: the search's width
    /// test is complete only where every mesh vertex is an obstacle point, which a corner of a
    /// structure the request does not know is not (B-258). No unit walks these routes; the
    /// route layer of `sim_core` routes on a player's belief. [`Self::segment_is_passable`] and
    /// the contact queries read a request's knowledge as before.
    ///
    /// # Errors
    /// [`MapError::RouteWithPlayerKnowledge`] when the request carries player knowledge;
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

    /// Exact open-ground early-out for all-known radius queries of movers of `class` around
    /// `point`, on `class`'s mesh. `false` for a class the pathfinder holds no mesh for.
    ///
    /// Returns `true` when `point` lies on open walkable ground and no blocking terrain, border,
    /// structure, or resource edge lies within `radius` world units of `point`; `false` decides
    /// nothing and callers run the mesh query.
    // PERFORMANCE RATIONALE:
    // Why: every body stands somewhere on open ground most ticks, and `contact_free_near` scans
    //      every cell within the radius to say so.
    // What: Read the 1-byte `clearance_at(cx, cy)` distance transform first; because any point in
    //      cell `(cx, cy)` lies within `sqrt(2)` of the cell's best lattice point and every
    //      blocking edge lies within `sqrt(2)/4` of a marked wall lattice point (`sqrt(2) +
    //      sqrt(2)/4 < 2` world units = 16 eighths), `c - 16 > ceil(radius * 8)` proves zero
    //      blocking edges in O(1), falling back to `contact_free_near` closer to walls.
    // Trade-off: One integer comparison on the existing clearance grid before `contact_free_near`,
    //      verified against `wall_contact_exhaustive` in `wall_contact_tests.rs`.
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
        Ok(())
    }
}
