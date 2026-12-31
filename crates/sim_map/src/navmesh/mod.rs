//! Constrained Delaunay navigation mesh (the `StarCraft` II design of plan
//! `docs/plans/2026-11-09-sc2-pathfinding.md`, Part B).
//!
//! # Responsibility
//! Owns the triangle mesh of a map: its exact construction from terrain and structure footprints
//! (D-2, `cdt.rs`), its triangle labels and per-request passability (knowledge rules of
//! [`crate::PathRequestWithVision`]), point location through a per-cell triangle index (D-5), and
//! the radius-independent triangle widths of Demyen and Buro (D-4). The mesh queries
//! (`search.rs`) and the segment predicate (`segment.rs`) read it.
//!
//! # How it fits
//! [`crate::Pathfinder`] builds a [`NavMesh`] when it is first read after a structure change
//! (D-8), from the map state it kept at that change and from what it keeps of the terrain
//! (`terrain.rs`). The mesh is derived, unhashed state.
//!
//! # Invariants
//! - Every vertex is a point of the quarter-cell lattice (`predicates.rs`, plan
//!   `2026-11-18-contour-footprints` D-3, D-4). Constraints are chains of unit lattice edges in
//!   eight directions (the cell grid's and the two diagonals), so construction uses exact integer
//!   predicates only and no Steiner points.
//! - Constraints are the map border, every cell edge where terrain does not connect, every cell
//!   edge where the `(cliff_level, ramp)` tag changes, the boundary of every structure's
//!   footprint shape, every interior cell line of a structure's footprint clipped to its
//!   shape, the foot of every diagonal cut (`crate::diagonal`, plan
//!   `2026-12-02-diagonal-cliff-walkability` D-3): a chain of north-east or north-west unit
//!   edges of kind `Wall` along the cut cell's anti-diagonal, and the toe of every convex bevel
//!   (the same plan's Amendment 3, D-3′): two unit diagonal edges of kind `Wall` from the edge
//!   midpoint `B` to the edge midpoint `L` beside the bevel's corner `C`, both vertices. Each
//!   triangle therefore lies in one region of uniform label, and a structure triangle in one
//!   cell, so knowledge stays per cell.
//! - Every triangle whose centroid lies beyond a cut's foot, in the cut cell's outer triangle, or
//!   beyond a bevel's toe, in its triangle `T_V = {C, B, L}`, is `Blocked`, whatever stands over
//!   it: no ground unit stands there, from either level (D-2, D-2′). Placement keeps structures
//!   and resource nodes off cut cells, so a foot meets no other constraint inside its cell; they
//!   may cover bevelled cells, but their outlines may not cross a toe (Lemma L-4), so a toe meets
//!   another constraint only at a lattice point or along a shared edge, which stays a `Wall`.
//! - No two constraints cross: a diagonal unit edge crosses no lattice line inside, axis-aligned
//!   unit edges meet only at lattice points, and a lattice point where edges branch, turn or
//!   change kind is a vertex. `NavMeshError::ConstraintRecovery` guards the rule.
//! - **Cavity locality** (Lemma L-6, plan `2026-12-02-diagonal-cliff-walkability` Amendment 4):
//!   [`NavMesh::build`] inserts every vertex before any constraint, and the toe ends of the convex
//!   bevels after every other vertex. Let `R` be the triangles of the mesh built without bevels
//!   that lie in the cavity of some toe end or are crossed by some toe. Every other triangle is a
//!   triangle of the mesh with bevels, with the same vertices and label; the bevels
//!   re-triangulate exactly the region `R` covers. On an open map `R` holds the corner's fan,
//!   which can reach across the map (Lemma L-5: no conforming mesh keeps it).
//! - **Terrain classes** (plan `2026-12-10-cliff-walkers-and-jumpers` D-2, D-3): a mesh is built
//!   for one [`TerrainClass`] ([`NavMesh::build_for`]; [`NavMesh::build`] is ground's). A class
//!   changes only which cell edges connect (a cliff edge it crosses is a `Seam`, not a `Wall`) and
//!   which cut and bevel triangles are open ([`GameMap::clip_is_open_in`]: the triangle is `Open`
//!   at its cell's level and its foot or toe a `Seam`). The constraint lines are the same for
//!   every class, since a crossable cliff edge is still a tag change; a lattice point where a
//!   straight line of constraints changes kind under a class becomes a vertex there, as anywhere.
//!   The toe ends are still inserted last, so cavity locality holds per class.
//! - The mesh is a pure function of the map's cells and structures: insertion order of
//!   structures cannot matter, and removing a structure restores the terrain mesh exactly (its
//!   cells' flags are restored). A structure whose shape is the full box of its cells cuts
//!   exactly the mesh it cut before footprint shapes.
//! - Storage is `Vec`s indexed by `u32`; loops run in index order; no float, no hashed
//!   collection (charter §3.1).

#![allow(
    clippy::many_single_char_names,
    reason = "computational geometry names points, vertices and triangles by single letters, \
              as the papers it implements do (Demyen and Buro 2006, Sloan 1993)"
)]

pub mod cdt;
pub mod predicates;
pub mod search;
pub mod segment;
pub mod terrain;

use sim_types::{EntityId, ResourceNodeId, SimScalar, SimVec2, VisibilityState};
use thiserror::Error;

use crate::diagonal::{BevelCorners, ConvexBevel};
use crate::fields::lattice::ground_blocking_footprints;
use crate::footprint::PlacedFootprint;
use crate::grid::{CellFlags, GameMap, MapCell, RampDir};
use crate::pathfinding::PathRequestWithVision;
use crate::traversal::TerrainClass;
use cdt::{Triangulation, NONE};
use predicates::{
    lattice_distance_sq, lattice_dot, lattice_point_segment_width, orient_q, LatticePoint, QPoint,
    SquaredWidth, LATTICE_BITS, LATTICE_PER_CELL,
};
use terrain::MeshTerrain;

/// Why a navigation mesh could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NavMeshError {
    /// A map side exceeds [`NAV_MESH_MAX_DIMENSION`], beyond the predicates' overflow margins.
    #[error("map of {width}x{height} cells exceeds the navigation mesh limit")]
    TooLarge {
        /// Map width in cells.
        width: u32,
        /// Map height in cells.
        height: u32,
    },
    /// A constraint run could not be recovered; the constraint set violated its invariants.
    #[error("constraint from {from:?} to {to:?} could not be recovered")]
    ConstraintRecovery {
        /// First lattice endpoint of the run.
        from: LatticePoint,
        /// Second lattice endpoint of the run.
        to: LatticePoint,
    },
}

/// One of the four canonical directions of a unit lattice edge, in insertion order (D-4): an
/// edge is stored at its start point and runs one lattice unit east, north, north-east or
/// north-west.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Direction {
    East,
    North,
    NorthEast,
    NorthWest,
}

impl Direction {
    const ALL: [Self; 4] = [Self::East, Self::North, Self::NorthEast, Self::NorthWest];

    /// The direction's position in [`Self::ALL`], its bit within a lattice point's four in a
    /// [`StructureEdges`] mask.
    const fn index(self) -> u32 {
        match self {
            Self::East => 0,
            Self::North => 1,
            Self::NorthEast => 2,
            Self::NorthWest => 3,
        }
    }

    /// The lattice step of the edge.
    const fn step(self) -> (i32, i32) {
        match self {
            Self::East => (1, 0),
            Self::North => (0, 1),
            Self::NorthEast => (1, 1),
            Self::NorthWest => (-1, 1),
        }
    }
}

/// The stronger of two constraint kinds: `Wall` over `Seam` over none.
fn stronger(a: Option<EdgeKind>, b: Option<EdgeKind>) -> Option<EdgeKind> {
    let rank = |k: Option<EdgeKind>| match k {
        None | Some(EdgeKind::Free) => 0,
        Some(EdgeKind::Seam) => 1,
        Some(EdgeKind::Wall) => 2,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

/// What a mesh edge is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// An unconstrained Delaunay edge inside a region of one label.
    Free,
    /// A constraint between connected terrain: a tag change or a structure cell's edge. It blocks
    /// a request exactly when a triangle on either side is impassable for that request.
    Seam,
    /// A constraint no unit of the mesh's terrain class crosses: the map border, a cliff it may
    /// not step, a ramp side wall, or the edge of unwalkable terrain.
    Wall,
}

/// What occupies a triangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TriangleKind {
    /// Terrain no unit of the mesh's terrain class can stand on.
    Blocked,
    /// Walkable terrain.
    Open,
    /// One cell of a structure's footprint; impassable to a request that knows the structure.
    Structure(EntityId),
    /// Inside a standing resource node's outline; impassable to every request, since nodes are
    /// public map data (plan `2026-11-20-resource-footprints` D-5 M1, M2, D-9).
    Resource(ResourceNodeId),
}

/// The label of one triangle (D-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TriangleLabel {
    /// What occupies the triangle.
    pub kind: TriangleKind,
    /// Cliff level of the triangle's terrain.
    pub cliff_level: u8,
    /// Ramp direction of the triangle's terrain, if it is a ramp.
    pub ramp: Option<RampDir>,
    /// Row-major index of the cell containing the triangle's centroid.
    pub cell: u32,
}

/// One maximal constraint run: a straight chain of unit lattice edges (east, north, north-east
/// or north-west) between two mesh vertices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConstraintRun {
    /// Start endpoint: the lower one, or the western one of a horizontal run.
    pub from: LatticePoint,
    /// End endpoint, one or more unit steps from `from` in the run's direction.
    pub to: LatticePoint,
    /// Constraint kind shared by every unit edge of the run.
    pub kind: EdgeKind,
}

/// Exact constrained Delaunay navigation mesh of one map state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavMesh {
    /// The terrain class whose movers this mesh describes ([`NavMesh::build_for`]).
    class: TerrainClass,
    width: u32,
    height: u32,
    vertices: Vec<LatticePoint>,
    triangles: Vec<[u32; 3]>,
    adjacent: Vec<[u32; 3]>,
    kinds: Vec<[EdgeKind; 3]>,
    labels: Vec<TriangleLabel>,
    vertex_triangle: Vec<u32>,
    /// Triangle containing each cell's centre, row-major (D-5's jump-and-walk index).
    cell_triangle: Vec<u32>,
    /// Width between the two edges at each corner, with every structure blocking (D-4 cache).
    widths: Vec<[SquaredWidth; 3]>,
    /// Whether each vertex touches an edge that blocks when every structure is known.
    vertex_obstacle: Vec<bool>,
    /// Per cell, row-major: whether the cell is open and none of its four sides blocks when
    /// every structure is known (the contact query's early-out, plan
    /// `2026-11-11-contact-and-missiles` D-5).
    contact_free: Vec<bool>,
    runs: Vec<ConstraintRun>,
}

