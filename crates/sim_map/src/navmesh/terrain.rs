//! What the terrain alone decides of a navigation mesh.
//!
//! # Responsibility
//! Owns [`MeshTerrain`]: the edge kinds, the lattice vertices, the constraint runs and the
//! contact-free cells of a map's terrain with nothing standing on it, for one terrain class.
//!
//! # How it fits
//! [`super::NavMesh::build_on`] takes them wherever no footprint touches them and asks the
//! constraint graph only round the footprints. [`crate::Pathfinder`] keeps one `MeshTerrain` per
//! class while the map's terrain stays the same, which it does for a whole match.
//!
//! # Invariants
//! - A footprint's unit edges lie in its closed cell rectangle, so the kind of every unit edge at
//!   a lattice point outside all rectangles is the terrain's. Hence such a point is a mesh vertex
//!   exactly when it is one of the terrain, and a run that meets no rectangle is a terrain run.
//! - A mesh built from a kept `MeshTerrain` equals the one [`super::NavMesh::build_for`] builds:
//!   the latter is the same code on a fresh one.

use super::predicates::{LatticePoint, LATTICE_PER_CELL, NAV_MESH_MAX_DIMENSION};
use super::{
    signed, ConstraintGraph, ConstraintRun, EdgeGrid, NavMeshError, StructureEdges, TerrainClass,
};
use crate::footprint::PlacedFootprint;
use crate::grid::GameMap;

/// One lattice vertex of the terrain and where its runs lie in [`MeshTerrain::runs`].
struct TerrainVertex {
    point: LatticePoint,
    runs: std::ops::Range<usize>,
}

/// The part of a map's mesh its terrain decides, for one terrain class (module docs).
// PERFORMANCE RATIONALE:
// Why: More than half of a rebuild asked the terrain the same questions again (every cell edge's
//      kind, every cell corner's eight unit edges, every run), in the longest ticks of a match,
//      while a foundation or a mined-out node changes no terrain.
// What: Keep the terrain's answers and ask anew only where a footprint's cell rectangle touches.
// Trade-off: A few bytes per cell and one record per terrain vertex and run, for each class whose
//      mesh is read.
pub struct MeshTerrain {
    pub(super) class: TerrainClass,
    pub(super) edges: EdgeGrid,
    /// Per cell, row-major: [`EdgeGrid::contact_free_cells`].
    contact_free: Vec<bool>,
    /// The cell corners that are vertices, then the toe ends that are, each in row-major `(y, x)`
    /// order.
    vertices: Vec<TerrainVertex>,
    /// How many of [`Self::vertices`] are cell corners.
    corners: usize,
    /// The ends of every convex bevel's toe in row-major `(y, x)` order.
    toe_ends: Vec<LatticePoint>,
    /// The runs of [`Self::vertices`], in their order.
    runs: Vec<ConstraintRun>,
}

impl MeshTerrain {
    /// The terrain of `map` for movers of `class`, whatever stands on it.
    ///
    /// # Errors
    /// [`NavMeshError::TooLarge`] for a map side above [`NAV_MESH_MAX_DIMENSION`].
    pub fn new(map: &GameMap, class: TerrainClass) -> Result<Self, NavMeshError> {
        let (width, height) = (map.width(), map.height());
        if width > NAV_MESH_MAX_DIMENSION || height > NAV_MESH_MAX_DIMENSION {
            return Err(NavMeshError::TooLarge { width, height });
        }
        let edges = EdgeGrid::new(map, class);
        let mut toe_ends: Vec<(i32, i32)> = edges.toe_ends().map(|(x, y)| (y, x)).collect();
        toe_ends.sort_unstable();
        toe_ends.dedup();
        let toe_ends: Vec<LatticePoint> = toe_ends
            .into_iter()
            .map(|(y, x)| LatticePoint::new(x, y))
            .collect();

        let graph = ConstraintGraph {
            terrain: &edges,
            structures: StructureEdges::of(map, &[]),
        };
        let is_vertex = |p: &LatticePoint| graph.is_vertex((p.x, p.y));
        let mut points: Vec<LatticePoint> = (0..=signed(height))
            .flat_map(|y| (0..=signed(width)).map(move |x| LatticePoint::cell_corner(x, y)))
            .filter(is_vertex)
            .collect();
        let corners = points.len();
        points.extend(toe_ends.iter().copied().filter(is_vertex));
        let mut runs = Vec::new();
        let vertices = points
            .into_iter()
            .map(|point| {
                let start = runs.len();
                graph.push_runs(point, &mut runs);
                TerrainVertex {
                    point,
                    runs: start..runs.len(),
                }
            })
            .collect();
        let contact_free = edges.contact_free_cells();
        Ok(Self {
            class,
            edges,
            contact_free,
            vertices,
            corners,
            toe_ends,
            runs,
        })
    }

