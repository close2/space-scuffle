//! Measurement of the terrain-class meshes (plan `2026-12-10-cliff-walkers-and-jumpers` WP1, D-3,
//! bar B-1).
//!
//! # Responsibility
//! Prints, as Markdown tables, what the plan's evidence records for WP1 on every shipped map:
//! - each class's mesh size (vertices and triangles, with the structures placed), how many of
//!   its triangles are `Blocked` (cut and bevel triangles open to a class drop out), and its
//!   build time;
//! - bar B-1: the structure-change rebuild of a pathfinder holding the meshes of the shipped
//!   catalog's classes (ground, step 1, step 2) against today's pathfinder holding the ground mesh
//!   only, each the median of 30 `recompute_clearance` calls, interleaved, and their ratio against
//!   the bar's 3.3.
//!
//! # How it fits
//! A measurement tool, not a test: it times with the wall clock, which the simulation never
//! reads. Run it in release, alone on the machine:
//! `cargo run --release -p sim_map --example class_mesh_measure`.
//!
//! # Invariants
//! The structures are placed by the same fixed grid of 3x3 footprints as `navmesh_measure`, so
//! every run measures the same map states. `sim_map` knows no catalog: the classes are the shipped
//! catalog's steps written as numbers (plan D-1).

#![expect(
    clippy::disallowed_methods,
    reason = "a timing harness measures the pathfinder from outside; the clock never enters \
              simulation state"
)]

use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use sim_map::{
    GameMap, MapFile, NavMesh, Pathfinder, StructureFootprint, TerrainClass, TriangleKind,
};
use sim_types::EntityId;

/// The shipped catalog's terrain classes beyond ground (plan D-1): the cliff walker's and the
/// cliff jumper's step.
const CLIFF_CLASSES: [TerrainClass; 2] = [TerrainClass::with_step(1), TerrainClass::with_step(2)];

/// Samples per median (bar B-1).
const SAMPLES: usize = 30;

/// Bar B-1: the largest allowed ratio of the all-class rebuild to today's, in hundredths (3.3).
const BAR_HUNDREDTHS: u128 = 330;

fn load(file: &str) -> Result<GameMap, Box<dyn Error>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps")
        .join(file);
    Ok(MapFile::load(&path)?.decode()?.to_game_map()?)
}

fn median_micros(mut samples: Vec<u128>) -> u128 {
    samples.sort_unstable();
    samples.get(samples.len() / 2).copied().unwrap_or(0)
}

/// `map` with up to 12 3x3 structures on a fixed 9-cell grid, where they fit.
fn with_structures(map: &GameMap) -> Result<GameMap, Box<dyn Error>> {
    let mut built = map.clone();
    let mut placed = 0;
    let origins = (4..map.height().saturating_sub(4))
        .step_by(9)
        .flat_map(|y| {
            (4..map.width().saturating_sub(4))
                .step_by(9)
                .map(move |x| (x, y))
        });
    for (x, y) in origins {
        if placed < 12 && built.can_place_building(x, y, 3, 3).is_ok() {
            built.place_structure(
                EntityId(50_000 + placed),
                (x, y),
                StructureFootprint::square(3, 3),
            )?;
            placed += 1;
        }
    }
    Ok(built)
}

/// How many triangles of `mesh` are `Blocked`.
fn blocked(mesh: &NavMesh) -> usize {
    (0..mesh.triangle_count())
        .filter_map(|t| u32::try_from(t).ok())
        .filter(|&t| mesh.label(t).kind == TriangleKind::Blocked)
        .count()
}

fn class_rows(name: &str, built: &GameMap) -> Result<(), Box<dyn Error>> {
    for class in std::iter::once(TerrainClass::GROUND).chain(CLIFF_CLASSES) {
        let mesh = NavMesh::build_for(built, class)?;
        let mut samples = Vec::with_capacity(SAMPLES);
        for _ in 0..SAMPLES {
            let started = Instant::now();
            let mesh = NavMesh::build_for(built, class)?;
            samples.push(started.elapsed().as_micros());
            std::hint::black_box(mesh);
        }
        println!(
            "| {name} | {} | {} / {} | {} | {} |",
            class.max_cliff_step,
            mesh.vertex_count(),
            mesh.triangle_count(),
            blocked(&mesh),
            median_micros(samples),
        );
    }
    Ok(())
}

fn bar_row(name: &str, built: &GameMap) {
    let mut today = Pathfinder::new(built);
    let mut all = Pathfinder::with_classes(built, &CLIFF_CLASSES);
    let (mut one, mut three) = (Vec::with_capacity(SAMPLES), Vec::with_capacity(SAMPLES));
    for _ in 0..SAMPLES {
        let started = Instant::now();
        today.recompute_clearance(built);
        one.push(started.elapsed().as_micros());
        let started = Instant::now();
        all.recompute_clearance(built);
        three.push(started.elapsed().as_micros());
    }
    let (one, three) = (median_micros(one), median_micros(three));
    // The ratio in hundredths, rounded down, so the verdict compares integers exactly.
    let ratio = three * 100 / one.max(1);
    let verdict = if ratio <= BAR_HUNDREDTHS {
        "pass"
    } else {
        "FAIL"
    };
    println!(
        "| {name} | {one} | {three} | {}.{:02} | {verdict} |",
        ratio / 100,
        ratio % 100
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let maps = ["default_arena.scmap.ron", "showcase_canyon.scmap.ron"];
    let mut built = Vec::new();
    for file in maps {
        built.push((file, with_structures(&load(file)?)?));
    }
    println!("| Map | Step | Vertices / triangles | Blocked triangles | Build (µs, median of {SAMPLES}) |");
    println!("|---|---|---|---|---|");
    for (file, map) in &built {
        class_rows(file, map)?;
    }
    println!();
    println!("| Map | Rebuild, ground only (µs) | Rebuild, ground + steps 1, 2 (µs) | Ratio | Bar B-1 (≤ 3.30) |");
    println!("|---|---|---|---|---|");
    for (file, map) in &built {
        bar_row(file, map);
    }
    Ok(())
}