/// Next local index, counter-clockwise.
#[inline]
pub(crate) fn next(k: usize) -> usize {
    (k + 1) % 3
}

/// Previous local index, counter-clockwise.
#[inline]
pub(crate) fn prev(k: usize) -> usize {
    (k + 2) % 3
}

#[inline]
fn signed(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// What the constraint rules and the labels need of a cell's terrain, whatever stands on it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct CellClass {
    usable: bool,
    level: u8,
    ramp: Option<RampDir>,
}

/// Constraint kinds of every unit cell edge of a map, and the diagonal cut and convex bevels of
/// every cell.
struct EdgeGrid {
    width: usize,
    height: usize,
    /// Per cell, row-major: its terrain.
    cells: Vec<CellClass>,
    /// Edge from lattice `(x, y)` to `(x + 1, y)`, at `y * width + x`.
    horizontal: Vec<Option<EdgeKind>>,
    /// Edge from lattice `(x, y)` to `(x, y + 1)`, at `y * (width + 1) + x`.
    vertical: Vec<Option<EdgeKind>>,
    /// Per cell, row-major: its clip byte. The low four bits are its diagonal cut's direction
    /// ([`CutFoot::code`], `0` for none; plan `2026-12-02-diagonal-cliff-walkability` D-3), the
    /// high four the bits of its convex bevels ([`BevelCorners::bits`]; the same plan's
    /// Amendment 3, D-3′ item 1). `0` for a cell with neither.
    // PERFORMANCE RATIONALE:
    // Why: The build asks every diagonal lattice step whether its cell is clipped, so this is
    // read hundreds of thousands of times per rebuild.
    // What: One byte per cell holds both the cut and the bevels, so the common answer "neither"
    // is one read.
    // Trade-off: Two packed fields instead of two vectors, unpacked by `cut_code` and
    // `bevel_bits`.
    clips: Vec<u8>,
    /// Per cell, row-major: the clips of [`Self::clips`] that are open to the grid's terrain class
    /// ([`GameMap::clip_is_open_in`]), in the same layout. All zero for ground.
    open_clips: Vec<u8>,
}

/// A clip line of a cell on the quarter lattice: the foot of its diagonal cut, the line
/// `dx·x + dy·y = k` in grid cells, or the toe of one of its convex bevels, the line
/// `dx·x + dy·y = κ` with `κ` a half-integer (plan `2026-12-02-diagonal-cliff-walkability` D-3,
/// Amendment 3 D-3′ item 2). Stored with the doubled constant `k2` (`2k` or `2κ`), so that
/// `2·(dx·X + dy·Y) = LATTICE_PER_CELL·k2` for lattice coordinates `(X, Y)` on the line. Within
/// its cell a foot runs between two opposite corners and a toe between the two edge midpoints
/// beside the bevel's corner, so a point of the cell on the line lies on the clip.
#[derive(Clone, Copy)]
struct CutFoot {
    /// The clip's corner direction `(dx, dy)`, each `±1`: the line's normal, towards the
    /// clipped triangle.
    dir: (i64, i64),
    /// The line's constant doubled, in grid cells: `2k` for a foot, the odd `2κ` for a toe.
    k2: i64,
}

impl CutFoot {
    /// The code of direction `dir` stored in [`EdgeGrid::cuts`]: `1 + [dx > 0] + 2·[dy > 0]`.
    fn code(dir: (i8, i8)) -> u8 {
        1 + u8::from(dir.0 > 0) + 2 * u8::from(dir.1 > 0)
    }

    /// The foot of cell `(x, y)` (grid cells) whose stored code is `code`; `None` for `0`.
    fn of(cell: (usize, usize), code: u8) -> Option<Self> {
        let bits = code.checked_sub(1)?;
        let dx = if bits & 1 == 0 { -1 } else { 1 };
        let dy = if bits & 2 == 0 { -1 } else { 1 };
        let corner = |v: usize, d: i64| i64::try_from(v).unwrap_or(i64::MAX) + i64::from(d > 0);
        Some(Self {
            dir: (dx, dy),
            k2: 2 * (dx * corner(cell.0, dx) + dy * corner(cell.1, dy) - 1),
        })
    }

    /// The toe of `bevel` ([`ConvexBevel::foot_constant_doubled`]).
    fn of_bevel(bevel: &ConvexBevel) -> Self {
        Self {
            dir: (i64::from(bevel.dir.0), i64::from(bevel.dir.1)),
            k2: bevel.foot_constant_doubled(),
        }
    }

    /// `2·(dx·X + dy·Y)` against the line at scale `scale` (lattice units times `scale`):
    /// positive beyond the line, towards the clipped triangle, zero on it.
    fn side(&self, (x, y): (i64, i64), scale: i64) -> i64 {
        2 * (self.dir.0 * x + self.dir.1 * y) - scale * i64::from(LATTICE_PER_CELL) * self.k2
    }
}

impl EdgeGrid {
    /// The edge grid of `map` for movers of `class`: cell edges by
    /// [`GameMap::terrain_step_is_connected_in`], clips open by [`GameMap::clip_is_open_in`].
    fn new(map: &GameMap, class: TerrainClass) -> Self {
        let (width, height) = (map.width() as usize, map.height() as usize);
        let classes: Vec<CellClass> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| classify_cell(map, x, y))
            .collect();
        let class_at = |x: usize, y: usize| classes[y * width + x];
        let kind = |a: (usize, usize), b: (usize, usize)| {
            edge_kind(map, class, class_at(a.0, a.1), class_at(b.0, b.1), a, b)
        };
        let mut horizontal = vec![None; width * (height + 1)];
        for y in 0..=height {
            for x in 0..width {
                horizontal[y * width + x] = if y == 0 || y == height {
                    Some(EdgeKind::Wall)
                } else {
                    kind((x, y - 1), (x, y))
                };
            }
        }
        let mut vertical = vec![None; (width + 1) * height];
        for y in 0..height {
            for x in 0..=width {
                vertical[y * (width + 1) + x] = if x == 0 || x == width {
                    Some(EdgeKind::Wall)
                } else {
                    kind((x - 1, y), (x, y))
                };
            }
        }
        let clips: Vec<u8> = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| (x, y)))
            .map(|(x, y)| {
                let cut = map
                    .diagonal_cut(x, y)
                    .map_or(0, |cut| CutFoot::code(cut.dir));
                cut | (map.convex_bevels(x, y).bits() << 4)
            })
            .collect();
        let open_clips = if class.is_ground() {
            vec![0; clips.len()]
        } else {
            (0..map.height())
                .flat_map(|y| (0..map.width()).map(move |x| (x, y)))
                .map(|cell| {
                    let open = |dir: (i8, i8)| map.clip_is_open_in(class, cell, dir);
                    let cut = map
                        .diagonal_cut(cell.0, cell.1)
                        .filter(|cut| open(cut.dir))
                        .map_or(0, |cut| CutFoot::code(cut.dir));
                    let bevels = map
                        .convex_bevels(cell.0, cell.1)
                        .directions()
                        .filter(|&dir| open(dir))
                        .fold(0_u8, |bits, dir| bits | bevel_bit(dir));
                    cut | (bevels << 4)
                })
                .collect()
        };
        Self {
            width,
            height,
            cells: classes,
            horizontal,
            vertical,
            clips,
            open_clips,
        }
    }

    /// The cut code of the cell at row-major index `at` ([`CutFoot::code`], `0` for none).
    fn cut_code(&self, at: usize) -> u8 {
        self.clips[at] & 0b1111
    }

    /// The bevel bits of the cell at row-major index `at` ([`BevelCorners::bits`]).
    fn bevel_bits(&self, at: usize) -> u8 {
        self.clips[at] >> 4
    }

    /// The clip lines of cell `(x, y)`: the foot of its diagonal cut, if it has one, then the
    /// toe of each of its convex bevels in [`BevelCorners`] order, each with whether it is open
    /// to the grid's terrain class. Empty off the map.
    fn clips(&self, x: usize, y: usize) -> impl Iterator<Item = (CutFoot, bool)> {
        let (cut, bevels, open) = if x < self.width && y < self.height {
            let at = y * self.width + x;
            (self.cut_code(at), self.bevel_bits(at), self.open_clips[at])
        } else {
            (0, 0, 0)
        };
        let cell = (
            u32::try_from(x).unwrap_or(u32::MAX),
            u32::try_from(y).unwrap_or(u32::MAX),
        );
        let cut_open = cut != 0 && open & 0b1111 == cut;
        CutFoot::of((x, y), cut)
            .map(|foot| (foot, cut_open))
            .into_iter()
            .chain(
                BevelCorners::from_bits(bevels)
                    .bevels(cell)
                    .map(move |bevel| {
                        (
                            CutFoot::of_bevel(&bevel),
                            (open >> 4) & bevel_bit(bevel.dir) != 0,
                        )
                    }),
            )
    }

    /// Whether cell `(x, y)` has a diagonal cut or a convex bevel.
    fn clipped(&self, x: usize, y: usize) -> bool {
        self.clips[y * self.width + x] != 0
    }

    /// Whether a cell whose closed square holds lattice point `(x, y)` has a cut or a bevel.
    fn clip_near(&self, (x, y): (i32, i32)) -> bool {
        let cells = |v: i32, side: usize| {
            let (low, high) = ((v - 1) >> LATTICE_BITS, v >> LATTICE_BITS);
            [low, high]
                .into_iter()
                .filter_map(|cell| usize::try_from(cell).ok())
                .filter(move |&cell| cell < side)
        };
        cells(y, self.height).any(|y| cells(x, self.width).any(|x| self.clipped(x, y)))
    }

    /// The two edge midpoints `B` and `L` of every convex bevel, the ends of its toe, in lattice
    /// units: points where the toe branches off a cliff edge, so mesh vertices (Amendment 3,
    /// D-3′ item 3). A bevel of cell `X` in direction `(dx, dy)` with corner `C` has
    /// `B = 4C − (0, 2dy)` and `L = 4C − (2dx, 0)`.
    fn toe_ends(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        (0..self.height)
            .flat_map(move |y| (0..self.width).map(move |x| (x, y)))
            .flat_map(move |(x, y)| {
                let cell = (
                    u32::try_from(x).unwrap_or(u32::MAX),
                    u32::try_from(y).unwrap_or(u32::MAX),
                );
                BevelCorners::from_bits(self.bevel_bits(y * self.width + x)).bevels(cell)
            })
            .flat_map(|bevel| {
                let (cx, cy) = bevel.corner();
                let corner = (
                    i32::try_from(cx).unwrap_or(i32::MAX) * LATTICE_PER_CELL,
                    i32::try_from(cy).unwrap_or(i32::MAX) * LATTICE_PER_CELL,
                );
                let half = LATTICE_PER_CELL / 2;
                let (dx, dy) = (i32::from(bevel.dir.0), i32::from(bevel.dir.1));
                [
                    (corner.0, corner.1 - half * dy),
                    (corner.0 - half * dx, corner.1),
                ]
            })
    }

    /// The terrain kind of the diagonal unit lattice edge from lattice point `(x, y)` one step
    /// along `(dx, dy)` (each `±1`): `Wall` when it lies on the foot of the cut, or on the toe of
    /// a convex bevel, of the cell that contains it (plan `2026-12-02-diagonal-cliff-walkability`
    /// D-3 item 2, Amendment 3 D-3′ item 2), `Seam` when that clip is open to the grid's terrain
    /// class (plan `2026-12-10-cliff-walkers-and-jumpers` D-2). A clip line runs perpendicular to its direction:
    /// north-west for `dx·dy = 1`, north-east for `dx·dy = -1`. The edge's midpoint
    /// `(2x + dx, 2y + dy) / 2` never lies on a cell line, so its cell is the one whose interior
    /// holds the edge, and within that cell the line is exactly the clip.
    fn diagonal_kind(&self, (x, y): (i32, i32), (dx, dy): (i32, i32)) -> Option<EdgeKind> {
        let mid = (i64::from(2 * x + dx), i64::from(2 * y + dy));
        let cell = |v: i64| usize::try_from(v.div_euclid(2 * i64::from(LATTICE_PER_CELL))).ok();
        let (cx, cy) = (cell(mid.0)?, cell(mid.1)?);
        // PERFORMANCE RATIONALE:
        // Why: The build asks this for every diagonal step at every candidate vertex and along
        // every run, and almost every cell has neither a cut nor a bevel; building the clip
        // iterator for each ask cost a third of a canyon rebuild.
        // What: One read of the cell's two codes answers an unclipped cell before any clip line
        // is made.
        // Trade-off: A second test of the codes `clips` reads again for a clipped cell.
        if cx >= self.width || cy >= self.height || !self.clipped(cx, cy) {
            return None;
        }
        self.clips(cx, cy)
            .find(|(foot, _)| {
                foot.dir.0 * foot.dir.1 == -i64::from(dx * dy) && foot.side(mid, 2) == 0
            })
            .map(|(_, open)| if open { EdgeKind::Seam } else { EdgeKind::Wall })
    }

    /// Whether lattice point `(x, y)` at scale `scale` lies strictly beyond a clip line of cell
    /// `cell` that is closed to the grid's terrain class: in the outer triangle of its cut or in
    /// the triangle of one of its bevels.
    fn beyond_a_clip(&self, cell: (usize, usize), point: (i64, i64), scale: i64) -> bool {
        cell.0 < self.width
            && cell.1 < self.height
            && self.clipped(cell.0, cell.1)
            && self
                .clips(cell.0, cell.1)
                .any(|(foot, open)| !open && foot.side(point, scale) > 0)
    }

    fn east(&self, x: usize, y: usize) -> Option<EdgeKind> {
        (x < self.width)
            .then(|| self.horizontal[y * self.width + x])
            .flatten()
    }

    fn north(&self, x: usize, y: usize) -> Option<EdgeKind> {
        (y < self.height)
            .then(|| self.vertical[y * (self.width + 1) + x])
            .flatten()
    }

    /// Per cell, row-major: whether the cell is usable with none of its four sides a wall, as
    /// [`terrain::MeshTerrain::contact_free_with`] needs it of the terrain alone.
    fn contact_free_cells(&self) -> Vec<bool> {
        let wall = |kind: Option<EdgeKind>| kind == Some(EdgeKind::Wall);
        let w = self.width;
        (0..self.height)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                // A cut cell's foot and a bevelled cell's toes are walls inside it (plan
                // `2026-12-02-diagonal-cliff-walkability` D-3 item 1, Amendment 3 D-3′ item 1).
                self.cells[y * w + x].usable
                    && !self.clipped(x, y)
                    && !wall(self.horizontal[y * w + x])
                    && !wall(self.horizontal[(y + 1) * w + x])
                    && !wall(self.vertical[y * (w + 1) + x])
                    && !wall(self.vertical[y * (w + 1) + x + 1])
            })
            .collect()
    }
}