    /// Every vertex of the mesh of `graph`, which stands on this terrain with `footprints`:
    /// first, in row-major `(y, x)` order, the cell corners that are vertices and the quarter
    /// points of every closed footprint rectangle that are; then, in row-major order, the ends of
    /// every convex bevel's toe not among them (edge midpoints, plan
    /// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-3′ item 3).
    //
    // The order is for determinism and locality (Lemma L-6 of plan
    // `2026-12-02-diagonal-cliff-walkability` Amendment 4, module Invariants): the lattice has
    // many cocircular point sets, so the triangulation breaks ties by insertion order. With the
    // toe ends last, the mesh up to them is the mesh without bevels, and each toe end and each
    // toe changes only its own cavity and the triangles it crosses.
    pub(super) fn vertices_with(
        &self,
        graph: &ConstraintGraph<'_>,
        footprints: &[PlacedFootprint],
    ) -> Vec<LatticePoint> {
        let mut keys: Vec<(i32, i32)> = Vec::new();
        for footprint in footprints {
            let corner = LatticePoint::cell_corner(
                signed(footprint.top_left.0),
                signed(footprint.top_left.1),
            );
            let (width, height) = (
                i32::from(footprint.width) * LATTICE_PER_CELL,
                i32::from(footprint.height) * LATTICE_PER_CELL,
            );
            for y in corner.y..=corner.y + height {
                for x in corner.x..=corner.x + width {
                    if graph.is_vertex((x, y)) {
                        keys.push((y, x));
                    }
                }
            }
        }
        keys.extend(
            self.vertices[..self.corners]
                .iter()
                .map(|vertex| vertex.point)
                .filter(|&p| !graph.structures.touch_box(p, p))
                .map(|p| (p.y, p.x)),
        );
        keys.sort_unstable();
        keys.dedup();
        let is_new_toe_end = |p: &LatticePoint| {
            keys.binary_search(&(p.y, p.x)).is_err() && graph.is_vertex((p.x, p.y))
        };
        let toe_ends: Vec<LatticePoint> = self
            .toe_ends
            .iter()
            .copied()
            .filter(is_new_toe_end)
            .collect();
        keys.into_iter()
            .map(|(y, x)| LatticePoint::new(x, y))
            .chain(toe_ends)
            .collect()
    }

    /// The maximal runs of `graph` from each of `vertices` ([`Self::vertices_with`]) in order,
    /// directions east, north, north-east and north-west (D-4).
    pub(super) fn runs_with(
        &self,
        graph: &ConstraintGraph<'_>,
        vertices: &[LatticePoint],
    ) -> Vec<ConstraintRun> {
        let mut runs = Vec::with_capacity(self.runs.len());
        // The vertices no footprint touches are terrain vertices in the terrain's order, so one
        // pass over the terrain's finds them all; one not found would only be asked anew.
        let mut terrain = self.vertices.iter();
        for &from in vertices {
            let kept = (!graph.structures.touch_box(from, from))
                .then(|| terrain.find(|vertex| vertex.point == from))
                .flatten()
                .map(|vertex| &self.runs[vertex.runs.clone()])
                .filter(|kept| {
                    kept.iter()
                        .all(|run| !graph.structures.touch_box(run.from, run.to))
                });
            match kept {
                Some(kept) => runs.extend_from_slice(kept),
                None => graph.push_runs(from, &mut runs),
            }
        }
        runs
    }

    /// Per cell of `map`, which has this terrain, row-major: whether the cell is usable, holds no
    /// structure, and none of its four sides blocks a request that knows every structure. A side
    /// blocks such a request when it is a wall (the map border included) or borders a structure
    /// cell; every other seam joins two open triangles. The mesh's blocking edges lie on such
    /// sides or inside structure cells only (a structure's shape lies in its cells): an edge
    /// between two open cells' triangles is free or a passable seam.
    pub(super) fn contact_free_with(&self, map: &GameMap) -> Vec<bool> {
        let mut free = self.contact_free.clone();
        let width = self.edges.width;
        for (at, cell) in map.cells().iter().enumerate() {
            if super::holds_structure(map, cell) {
                let x = at % width;
                free[at] = false;
                let sides = [
                    (x > 0).then(|| at - 1),
                    (x + 1 < width).then_some(at + 1),
                    at.checked_sub(width),
                    Some(at + width).filter(|&north| north < free.len()),
                ];
                for side in sides.into_iter().flatten() {
                    free[side] = false;
                }
            }
        }
        free
    }
}
