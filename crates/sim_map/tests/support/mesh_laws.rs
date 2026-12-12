//! The construction laws every navigation mesh obeys, shared by the `sim_map` integration tests.
//!
//! # Responsibility
//! Checks a built [`NavMesh`] through its public API: a valid counter-clockwise triangulation
//! whose neighbours agree, that tiles the map exactly, whose unconstrained edges are locally
//! Delaunay and whose hull edges are walls ([`check_mesh_laws`]), and in which every constraint
//! run is a mesh edge of its kind ([`check_runs`]).
//!
//! # How it fits
//! `navmesh_tests.rs` applies the laws to ground meshes, `terrain_class_tests.rs` to the mesh of
//! every terrain class (plan `2026-12-10-cliff-walkers-and-jumpers` P-2). Each includes this file
//! with `#[path = "support/mesh_laws.rs"] mod mesh_laws;`.
//!
//! # Invariants
//! Exact: the laws use the mesh's own integer predicates; a violated law is an `Err` naming it.

#![allow(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    reason = "test meshes have far fewer than 2^32 triangles; the laws name points, vertices \
              and triangles by single letters, as the mesh does"
)]

use sim_map::navmesh::predicates::{incircle, orient2d, LatticePoint, LATTICE_PER_CELL};
use sim_map::{EdgeKind, NavMesh};

/// The neighbour of a hull edge.
const NONE: u32 = u32::MAX;

/// Topology, orientation, tiling and constrained Delaunay laws of any mesh.
pub fn check_mesh_laws(mesh: &NavMesh) -> Result<(), String> {
    let mut doubled_area = 0i64;
    for t in 0..mesh.triangle_count() as u32 {
        let v = mesh.triangle_vertices(t).map(|i| mesh.vertex(i));
        let area = orient2d(v[0], v[1], v[2]);
        if area <= 0 {
            return Err(format!("triangle {t} is not counter-clockwise: {v:?}"));
        }
        doubled_area += area;
        let neighbours = mesh.triangle_neighbors(t);
        let kinds = mesh.edge_kinds(t);
        for k in 0..3 {
            let (p, q) = (
                mesh.triangle_vertices(t)[(k + 1) % 3],
                mesh.triangle_vertices(t)[(k + 2) % 3],
            );
            let n = neighbours[k];
            if n == NONE {
                if kinds[k] != EdgeKind::Wall {
                    return Err(format!("hull edge of {t} is not a wall"));
                }
                continue;
            }
            let nv = mesh.triangle_vertices(n);
            let Some(j) = (0..3).find(|&j| nv[j] != p && nv[j] != q) else {
                return Err(format!("{t} and {n} share more than an edge"));
            };
            if mesh.triangle_neighbors(n)[j] != t || mesh.edge_kinds(n)[j] != kinds[k] {
                return Err(format!("edge {t}/{k} and {n}/{j} disagree"));
            }
            if !nv.contains(&p) || !nv.contains(&q) {
                return Err(format!("{n} does not contain the edge it borders"));
            }
            if kinds[k] == EdgeKind::Free && incircle(v[0], v[1], v[2], mesh.vertex(nv[j])) > 0 {
                return Err(format!(
                    "unconstrained edge {t}/{k} is not locally Delaunay"
                ));
            }
        }
    }
    // Doubled area in squared lattice units (quarter cells).
    let per_cell = i64::from(LATTICE_PER_CELL);
    let expected = 2 * per_cell * per_cell * i64::from(mesh.width()) * i64::from(mesh.height());
    if doubled_area != expected {
        return Err(format!(
            "triangles cover {doubled_area}/2, map is {expected}/2"
        ));
    }
    Ok(())
}

pub fn has_edge(mesh: &NavMesh, a: LatticePoint, b: LatticePoint, kind: EdgeKind) -> bool {
    (0..mesh.triangle_count() as u32).any(|t| {
        let v = mesh.triangle_vertices(t);
        (0..3).any(|k| {
            let (p, q) = (mesh.vertex(v[(k + 1) % 3]), mesh.vertex(v[(k + 2) % 3]));
            ((p, q) == (a, b) || (p, q) == (b, a)) && mesh.edge_kinds(t)[k] == kind
        })
    })
}

pub fn check_runs(mesh: &NavMesh) -> Result<(), String> {
    for run in mesh.constraint_runs() {
        if !has_edge(mesh, run.from, run.to, run.kind) {
            return Err(format!("constraint run {run:?} is not a mesh edge"));
        }
    }
    Ok(())
}