/// The unit lattice edges of every structure's geometry (D-4): the boundary of its shape and
/// the interior cell lines of its footprint clipped to the shape's open interior, all `Seam`.
/// A standing resource node's footprint counts as a structure's.
// PERFORMANCE RATIONALE:
// Why: The build asks for the kind of the eight unit edges at every candidate vertex and at
// every lattice point along a run. A sorted edge list searched by bisection made that lookup
// 68.5 % of a rebuild with the shipped resource nodes, 3.04 times the node-free rebuild (B-155).
// What: One `u64` per whole cell of the closed map rectangle, row-major; its bits are the
// canonical unit edges starting at the cell's sixteen quarter-lattice points, four directions
// each (`Self::slot`). A query is two shifts, one bounds check and one bit test; building sets
// bits in place, with no sort and no deduplication.
// Trade-off: Eight bytes per cell of the map, zeroed on every rebuild, where the sorted list
// held memory in proportion to the structures; the build's candidate list already holds eight
// bytes per cell corner, so the rebuild's peak stays of the same order. The table is one
// allocation of known size, where the list grew by doubling.
struct StructureEdges {
    /// Cells per row of `masks`: the map's width plus one, so that start points on the map's
    /// east line have a cell.
    columns: usize,
    /// Rows of `masks`: the map's height plus one, for start points on the north line.
    rows: usize,
    /// Per cell, row-major, the mask of the structure edges that start at its lattice points.
    masks: Vec<u64>,
    /// Per cell corner, laid out as `masks`: whether it lies in a closed footprint rectangle.
    touched: Vec<bool>,
}

// One cell's lattice points, four canonical directions each, fill at most one `u64`.
const _: () = assert!(LATTICE_PER_CELL * LATTICE_PER_CELL * 4 <= 64);

impl StructureEdges {
    /// The edges of `footprints`, which lie on `map` (placement refuses a cell beyond it).
    fn of(map: &GameMap, footprints: &[PlacedFootprint]) -> Self {
        let columns = map.width() as usize + 1;
        let rows = map.height() as usize + 1;
        let mut edges = Self {
            columns,
            rows,
            masks: vec![0; columns * rows],
            touched: vec![false; columns * rows],
        };
        for footprint in footprints {
            // Every start point lies in the closed map rectangle and has a slot.
            footprint_edges(footprint, &mut |start, direction| {
                if let Some((index, bit)) = edges.slot(start, direction) {
                    edges.masks[index] |= bit;
                }
            });
            let (left, top) = (footprint.top_left.0 as usize, footprint.top_left.1 as usize);
            for row in top..=top + usize::from(footprint.height) {
                let start = row * columns + left;
                edges.touched[start..=start + usize::from(footprint.width)].fill(true);
            }
        }
        edges
    }

    /// The structure edges at lattice point `(x, y)`: bit `d` for the one that starts there in
    /// direction `d`, bit `d + 4` for the one that ends there.
    fn around(&self, (x, y): (i32, i32)) -> u8 {
        Direction::ALL.into_iter().fold(0, |bits, direction| {
            let (dx, dy) = direction.step();
            let starts = u8::from(self.contains((x, y), direction));
            let ends = u8::from(self.contains((x - dx, y - dy), direction));
            bits | (starts | ends << 4) << direction.index()
        })
    }

    /// Whether a closed footprint rectangle may meet the closed box between lattice points `a` and
    /// `b` of the map: `false` is exact. A rectangle's sides lie on cell lines, so one that meets
    /// the box holds a cell corner of the box widened to whole cells.
    fn touch_box(&self, a: LatticePoint, b: LatticePoint) -> bool {
        let span = |a: i32, b: i32| {
            let low = a.min(b) >> LATTICE_BITS;
            let high = (a.max(b) + LATTICE_PER_CELL - 1) >> LATTICE_BITS;
            low.unsigned_abs() as usize..=high.unsigned_abs() as usize
        };
        span(a.y, b.y).any(|y| {
            let row = y * self.columns;
            span(a.x, b.x).any(|x| self.touched[row + x])
        })
    }

    /// The index in `masks` and the bit of the unit edge from lattice point `start` in
    /// `direction`; `None` when `start` lies outside the closed map rectangle, where no
    /// structure edge starts. Bit `4 * (LATTICE_PER_CELL * (y mod L) + x mod L) + d`, with
    /// `L = LATTICE_PER_CELL` and `d` the direction's index.
    #[inline]
    fn slot(&self, (x, y): (i32, i32), direction: Direction) -> Option<(usize, u64)> {
        let column = usize::try_from(x >> LATTICE_BITS).ok()?;
        let row = usize::try_from(y >> LATTICE_BITS).ok()?;
        if column >= self.columns || row >= self.rows {
            return None;
        }
        let local = |v: i32| (v & (LATTICE_PER_CELL - 1)).unsigned_abs();
        let point = local(y) * LATTICE_PER_CELL.unsigned_abs() + local(x);
        Some((
            row * self.columns + column,
            1 << (4 * point + direction.index()),
        ))
    }

    /// Whether the unit edge from lattice point `start` in `direction` is a structure edge.
    #[inline]
    fn contains(&self, start: (i32, i32), direction: Direction) -> bool {
        self.slot(start, direction)
            .is_some_and(|(index, bit)| self.masks[index] & bit != 0)
    }
}

/// Calls `sink` with the canonical form (start point `(x, y)` and direction) of each unit edge
/// of a placed footprint's outline and of its interior cell lines clipped to the outline's open
/// interior. Outline vertices are lattice points and its edges run along axes and diagonals, so
/// the outline crosses a cell line only at lattice points: a unit edge of the line lies in the
/// open interior exactly when its midpoint does. An edge may be reported more than once.
fn footprint_edges(footprint: &PlacedFootprint, sink: &mut impl FnMut((i32, i32), Direction)) {
    let vertices = footprint.contour();
    let count = vertices.len();
    for i in 0..count {
        let (u, v) = (vertices[i], vertices[(i + 1) % count]);
        let (sx, sy) = ((v.x - u.x).signum(), (v.y - u.y).signum());
        let length = (v.x - u.x).abs().max((v.y - u.y).abs());
        for k in 0..length {
            let (start, direction) = canonical((u.x + k * sx, u.y + k * sy), (sx, sy));
            sink(start, direction);
        }
    }
    let corner = LatticePoint::cell_corner(
        i32::try_from(footprint.top_left.0).unwrap_or(i32::MAX),
        i32::try_from(footprint.top_left.1).unwrap_or(i32::MAX),
    );
    let (span_x, span_y) = (
        i32::from(footprint.width) * LATTICE_PER_CELL,
        i32::from(footprint.height) * LATTICE_PER_CELL,
    );
    let inside = |x2: i32, y2: i32| footprint.contains_open_scaled(i64::from(x2), i64::from(y2), 2);
    for i in 1..i32::from(footprint.width) {
        let x = corner.x + i * LATTICE_PER_CELL;
        for y in corner.y..corner.y + span_y {
            if inside(2 * x, 2 * y + 1) {
                sink((x, y), Direction::North);
            }
        }
    }
    for j in 1..i32::from(footprint.height) {
        let y = corner.y + j * LATTICE_PER_CELL;
        for x in corner.x..corner.x + span_x {
            if inside(2 * x + 1, 2 * y) {
                sink((x, y), Direction::East);
            }
        }
    }
}

/// The stored form of the unit edge from lattice point `a` one step along `step` (one of the
/// eight unit steps): its start point `(x, y)` and canonical direction.
#[inline]
fn canonical(a: (i32, i32), step: (i32, i32)) -> ((i32, i32), Direction) {
    let (x, y) = a;
    match step {
        (1, 0) => ((x, y), Direction::East),
        (-1, 0) => ((x - 1, y), Direction::East),
        (0, 1) => ((x, y), Direction::North),
        (0, -1) => ((x, y - 1), Direction::North),
        (1, 1) => ((x, y), Direction::NorthEast),
        (-1, -1) => ((x - 1, y - 1), Direction::NorthEast),
        (-1, 1) => ((x, y), Direction::NorthWest),
        _ => ((x + 1, y - 1), Direction::NorthWest),
    }
}

/// The unit edges of a straight line through a point in direction `0`, as
/// [`StructureEdges::around`] counts them.
const STRAIGHT_PAIR: u8 = 0b1_0001;

/// The constraint graph of a map on the quarter lattice (D-4): terrain from the whole-cell
/// [`EdgeGrid`], structures from [`StructureEdges`], each unit edge of the stronger kind.
struct ConstraintGraph<'a> {
    terrain: &'a EdgeGrid,
    structures: StructureEdges,
}

impl ConstraintGraph<'_> {
    /// The kind of the unit edge from lattice point `p` one step along `(dx, dy)`, if any.
    fn kind(&self, p: (i32, i32), (dx, dy): (i32, i32)) -> Option<EdgeKind> {
        let (start, direction) = canonical(p, (dx, dy));
        let structure = self
            .structures
            .contains(start, direction)
            .then_some(EdgeKind::Seam);
        stronger(self.terrain_kind(p, (dx, dy)), structure)
    }

    /// The terrain kind of a unit edge: that of the whole-cell edge containing it, if it lies on
    /// a cell line; a diagonal edge is terrain exactly when it lies on a diagonal cut's foot
    /// ([`EdgeGrid::diagonal_kind`]).
    fn terrain_kind(&self, (x, y): (i32, i32), (dx, dy): (i32, i32)) -> Option<EdgeKind> {
        let cell = |v: i32| usize::try_from(v.div_euclid(LATTICE_PER_CELL)).ok();
        match (dx, dy) {
            (1 | -1, 0) if y.rem_euclid(LATTICE_PER_CELL) == 0 => {
                let column = cell(x.min(x + dx))?;
                self.terrain.east(column, cell(y)?)
            }
            (0, 1 | -1) if x.rem_euclid(LATTICE_PER_CELL) == 0 => {
                let row = cell(y.min(y + dy))?;
                self.terrain.north(cell(x)?, row)
            }
            (1 | -1, 1 | -1) => self.terrain.diagonal_kind((x, y), (dx, dy)),
            _ => None,
        }
    }

    /// Whether lattice point `p` of the map must be a mesh vertex: its incident unit edges are not
    /// exactly one straight pair of one kind.
    // PERFORMANCE RATIONALE:
    // Why: A rebuild asks this of every quarter point of every footprint's rectangle and along
    //      every run round it, and eight separate kinds each took a fifth of the rebuild.
    // What: A point that is no cell corner and in no clipped cell has at most one terrain line,
    //      straight through it and of one kind, and otherwise structure edges, all `Seam`: its
    //      edges as a set of eight bits decide.
    // Trade-off: A second form of the rule for such points; a test compares the two everywhere.
    fn is_vertex(&self, p: (i32, i32)) -> bool {
        let (x, y) = p;
        let (whole_x, whole_y) = (x % LATTICE_PER_CELL == 0, y % LATTICE_PER_CELL == 0);
        if (whole_x && whole_y) || self.terrain.clip_near(p) {
            return self.is_vertex_by_kinds(p);
        }
        let mut edges = self.structures.around(p);
        if whole_x && self.terrain_kind(p, Direction::North.step()).is_some() {
            edges |= STRAIGHT_PAIR << Direction::North.index();
        }
        if whole_y && self.terrain_kind(p, Direction::East.step()).is_some() {
            edges |= STRAIGHT_PAIR << Direction::East.index();
        }
        edges != 0 && !(0..4).any(|d| edges == STRAIGHT_PAIR << d)
    }

    /// [`Self::is_vertex`] from the kinds of the eight unit edges at `p`, for any point.
    fn is_vertex_by_kinds(&self, p: (i32, i32)) -> bool {
        let steps = [
            (1, 0),
            (0, 1),
            (1, 1),
            (-1, 1),
            (-1, 0),
            (0, -1),
            (-1, -1),
            (1, -1),
        ];
        let kinds = steps.map(|step| self.kind(p, step));
        let count = kinds.iter().filter(|k| k.is_some()).count();
        if count == 0 {
            return false;
        }
        let straight = count == 2 && (0..4).any(|d| kinds[d].is_some() && kinds[d] == kinds[d + 4]);
        !straight
    }

    /// Appends the maximal runs from the vertex `from`, directions east, north, north-east and
    /// north-west (D-4).
    fn push_runs(&self, from: LatticePoint, runs: &mut Vec<ConstraintRun>) {
        for direction in Direction::ALL {
            let step = direction.step();
            let Some(kind) = self.kind((from.x, from.y), step) else {
                continue;
            };
            let mut to = (from.x + step.0, from.y + step.1);
            while !self.is_vertex(to) {
                to = (to.0 + step.0, to.1 + step.1);
            }
            runs.push(ConstraintRun {
                from,
                to: LatticePoint::new(to.0, to.1),
                kind,
            });
        }
    }
}

/// Whether ground movement finds a structure or a resource node on `cell` of `map`. An open
/// footprint is no structure to it (plan `2026-12-15-swarm-playable` D-8).
fn holds_structure(map: &GameMap, cell: &MapCell) -> bool {
    map.structure_blocks_cell(cell) || cell.flags.contains(CellFlags::OCCUPIED_BY_RESOURCE)
}

fn classify_cell(map: &GameMap, x: usize, y: usize) -> CellClass {
    let (cx, cy) = (
        u32::try_from(x).unwrap_or(u32::MAX),
        u32::try_from(y).unwrap_or(u32::MAX),
    );
    match map.cell(cx, cy) {
        Ok(cell) => CellClass {
            usable: map.terrain_step_is_connected((cx, cy), (cx, cy)),
            level: cell.cliff_level.0,
            ramp: cell.ramp,
        },
        Err(_) => CellClass {
            usable: false,
            level: 0,
            ramp: None,
        },
    }
}

/// The bit of corner direction `dir` within a [`BevelCorners`] set.
fn bevel_bit(dir: (i8, i8)) -> u8 {
    BevelCorners::from_bits(0b1111)
        .directions()
        .position(|d| d == dir)
        .map_or(0, |bit| 1 << bit)
}

/// The terrain kind of the whole-cell edge between cells `cell_a` and `cell_b` for movers of
/// `class`: none inside usable terrain of one tag, `Seam` between connected cells of different
/// tags, `Wall` where `class` cannot cross.
fn edge_kind(
    map: &GameMap,
    class: TerrainClass,
    a: CellClass,
    b: CellClass,
    cell_a: (usize, usize),
    cell_b: (usize, usize),
) -> Option<EdgeKind> {
    if !a.usable && !b.usable {
        return None;
    }
    let to_cell = |c: (usize, usize)| {
        (
            u32::try_from(c.0).unwrap_or(u32::MAX),
            u32::try_from(c.1).unwrap_or(u32::MAX),
        )
    };
    if !a.usable
        || !b.usable
        || !map.terrain_step_is_connected_in(class, to_cell(cell_a), to_cell(cell_b))
    {
        return Some(EdgeKind::Wall);
    }
    // Structures add their own geometry (`StructureEdges`); the edge grid is terrain only.
    if a.level != b.level || a.ramp != b.ramp {
        return Some(EdgeKind::Seam);
    }
    None
}

impl NavMesh {
    /// Builds the ground mesh of `map` as it stands, structures included (D-2, D-8):
    /// [`Self::build_for`] with [`TerrainClass::GROUND`].
    ///
    /// # Errors
    /// As [`Self::build_for`].
    pub fn build(map: &GameMap) -> Result<Self, NavMeshError> {
        Self::build_for(map, TerrainClass::GROUND)
    }

    /// Builds the mesh of `map` as it stands, structures included, for movers of `class` (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-2, D-3; module docs, "Terrain classes").
    ///
    /// # Errors
    /// [`NavMeshError::TooLarge`] for a map side above [`NAV_MESH_MAX_DIMENSION`];
    /// [`NavMeshError::ConstraintRecovery`] if a constraint could not be inserted, which the
    /// constraint rules exclude.
    pub fn build_for(map: &GameMap, class: TerrainClass) -> Result<Self, NavMeshError> {
        Self::build_on(&MeshTerrain::new(map, class)?, map)
    }

    /// Builds the mesh of `map` as it stands, structures included, for the movers of `terrain`,
    /// which is that of `map`: what [`Self::build_for`] builds, without asking the terrain again.
    ///
    /// # Errors
    /// [`NavMeshError::ConstraintRecovery`] as [`Self::build_for`].
    pub(crate) fn build_on(terrain: &MeshTerrain, map: &GameMap) -> Result<Self, NavMeshError> {
        // An open footprint (plan `2026-12-15-swarm-playable` D-8) is no obstacle.
        let footprints: Vec<PlacedFootprint> = ground_blocking_footprints(map).collect();
        let graph = ConstraintGraph {
            terrain: &terrain.edges,
            structures: StructureEdges::of(map, &footprints),
        };
        let mut tri = Triangulation::rectangle(
            signed(map.width()) * LATTICE_PER_CELL,
            signed(map.height()) * LATTICE_PER_CELL,
        );
        // Each inserted vertex's index, keyed by `(y, x)`; the rectangle's corners come first.
        let mut index: Vec<((i32, i32), u32)> = tri
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| ((p.y, p.x), u32::try_from(i).unwrap_or(NONE)))
            .collect();
        let vertices = terrain.vertices_with(&graph, &footprints);
        let mut hint = 0;
        for &p in &vertices {
            let before = tri.points.len();
            hint = tri.insert_point(p, hint);
            if tri.points.len() > before {
                index.push(((p.y, p.x), u32::try_from(before).unwrap_or(NONE)));
            }
        }
        index.sort_unstable();
        let runs = terrain.runs_with(&graph, &vertices);
        for run in &runs {
            let index_of = |p: LatticePoint| {
                index
                    .binary_search_by_key(&(p.y, p.x), |&(key, _)| key)
                    .map_or(NONE, |i| index[i].1)
            };
            if !tri.insert_constraint(index_of(run.from), index_of(run.to), run.kind) {
                return Err(NavMeshError::ConstraintRecovery {
                    from: run.from,
                    to: run.to,
                });
            }
        }
        tri.make_delaunay();
        Ok(Self::finish(map, terrain, tri, runs))
    }

    fn finish(
        map: &GameMap,
        terrain: &MeshTerrain,
        tri: Triangulation,
        runs: Vec<ConstraintRun>,
    ) -> Self {
        let mut mesh = Self {
            class: terrain.class,
            width: map.width(),
            height: map.height(),
            vertices: tri.points,
            triangles: tri.triangles,
            adjacent: tri.adjacent,
            kinds: tri.kinds,
            labels: Vec::new(),
            vertex_triangle: tri.vertex_triangle,
            cell_triangle: Vec::new(),
            widths: Vec::new(),
            vertex_obstacle: Vec::new(),
            contact_free: terrain.contact_free_with(map),
            runs,
        };
        mesh.labels = (0..mesh.triangles.len())
            .map(|t| mesh.label_triangle(map, &terrain.edges, t))
            .collect();
        mesh.index_cells();
        let all_known = |t: u32| mesh.labels[t as usize].kind == TriangleKind::Open;
        mesh.vertex_obstacle = (0..mesh.vertices.len())
            .map(|v| mesh.vertex_blocks(u32::try_from(v).unwrap_or(NONE), all_known))
            .collect();
        let obstacle = |v: u32| mesh.vertex_obstacle[v as usize];
        mesh.widths = (0..mesh.triangles.len())
            .map(|t| {
                let t = u32::try_from(t).unwrap_or(NONE);
                if all_known(t) {
                    [0, 1, 2].map(|k| mesh.width_at(t, k, all_known, obstacle))
                } else {
                    [SquaredWidth::whole(0); 3]
                }
            })
            .collect();
        mesh
    }

    fn label_triangle(&self, map: &GameMap, edges: &EdgeGrid, t: usize) -> TriangleLabel {
        let [a, b, c] = self.triangles[t].map(|v| self.vertices[v as usize]);
        let (sx, sy) = (
            i64::from(a.x) + i64::from(b.x) + i64::from(c.x),
            i64::from(a.y) + i64::from(b.y) + i64::from(c.y),
        );
        // The centroid is the sum over three, in lattice units: its cell is the sum over
        // `3 * LATTICE_PER_CELL`, floored.
        let per_cell = 3 * i64::from(LATTICE_PER_CELL);
        let cx = u32::try_from(sx.div_euclid(per_cell))
            .unwrap_or(0)
            .min(self.width - 1);
        let cy = u32::try_from(sy.div_euclid(per_cell))
            .unwrap_or(0)
            .min(self.height - 1);
        let class = edges.cells[cy as usize * edges.width + cx as usize];
        // A triangle in a structure's cell is the structure's when its centroid lies inside the
        // shape (exact on three times the centroid, D-4); a centroid is never on a constraint.
        let cell = map.cell(cx, cy).ok();
        // A standing node's triangles are the node's, tested first: a geyser under an
        // extractor stays closed to a player who does not know the extractor (D-5 M1).
        let resource = cell
            .and_then(|cell| cell.occupying_resource)
            .filter(|node| {
                map.resources()
                    .get(node.0 as usize)
                    .and_then(|resource| resource.placed)
                    .is_some_and(|placed| placed.footprint.contains_open_scaled(sx, sy, 3))
            });
        // An open footprint's triangles are ground (plan `2026-12-15-swarm-playable` D-8): the
        // structure stays a target through the structure list, not through its triangles.
        let occupant = cell
            .and_then(|cell| cell.occupying_structure)
            .and_then(|id| map.structures().get(&id))
            .filter(|placed| placed.blocks_ground())
            .filter(|placed| placed.contains_open_scaled(sx, sy, 3));
        // A triangle beyond a cut's foot or a bevel's toe is terrain no ground unit enters (plan
        // `2026-12-02-diagonal-cliff-walkability` D-2, D-3 item 5, Amendment 3 D-3′ item 5),
        // unless the clip is open to the mesh's class (plan `2026-12-10-cliff-walkers-and-jumpers`
        // D-2), where it is the clipped cell's terrain:
        // exact on three times the centroid, which never lies on a foot or toe, a constraint.
        // It is tested before the occupants: terrain is known to every player, so a bevel
        // triangle under a structure stays closed to a request that does not know the structure.
        let beyond_foot = edges.beyond_a_clip((cx as usize, cy as usize), (sx, sy), 3);
        let kind = if beyond_foot {
            TriangleKind::Blocked
        } else if let Some(node) = resource {
            TriangleKind::Resource(node)
        } else if let Some(placed) = occupant {
            TriangleKind::Structure(placed.id)
        } else if class.usable {
            TriangleKind::Open
        } else {
            TriangleKind::Blocked
        };
        TriangleLabel {
            kind,
            cliff_level: class.level,
            ramp: class.ramp,
            cell: cy * self.width + cx,
        }
    }

    fn index_cells(&mut self) {
        let mut hint = 0;
        let mut index = Vec::with_capacity((self.width as usize) * (self.height as usize));
        for y in 0..self.height {
            for x in 0..self.width {
                let centre = QPoint {
                    x: (i64::from(x) << predicates::Q_BITS) + (1 << (predicates::Q_BITS - 1)),
                    y: (i64::from(y) << predicates::Q_BITS) + (1 << (predicates::Q_BITS - 1)),
                };
                hint = self.walk(centre, hint);
                index.push(hint);
            }
        }
        self.cell_triangle = index;
    }

    /// The terrain class whose movers this mesh describes ([`Self::build_for`]).
    #[must_use]
    pub fn class(&self) -> TerrainClass {
        self.class
    }

    /// Map width in cells.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Map height in cells.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Number of vertices.
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Number of triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// Every vertex, in index order.
    #[must_use]
    pub fn vertices(&self) -> &[LatticePoint] {
        &self.vertices
    }

    /// Counter-clockwise vertex indices of triangle `t`.
    #[must_use]
    pub fn triangle_vertices(&self, t: u32) -> [u32; 3] {
        self.triangles[t as usize]
    }

    /// Neighbours of triangle `t` across the edges opposite its local vertices; `u32::MAX` on
    /// the map border.
    #[must_use]
    pub fn triangle_neighbors(&self, t: u32) -> [u32; 3] {
        self.adjacent[t as usize]
    }

    /// Kinds of the edges of `t` opposite its local vertices.
    #[must_use]
    pub fn edge_kinds(&self, t: u32) -> [EdgeKind; 3] {
        self.kinds[t as usize]
    }

    /// Label of triangle `t`.
    #[must_use]
    pub fn label(&self, t: u32) -> TriangleLabel {
        self.labels[t as usize]
    }

    /// The maximal constraint runs the mesh was built from.
    #[must_use]
    pub fn constraint_runs(&self) -> &[ConstraintRun] {
        &self.runs
    }

    /// Lattice position of vertex `v`.
    #[must_use]
    pub fn vertex(&self, v: u32) -> LatticePoint {
        self.vertices[v as usize]
    }

    pub(crate) fn corner(&self, t: u32, k: usize) -> LatticePoint {
        self.vertices[self.triangles[t as usize][k] as usize]
    }

    /// A 64-bit FNV-1a digest of the whole mesh, for determinism checks across targets.
    ///
    /// The digest is independent of the lattice's unit (plan `2026-11-18-contour-footprints`
    /// D-3): it eats each vertex as its raw Q32.32 world position and each width as its value in
    /// cells squared, reduced to lowest terms. A mesh whose coordinates are rescaled without
    /// changing its geometry therefore keeps its digest.
    #[must_use]
    pub fn digest(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut eat = |value: u64| {
            for byte in value.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for v in &self.vertices {
            let world = v.to_sim();
            eat(world.x.raw().unsigned_abs());
            eat(world.y.raw().unsigned_abs());
        }
        for t in 0..self.triangles.len() {
            for k in 0..3 {
                eat(u64::from(self.triangles[t][k]));
                eat(u64::from(self.adjacent[t][k]));
                eat(edge_kind_code(self.kinds[t][k]));
                let (num, den) = self.widths[t][k].reduced_parts();
                eat(num);
                eat(den);
            }
            let label = self.labels[t];
            eat(match label.kind {
                TriangleKind::Blocked => 0,
                TriangleKind::Open => 1,
                TriangleKind::Structure(id) => 2 + u64::from(id.0),
                TriangleKind::Resource(node) => (1 << 33) + u64::from(node.0),
            });
            eat(u64::from(label.cliff_level) << 8 | label.ramp.map_or(0, |r| 1 + r as u64));
            eat(u64::from(label.cell));
        }
        hash
    }

    /// Triangle containing the world point `p`, or `None` off the map. A point on an edge or
    /// vertex reports one of the triangles touching it, deterministically.
    #[must_use]
    pub fn locate(&self, p: SimVec2) -> Option<u32> {
        let q = QPoint::from_sim(p);
        let limit_x = i64::from(self.width) << predicates::Q_BITS;
        let limit_y = i64::from(self.height) << predicates::Q_BITS;
        if q.x < 0 || q.y < 0 || q.x > limit_x || q.y > limit_y {
            return None;
        }
        let cx = u32::try_from(q.x >> predicates::Q_BITS)
            .unwrap_or(0)
            .min(self.width - 1);
        let cy = u32::try_from(q.y >> predicates::Q_BITS)
            .unwrap_or(0)
            .min(self.height - 1);
        let hint = self.cell_triangle[(cy * self.width + cx) as usize];
        Some(self.walk(q, hint))
    }

    /// Visibility walk from `hint` to a triangle containing `p` (D-5's jump-and-walk).
    // PERFORMANCE RATIONALE:
    // Why: A constrained triangulation can make a deterministic visibility walk cycle, and a
    // scan of every triangle per lookup would make point location O(triangles).
    // What: Start from the triangle of the point's cell, rotate the first edge tested each step
    // so the walk cannot cycle in practice, and fall back to a scan after a step cap.
    // Trade-off: An O(triangles) worst case that the cap bounds, for O(1) typical lookups.
    pub(crate) fn walk(&self, p: QPoint, hint: u32) -> u32 {
        let mut t = hint;
        let cap = 2 * self.triangles.len() + 16;
        'walk: for step in 0..cap {
            for j in 0..3 {
                let k = (j + step) % 3;
                let (a, b) = (
                    self.corner(t, next(k)).to_q(),
                    self.corner(t, prev(k)).to_q(),
                );
                if orient_q(a, b, p) < 0 {
                    let n = self.adjacent[t as usize][k];
                    if n == NONE {
                        break 'walk;
                    }
                    t = n;
                    continue 'walk;
                }
            }
            return t;
        }
        (0..self.triangles.len())
            .map(|t| u32::try_from(t).unwrap_or(NONE))
            .find(|&t| {
                (0..3).all(|k| {
                    orient_q(
                        self.corner(t, next(k)).to_q(),
                        self.corner(t, prev(k)).to_q(),
                        p,
                    ) >= 0
                })
            })
            .unwrap_or(hint)
    }

    /// Whether the edge opposite `k` in `t` blocks a request whose open triangles are `open`.
    pub(crate) fn edge_blocks(&self, t: u32, k: usize, open: impl Fn(u32) -> bool) -> bool {
        let n = self.adjacent[t as usize][k];
        n == NONE || self.kinds[t as usize][k] == EdgeKind::Wall || !open(t) || !open(n)
    }

    /// Whether no edge that blocks a request knowing every structure lies within the axis-aligned
    /// box `[min(a.x, b.x) - radius, max(a.x, b.x) + radius] × [min(a.y, b.y) - radius,
    /// max(a.y, b.y) + radius]`: every cell the closed box touches is open with no blocking side.
    /// `false` when the box leaves the map or a coordinate overflows. Exact: `true` implies that
    /// a disc of `radius` sweeping from `a` to `b` stays in open triangles and touches no blocking
    /// edge; `false` decides nothing.
    #[must_use]
    pub fn contact_free_box(
        &self,
        map: &GameMap,
        a: SimVec2,
        b: SimVec2,
        radius: SimScalar,
    ) -> bool {
        let (min_x, max_x) = (a.x.min(b.x), a.x.max(b.x));
        let (min_y, max_y) = (a.y.min(b.y), a.y.max(b.y));
        let (Some(lx), Some(ly), Some(hx), Some(hy)) = (
            min_x.checked_sub(radius),
            min_y.checked_sub(radius),
            max_x.checked_add(radius),
            max_y.checked_add(radius),
        ) else {
            return false;
        };
        let (Ok((x0, y0)), Ok((x1, y1))) = (
            map.world_to_cell(SimVec2::new(lx, ly)),
            map.world_to_cell(SimVec2::new(hx, hy)),
        ) else {
            return false;
        };
        let width = self.width as usize;
        (y0..=y1).all(|y| {
            let row = y as usize * width;
            (x0..=x1).all(|x| {
                self.contact_free
                    .get(row + x as usize)
                    .copied()
                    .unwrap_or(false)
            })
        })
    }

    /// Whether no edge that blocks a request knowing every structure lies within the square of
    /// half-side `radius` world units round `p`: every cell the square touches (its boundary
    /// included) is open with no blocking side. `false` when the square leaves the map or a
    /// coordinate overflows. Exact: `true` implies that no blocking edge lies within `radius`
    /// of `p`; `false` decides nothing. `Pathfinder::wall_contact` answers `None` without a flood
    /// when this holds for an all-known request; public so tests compare it with the exhaustive
    /// reference.
    #[must_use]
    pub fn contact_free_near(&self, map: &GameMap, p: SimVec2, radius: SimScalar) -> bool {
        self.contact_free_box(map, p, p, radius)
    }

    /// Whether some edge at vertex `v` blocks: whether `v` is an obstacle point.
    pub(crate) fn vertex_blocks(&self, v: u32, open: impl Fn(u32) -> bool + Copy) -> bool {
        let start = self.vertex_triangle[v as usize];
        let mut t = start;
        for _ in 0..self.triangles.len() {
            let Some(i) = self.triangles[t as usize].iter().position(|&w| w == v) else {
                return true;
            };
            if self.edge_blocks(t, next(i), open) || self.edge_blocks(t, prev(i), open) {
                return true;
            }
            t = self.adjacent[t as usize][next(i)];
            if t == start {
                return false;
            }
        }
        true
    }

    /// Demyen and Buro's width between the two edges at corner `k` of `t` (D-4), in cells
    /// squared, for a request whose open triangles are `open` and whose obstacle points
    /// ([`Self::vertex_blocks`]) are `obstacle`.
    ///
    /// A corner that is not an obstacle point bounds nothing and reports
    /// [`SquaredWidth::UNBOUNDED`]. The obstacles on its two sides are then compared at no
    /// corner, so the width test is only a necessary condition on a passage through such a
    /// corner: the flood of the nearest reachable point may enter it, and the point it returns
    /// is held to the segment predicate.
    pub(crate) fn width_at(
        &self,
        t: u32,
        k: usize,
        open: impl Fn(u32) -> bool + Copy,
        obstacle: impl Fn(u32) -> bool,
    ) -> SquaredWidth {
        let tv = self.triangles[t as usize];
        if !obstacle(tv[k]) {
            return SquaredWidth::UNBOUNDED;
        }
        let (c, a, b) = (
            self.corner(t, k),
            self.corner(t, next(k)),
            self.corner(t, prev(k)),
        );
        let mut d = SquaredWidth::UNBOUNDED;
        if obstacle(tv[next(k)]) {
            d = d.min(lattice_distance_sq(c, a));
        }
        if obstacle(tv[prev(k)]) {
            d = d.min(lattice_distance_sq(c, b));
        }
        if lattice_dot(a, c, b) <= 0 || lattice_dot(b, c, a) <= 0 {
            return d;
        }
        if self.edge_blocks(t, k, open) {
            return d.min(lattice_point_segment_width(c, a, b));
        }
        self.search_width(c, t, k, d, open, 0)
    }

    /// Demyen and Buro's `SearchWidth`: the nearest obstacle to `c` beyond edge `k` of `t`.
    fn search_width(
        &self,
        c: LatticePoint,
        t: u32,
        k: usize,
        d: SquaredWidth,
        open: impl Fn(u32) -> bool + Copy,
        depth: u32,
    ) -> SquaredWidth {
        let (u, v) = (self.corner(t, next(k)), self.corner(t, prev(k)));
        if lattice_dot(u, c, v) <= 0 || lattice_dot(v, c, u) <= 0 {
            return d;
        }
        let here = lattice_point_segment_width(c, u, v);
        if !here.less_than(d) {
            return d;
        }
        if self.edge_blocks(t, k, open) || depth >= WIDTH_SEARCH_DEPTH {
            // At the depth cap the edge is treated as an obstacle: the width can only shrink.
            return here;
        }
        let n = self.adjacent[t as usize][k];
        let q = self.triangles[t as usize][next(k)];
        let j = self.triangles[n as usize]
            .iter()
            .position(|&w| w == q)
            .map_or(0, next);
        let d = self.search_width(c, n, next(j), d, open, depth + 1);
        self.search_width(c, n, prev(j), d, open, depth + 1)
    }
}

/// Recursion bound of the width search; deeper edges count as obstacles (conservative).
const WIDTH_SEARCH_DEPTH: u32 = 48;

fn edge_kind_code(kind: EdgeKind) -> u64 {
    match kind {
        EdgeKind::Free => 0,
        EdgeKind::Seam => 1,
        EdgeKind::Wall => 2,
    }
}

/// Which triangles a request may enter, by the knowledge rules of
/// [`PathRequestWithVision`] (invariants 1 and 2).
pub(crate) struct Access<'a> {
    mesh: &'a NavMesh,
    map: &'a GameMap,
    request: &'a PathRequestWithVision<'a>,
    start_cell: Option<(u32, u32)>,
    start_level: u8,
}

impl<'a> Access<'a> {
    pub(crate) fn new(
        mesh: &'a NavMesh,
        map: &'a GameMap,
        request: &'a PathRequestWithVision<'a>,
    ) -> Self {
        let start_cell = map.world_to_cell(request.start).ok();
        let start_level = start_cell
            .and_then(|(x, y)| map.cell(x, y).ok())
            .map_or(0, |cell| cell.cliff_level.0);
        Self {
            mesh,
            map,
            request,
            start_cell,
            start_level,
        }
    }

    /// Whether every structure counts as known and no exploration rule applies, so the cached
    /// widths are this request's widths.
    pub(crate) fn is_all_known(&self) -> bool {
        self.request.vision.is_none()
            && self.request.known_structures.is_none()
            && !self.request.block_unexplored_ramps
    }

    /// Whether the request may enter triangle `t`.
    pub(crate) fn open(&self, t: u32) -> bool {
        let label = self.mesh.labels[t as usize];
        let passable = match label.kind {
            // Resource nodes are public: closed to every request (D-9).
            TriangleKind::Blocked | TriangleKind::Resource(_) => false,
            TriangleKind::Open => true,
            TriangleKind::Structure(_) => !self.structure_known(label.cell),
        };
        passable && !self.unexplored_block(t, label)
    }

    fn structure_known(&self, cell: u32) -> bool {
        if let Some(mask) = self.request.known_structures {
            mask.get(cell as usize).copied().unwrap_or(false)
        } else if let Some(vision) = self.request.vision {
            let width = self.mesh.width;
            vision.visibility_at(cell % width, cell / width) == VisibilityState::Visible
        } else {
            true
        }
    }

    /// Invariant 1, per triangle: a ramp or higher-ground triangle is closed when any cell of
    /// its terrain under its bounding box is unexplored. This is coarser than the grid's
    /// per-cell rule (a recorded deviation); no production caller sets the flag.
    fn unexplored_block(&self, t: u32, label: TriangleLabel) -> bool {
        let (true, Some(vision)) = (self.request.block_unexplored_ramps, self.request.vision)
        else {
            return false;
        };
        if label.ramp.is_none() && label.cliff_level <= self.start_level {
            return false;
        }
        // The triangle's bounding box in lattice units, widened to whole cells: cells
        // `min..max` cover it.
        let corners = self.mesh.triangles[t as usize].map(|v| self.mesh.vertices[v as usize]);
        let floor_cell = |v: i32| v.div_euclid(LATTICE_PER_CELL);
        let ceil_cell = |v: i32| (v + LATTICE_PER_CELL - 1).div_euclid(LATTICE_PER_CELL);
        let min_x = corners
            .iter()
            .map(|p| floor_cell(p.x))
            .min()
            .unwrap_or(0)
            .max(0);
        let max_x = corners.iter().map(|p| ceil_cell(p.x)).max().unwrap_or(0);
        let min_y = corners
            .iter()
            .map(|p| floor_cell(p.y))
            .min()
            .unwrap_or(0)
            .max(0);
        let max_y = corners.iter().map(|p| ceil_cell(p.y)).max().unwrap_or(0);
        for y in min_y..max_y {
            for x in min_x..max_x {
                let cell = (x.unsigned_abs(), y.unsigned_abs());
                if Some(cell) == self.start_cell {
                    continue;
                }
                let same_terrain = self
                    .map
                    .cell(cell.0, cell.1)
                    .is_ok_and(|c| c.ramp == label.ramp && c.cliff_level.0 == label.cliff_level);
                if same_terrain
                    && vision.visibility_at(cell.0, cell.1) == VisibilityState::Unexplored
                {
                    return true;
                }
            }
        }
        false
    }

    /// Width at corner `k` of `t` for this request.
    pub(crate) fn width(&self, t: u32, k: usize) -> SquaredWidth {
        if self.is_all_known() {
            self.mesh.widths[t as usize][k]
        } else {
            let open = |u| self.open(u);
            let obstacle = |v| self.mesh.vertex_blocks(v, open);
            self.mesh.width_at(t, k, open, obstacle)
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "tests: a shipped map or fixture that does not build is a failed test"
)]
mod edge_lookup_tests {
    //! The structure edge table against the sorted edge list it replaced (plan
    //! `2026-11-20-resource-footprints` Amendment 5, B-155), kept here as the oracle: every unit
    //! edge kind of random layouts with terrain, structures and resource nodes must agree.

    use super::*;
    use crate::footprint::{ResourceFootprint, ResourceFootprints};
    use crate::grid::{ResourceKind, ResourceNode};
    use crate::map_format::MapFile;
    use crate::StructureFootprint;
    use proptest::prelude::*;
    use rand::{Rng, SeedableRng};
    use rand_chacha::ChaCha8Rng;
    use sim_types::{EntityId, FootprintShape, QuarterOutline, ResourceNodeId};

    /// The eight unit lattice steps.
    const STEPS: [(i32, i32); 8] = [
        (1, 0),
        (0, 1),
        (1, 1),
        (-1, 1),
        (-1, 0),
        (0, -1),
        (-1, -1),
        (1, -1),
    ];

    /// The lookup before B-155: the structure edges sorted by start point and direction and
    /// searched by bisection, over the same terrain.
    struct Oracle<'a> {
        graph: &'a ConstraintGraph<'a>,
        edges: Vec<((i32, i32), Direction)>,
    }

    impl<'a> Oracle<'a> {
        fn new(map: &GameMap, graph: &'a ConstraintGraph<'a>) -> Self {
            let mut edges = Vec::new();
            let mut push = |start, direction| edges.push((start, direction));
            for placed in map.ground_blocking_structures() {
                footprint_edges(&placed.footprint(), &mut push);
            }
            for resource in map.resources() {
                if let Some(placed) = resource.placed {
                    footprint_edges(&placed.footprint, &mut push);
                }
            }
            edges.sort_unstable();
            edges.dedup();
            Self { graph, edges }
        }

        fn kind(&self, p: (i32, i32), step: (i32, i32)) -> Option<EdgeKind> {
            let structure = self
                .edges
                .binary_search(&canonical(p, step))
                .is_ok()
                .then_some(EdgeKind::Seam);
            stronger(self.graph.terrain_kind(p, step), structure)
        }
    }

    fn standing(map: &GameMap) -> Vec<PlacedFootprint> {
        ground_blocking_footprints(map).collect()
    }

    /// Asserts that the vertices, runs and contact-free cells taken from the kept terrain are
    /// those the definitions give when every candidate point and every cell of `map` is asked.
    fn assert_the_kept_terrain_hides_nothing(map: &GameMap, class: TerrainClass) {
        let terrain = MeshTerrain::new(map, class).expect("invariant: a small map");
        let footprints = standing(map);
        let graph = ConstraintGraph {
            terrain: &terrain.edges,
            structures: StructureEdges::of(map, &footprints),
        };
        for y in 0..=signed(map.height()) * LATTICE_PER_CELL {
            for x in 0..=signed(map.width()) * LATTICE_PER_CELL {
                let vertex = graph.is_vertex_by_kinds((x, y));
                assert_eq!(graph.is_vertex((x, y)), vertex, "({x}, {y}), {class:?}");
            }
        }
        let mut points: Vec<(i32, i32)> = (0..=signed(map.height()))
            .flat_map(|y| (0..=signed(map.width())).map(move |x| (y, x)))
            .map(|(y, x)| (y * LATTICE_PER_CELL, x * LATTICE_PER_CELL))
            .collect();
        for footprint in &footprints {
            let (left, top) = footprint.top_left;
            let corner = LatticePoint::cell_corner(signed(left), signed(top));
            for y in 0..=i32::from(footprint.height) * LATTICE_PER_CELL {
                for x in 0..=i32::from(footprint.width) * LATTICE_PER_CELL {
                    points.push((corner.y + y, corner.x + x));
                }
            }
        }
        points.sort_unstable();
        points.dedup();
        let mut toe_ends: Vec<(i32, i32)> = terrain.edges.toe_ends().map(|(x, y)| (y, x)).collect();
        toe_ends.sort_unstable();
        toe_ends.dedup();
        toe_ends.retain(|key| points.binary_search(key).is_err());
        let expected: Vec<LatticePoint> = points
            .into_iter()
            .chain(toe_ends)
            .filter(|&(y, x)| graph.is_vertex((x, y)))
            .map(|(y, x)| LatticePoint::new(x, y))
            .collect();
        let vertices = terrain.vertices_with(&graph, &footprints);
        assert_eq!(vertices, expected, "the vertices of {class:?}");

        let mut runs = Vec::new();
        for &from in &vertices {
            graph.push_runs(from, &mut runs);
        }
        assert_eq!(terrain.runs_with(&graph, &vertices), runs, "{class:?}");

        let (w, h) = (map.width() as usize, map.height() as usize);
        let holds = |x: usize, y: usize| holds_structure(map, &map.cells()[y * w + x]);
        let blocks = |kind: Option<EdgeKind>, beyond: Option<(usize, usize)>| {
            kind == Some(EdgeKind::Wall) || beyond.is_some_and(|(x, y)| holds(x, y))
        };
        let free: Vec<bool> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let edges = &terrain.edges;
                classify_cell(map, x, y).usable
                    && !holds(x, y)
                    && !edges.clipped(x, y)
                    && !blocks(edges.east(x, y), y.checked_sub(1).map(|y| (x, y)))
                    && !blocks(edges.east(x, y + 1), (y + 1 < h).then_some((x, y + 1)))
                    && !blocks(edges.north(x, y), x.checked_sub(1).map(|x| (x, y)))
                    && !blocks(edges.north(x + 1, y), (x + 1 < w).then_some((x + 1, y)))
            })
            .collect();
        assert_eq!(terrain.contact_free_with(map), free, "{class:?}");
    }

    /// Asserts that the table and the oracle agree on every unit edge from every lattice point
    /// of `map` and of a two-point margin around it; returns the number of structure edges.
    fn assert_lookups_agree(map: &GameMap) -> usize {
        let terrain = EdgeGrid::new(map, TerrainClass::GROUND);
        let graph = ConstraintGraph {
            terrain: &terrain,
            structures: StructureEdges::of(map, &standing(map)),
        };
        let oracle = Oracle::new(map, &graph);
        let (w, h) = (
            signed(map.width()) * LATTICE_PER_CELL,
            signed(map.height()) * LATTICE_PER_CELL,
        );
        for y in -2..=h + 2 {
            for x in -2..=w + 2 {
                for step in STEPS {
                    assert_eq!(
                        graph.kind((x, y), step),
                        oracle.kind((x, y), step),
                        "unit edge from ({x}, {y}) along {step:?}"
                    );
                }
            }
        }
        oracle.edges.len()
    }

    /// The 5.0.14 geyser outline in quarter cells, as the shipped catalog has it.
    fn geyser_outline() -> FootprintShape {
        FootprintShape::Outline(
            QuarterOutline::new(&[
                (-2, -4),
                (-3, -5),
                (-5, -3),
                (-4, -2),
                (-4, 2),
                (-5, 3),
                (-3, 5),
                (-2, 4),
                (2, 4),
                (3, 5),
                (5, 3),
                (4, 2),
                (4, -2),
                (5, -3),
                (3, -5),
                (2, -4),
            ])
            .expect("invariant: sixteen vertices fit an outline"),
        )
    }

    /// Minerals a 2×1 box anchored on the west cell, gas the 3×3 outline centred on its anchor.
    fn table() -> ResourceFootprints {
        ResourceFootprints::new(vec![
            (
                ResourceKind::Mineral,
                ResourceFootprint {
                    cells: (0, 0, 2, 1),
                    shape: FootprintShape::full(2, 1),
                    remove_when_empty: true,
                },
            ),
            (
                ResourceKind::Gas,
                ResourceFootprint {
                    cells: (-1, -1, 3, 3),
                    shape: geyser_outline(),
                    remove_when_empty: false,
                },
            ),
        ])
    }

    /// Structure footprints: full boxes and chamfered boxes of the shipped sizes.
    fn footprint(rng: &mut ChaCha8Rng) -> StructureFootprint {
        const SHAPES: [(u8, u8, u16, u16, u16); 7] = [
            (5, 5, 10, 10, 6),
            (3, 3, 6, 6, 2),
            (3, 3, 6, 6, 3),
            (2, 2, 4, 4, 2),
            (2, 2, 2, 2, 1),
            (1, 1, 2, 2, 0),
            (3, 2, 6, 4, 2),
        ];
        let (width, height, half_width_q, half_height_q, chamfer_q) =
            SHAPES[usize::try_from(rng.gen_range::<u32, _>(0..7)).unwrap_or(0)];
        if rng.gen_bool(0.3) {
            StructureFootprint::square(width, height)
        } else {
            StructureFootprint {
                width,
                height,
                shape: FootprintShape::Box {
                    half_width_q,
                    half_height_q,
                    chamfer_q,
                },
            }
        }
    }

    /// The default arena's cells and nodes, its nodes not placed.
    fn default_arena() -> GameMap {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/default_arena.scmap.ron");
        MapFile::load(&path)
            .expect("invariant: the shipped arena loads")
            .decode()
            .expect("invariant: the shipped arena decodes")
            .to_game_map()
            .expect("invariant: the shipped arena is a valid map")
    }

    /// A random layout on the arena's terrain: its own nodes and up to 24 more, every node that
    /// fits placed, an extractor over the first standing geyser, then up to 16 structures, some
    /// flush with the map border. Returns the map, the standing nodes and the structures.
    fn layout(seed: u64) -> (GameMap, usize, usize) {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let arena = default_arena();
        let (width, height) = (arena.width(), arena.height());
        let mut nodes: Vec<ResourceNode> = arena.resources().to_vec();
        for _ in 0..rng.gen_range::<u32, _>(0..=24) {
            let kind = if rng.gen_bool(0.25) {
                ResourceKind::Gas
            } else {
                ResourceKind::Mineral
            };
            let cell = (
                rng.gen_range::<u32, _>(0..width),
                rng.gen_range::<u32, _>(0..height),
            );
            let half = |v: u32| SimScalar::from_raw((i64::from(v) << 32) + (1 << 31));
            nodes.push(ResourceNode {
                pos: SimVec2::new(half(cell.0), half(cell.1)),
                kind,
                remaining: 1_500,
                cell,
                placed: None,
            });
        }
        let mut map = GameMap::from_cells(
            width,
            height,
            arena.cells().to_vec(),
            nodes,
            arena.watchtowers().to_vec(),
        )
        .expect("invariant: the arena's own size and cells");
        let table = table();
        let count = map.resources().len();
        let ids = (0..count).map(|i| ResourceNodeId(u32::try_from(i).unwrap_or(u32::MAX)));
        let standing = ids
            .filter(|&id| map.place_one_resource_footprint(id, &table).is_ok())
            .count();
        let geyser = (0..count).find(|&i| {
            map.resources()[i].kind == ResourceKind::Gas && map.resources()[i].placed.is_some()
        });
        let mut structures = 0;
        if let Some(i) = geyser {
            let id = ResourceNodeId(u32::try_from(i).unwrap_or(u32::MAX));
            let extractor = StructureFootprint {
                width: 3,
                height: 3,
                shape: geyser_outline(),
            };
            structures += usize::from(
                map.place_structure_over_resource(EntityId(50_000), id, extractor)
                    .is_ok(),
            );
        }
        for attempt in 0..64u32 {
            if structures >= 16 {
                break;
            }
            let footprint = footprint(&mut rng);
            let cell = if rng.gen_bool(0.2) {
                (
                    width - u32::from(footprint.width),
                    rng.gen_range::<u32, _>(0..height),
                )
            } else {
                (
                    rng.gen_range::<u32, _>(0..width),
                    rng.gen_range::<u32, _>(0..height),
                )
            };
            structures += usize::from(
                map.place_structure(EntityId(40_000 + attempt), cell, footprint)
                    .is_ok(),
            );
        }
        (map, standing, structures)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        /// The table answers every unit edge of a random layout as the sorted list did.
        #[test]
        fn the_table_agrees_with_the_sorted_list_on_random_layouts(seed in any::<u64>()) {
            let (map, standing, structures) = layout(seed);
            prop_assert!(standing > 0 && structures > 0, "a layout with nodes and structures");
            let edges = assert_lookups_agree(&map);
            prop_assert!(edges > 0);
        }

        /// What a rebuild takes from the kept terrain is what asking every point gives.
        #[test]
        fn the_kept_terrain_hides_nothing_on_random_layouts(seed in any::<u64>()) {
            let (map, _, _) = layout(seed);
            for step in 0..=2 {
                assert_the_kept_terrain_hides_nothing(&map, TerrainClass::with_step(step));
            }
        }
    }

    /// The shipped arena with its nodes standing: the case B-155 measured.
    #[test]
    fn the_table_agrees_with_the_sorted_list_on_the_arena_with_its_nodes() {
        let mut map = default_arena();
        map.place_resource_footprints(&table())
            .expect("invariant: the arena's nodes fit the test table");
        assert!(assert_lookups_agree(&map) > 0);
    }

    /// A structure flush with the north-east corner has edges on the map's east and north
    /// lines, which only the table's extra column and row hold; points beyond have none.
    #[test]
    fn edges_on_the_map_border_are_found_and_points_beyond_have_none() {
        let side = 8;
        let cells = vec![MapCell::default_ground(crate::grid::CliffLevel(1)); 64];
        let mut map = GameMap::from_cells(side, side, cells, Vec::new(), Vec::new())
            .expect("invariant: a valid size");
        map.place_structure(EntityId(1), (6, 6), StructureFootprint::square(2, 2))
            .expect("invariant: open ground");
        let edges = StructureEdges::of(&map, &standing(&map));
        let east_line = signed(side) * LATTICE_PER_CELL;
        assert!(edges.contains((east_line, east_line - 1), Direction::North));
        assert!(edges.contains((east_line - 1, east_line), Direction::East));
        assert!(!edges.contains((east_line + 1, east_line - 1), Direction::North));
        assert!(!edges.contains((-1, 0), Direction::East));
        assert!(!edges.contains((0, -1), Direction::North));
        assert!(!edges.contains((i32::MAX, i32::MAX), Direction::NorthEast));
        assert!(!edges.contains((i32::MIN, 0), Direction::NorthWest));
        // The outline: four sides of eight quarter steps; the interior: one line each way.
        assert_eq!(assert_lookups_agree(&map), 4 * 8 + 2 * 8);
    }
}

#[cfg(test)]
mod class_tests {
    //! The terrain class of the edge grid (plan `2026-12-10-cliff-walkers-and-jumpers` D-2): a
    //! cliff edge the class crosses is a `Seam`, and the foot of a cut open to the class is a
    //! `Seam` whose outer triangle is not beyond a closed clip.

    use super::*;
    use crate::grid::{CliffLevel, MapCell};

    /// A 3x3 staircase step for direction `(1, 1)`: `X = (1, 1)` at level 1, `L₁ = (2, 1)`,
    /// `L₂ = (1, 2)` and `K = (2, 2)` at 0, everything else at 1 (the run cell of
    /// `crate::diagonal`'s tests).
    fn run_cell() -> crate::Result<GameMap> {
        let mut map = GameMap::new(3, 3, MapCell::default_ground(CliffLevel(1)))?;
        for cell in [(2, 1), (1, 2), (2, 2)] {
            map.cell_mut(cell.0, cell.1)?.cliff_level = CliffLevel(0);
        }
        Ok(map)
    }

    #[test]
    fn bevel_bits_follow_the_corner_order() {
        assert_eq!(
            [(1, 1), (1, -1), (-1, 1), (-1, -1), (0, 1)].map(bevel_bit),
            [1, 2, 4, 8, 0]
        );
    }

    #[test]
    fn a_crossable_cliff_and_an_open_foot_are_seams() -> crate::Result<()> {
        let map = run_cell()?;
        let ground = EdgeGrid::new(&map, TerrainClass::GROUND);
        let walker = EdgeGrid::new(&map, TerrainClass::with_step(1));
        // The vertical cell edge between X = (1, 1) and L₁ = (2, 1), at lattice x = 2.
        assert_eq!(ground.north(2, 1), Some(EdgeKind::Wall));
        assert_eq!(walker.north(2, 1), Some(EdgeKind::Seam));
        // The foot runs north-west through X's centre, lattice (6, 6) in quarter cells.
        let centre = (6, 6);
        assert_eq!(ground.diagonal_kind(centre, (-1, 1)), Some(EdgeKind::Wall));
        assert_eq!(walker.diagonal_kind(centre, (-1, 1)), Some(EdgeKind::Seam));
        // A point beyond the foot, an eighth of a cell from C = (2, 2): lattice (7.5, 7.5).
        let beyond = (15, 15);
        assert!(ground.beyond_a_clip((1, 1), beyond, 2));
        assert!(!walker.beyond_a_clip((1, 1), beyond, 2));
        assert!(walker.open_clips.iter().any(|&bits| bits != 0));
        assert!(ground.open_clips.iter().all(|&bits| bits == 0));
        Ok(())
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "tests: a fixture map that does not build is a failed test"
)]
mod open_footprint_tests {
    //! P-11 of plan `2026-12-15-swarm-playable` (D-8): an open footprint is ground to every
    //! obstacle reader of the mesh and the clearance field.

    use super::NavMesh;
    use crate::grid::{CellFlags, CliffLevel, GameMap, MapCell};
    use crate::pathfinding::Pathfinder;
    use crate::StructureFootprint;
    use sim_types::EntityId;

    /// A flat map with a 1×1 structure at (10, 10) and a 2×2 neighbour at (11, 9), touching it.
    fn placed() -> GameMap {
        let mut map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a positive side is a valid map size");
        map.place_structure(EntityId(1), (10, 10), StructureFootprint::square(1, 1))
            .expect("open ground");
        map.place_structure(EntityId(2), (11, 9), StructureFootprint::square(2, 2))
            .expect("open ground");
        map
    }

    /// The mesh and the clearance field after opening the 1×1 footprint equal those of a map
    /// where that structure never stood but its cell keeps the opened flags
    /// (`OCCUPIED_BY_STRUCTURE`, walkable, not buildable) with no occupant; they differ from the
    /// closed map's. The neighbour keeps blocking.
    #[test]
    fn open_footprint_mesh_matches_unoccupied_ground() {
        let closed = placed();
        let mut opened = placed();
        assert!(opened
            .open_structure_footprint(EntityId(1))
            .expect("placed"));
        assert!(!opened
            .open_structure_footprint(EntityId(1))
            .expect("placed"));
        let flags = opened.cell(10, 10).expect("on the map").flags;
        assert!(flags.contains(CellFlags::GROUND_PATHABLE | CellFlags::OCCUPIED_BY_STRUCTURE));
        assert!(!flags.contains(CellFlags::BUILDABLE));
        assert!(opened.structures()[&EntityId(1)].ground_open);
        assert!(opened.structures()[&EntityId(2)].blocks_ground());

        let mut bare = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a positive side is a valid map size");
        bare.place_structure(EntityId(2), (11, 9), StructureFootprint::square(2, 2))
            .expect("open ground");
        bare.cell_mut(10, 10).expect("on the map").flags = flags;

        let mesh = |map: &GameMap| NavMesh::build(map).expect("the mesh builds");
        assert_eq!(mesh(&opened), mesh(&bare), "the mesh");
        assert_ne!(mesh(&opened), mesh(&closed), "opening changes the mesh");
        let field = |map: &GameMap| {
            let pathfinder = Pathfinder::new(map);
            (0..24)
                .flat_map(|y| (0..24).map(move |x| (x, y)))
                .map(|(x, y)| pathfinder.clearance_at(x, y))
                .collect::<Vec<_>>()
        };
        assert_eq!(field(&opened), field(&bare), "the clearance field");
        assert_ne!(
            field(&opened),
            field(&closed),
            "opening changes the clearance"
        );

        // Removal restores the cell's prior flags, as for any structure.
        opened.remove_structure(EntityId(1)).expect("placed");
        let restored = opened.cell(10, 10).expect("on the map").flags;
        assert_eq!(restored, MapCell::default_ground(CliffLevel(0)).flags);
    }
}
