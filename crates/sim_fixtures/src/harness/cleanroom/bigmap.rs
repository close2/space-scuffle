//! The prototype's large-map scenes (`tools/prototypes/movement/bigmap.js`, plan
//! `2026-12-20-cleanroom-movement` P-1, Amendment 9 A9-9; ported by WP-C5b, Amendment 14).
//!
//! # Responsibility
//! [`big_choke`] and [`big_fog`] build the 256 × 256 world-unit scenes of P-1 on the showcase
//! canyon (`assets/maps/showcase_canyon.scmap.ron`, read at run time) scaled 4×: every
//! unpathable map cell becomes a 4 × 4 block of rock, and a level change between two orthogonal
//! pathable neighbours becomes a cliff wall one world unit thick, unless one of the two cells is
//! a ramp running along that step. Across the top of the north-east ramp stand `crowd400`'s
//! choke walls (3 units thick, a 6-unit gap). `big_choke` sends 400 runners from the south-west
//! high ground to the north-east high ground; `big_fog` sends 120 on the same route with three
//! structures the player has not seen standing on it, so the belief (and with it the route
//! layer and the wall distance of A9-5) changes during the order.
//!
//! # How it fits
//! The scenes are [`Scene`] data like every other builder's ([`super::scenes::build`] dispatches
//! to them); the set `big` ([`super::sets::big`]) plays them. They are measured by the harness
//! binary and recorded in the evidence file; no test plays them whole (a debug run of 400 units
//! for some 3,800 ticks is far beyond a test's budget).
//!
//! # Deviations from `bigmap.js` (evidence §4)
//! - **Cliff walls on whole cells.** The prototype rasterises each cliff wall from half a unit
//!   before the step to half a unit after it; the harness keeps fractional walls as structure
//!   entities with one footprint each, and the walls of a corner would overlap. Each wall here is
//!   the whole cell row or column just before the step (one unit thick, shifted half a unit
//!   towards −x or −y), so every wall keeps its thickness and every passage between two walls
//!   (ramps, the gaps beside them) keeps its width.
//! - **`big_fog`'s structures split round the rock.** The simulation refuses a structure on a
//!   blocked cell; each of the three structures becomes the rectangles of the free cells it
//!   covers (each row's free runs, merged downward), each learnt by sight on its own.
//! - **No `sameComp` self-check.** The prototype throws if start and goal are not connected;
//!   here an unconnected goal shows as units that never arrive.
//! - **`big_multi` is not ported** (Amendment 14): its spawn and goal draws filter candidate
//!   points by the prototype's own wall distance (`wdAt ≥ 6.5`) and radius-1 component labels;
//!   the simulation's signed field samples differently, so a port would draw different scenes.
//!
//! # Invariants
//! - A scene is a function of its parameters and the shipped canyon map file.

use super::scenes::{point, Builder, Command, Params, Scene, Watch, QUARTERS};
use super::types::TypeTable;
use crate::harness::HarnessError;
use sim_map::{CellFlags, MapDocument, MapFile, RampDir};
use std::path::PathBuf;

/// World units per canyon map cell (the prototype's `S`).
pub const SCALE: u32 = 4;

/// The map side, world units.
pub const SIDE: u32 = 256;

/// The group goal on the north-east high ground (`GOAL`).
pub const GOAL: (f64, f64) = (215.0, 45.0);

/// The start block's front on the south-west high ground (`START`).
pub const START: (f64, f64) = (45.0, 205.0);

/// The canyon map file, under the repository's `assets/maps`.
fn canyon_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/maps/showcase_canyon.scmap.ron")
}

fn canyon() -> Result<MapDocument, HarnessError> {
    let path = canyon_path();
    MapFile::load(&path)
        .and_then(|file| file.decode())
        .map_err(|e| HarnessError::World(format!("{}: {e}", path.display())))
}

/// Whether the step between `a` and `b` (orthogonal neighbours, `along_x` when they differ in
/// x) is passable as a ramp: either cell is a ramp whose direction runs along the step.
fn ramp_along(a: Option<RampDir>, b: Option<RampDir>, along_x: bool) -> bool {
    let runs = |r: Option<RampDir>| match r {
        Some(RampDir::East | RampDir::West) => along_x,
        Some(RampDir::North | RampDir::South) => !along_x,
        _ => false,
    };
    runs(a) || runs(b)
}

/// The prototype's `stampCanyon` (with whole-cell cliff walls, module documentation) and
/// `crowd400`'s choke across the north-east ramp.
fn stamp_canyon(b: &mut Builder<'_>) -> Result<(), HarnessError> {
    let map = canyon()?;
    let s = f64::from(SCALE);
    let cell = |x: u32, y: u32| map.cells.get((y * map.width + x) as usize);
    for y in 0..map.height {
        for x in 0..map.width {
            let Some(here) = cell(x, y) else { continue };
            let (fx, fy) = (f64::from(x), f64::from(y));
            if !here.flags.contains(CellFlags::GROUND_PATHABLE) {
                b.rect(fx * s, fy * s, (fx + 1.0) * s, (fy + 1.0) * s);
                continue;
            }
            for (dx, dy) in [(1, 0), (0, 1)] {
                let Some(there) = cell(x + dx, y + dy).filter(|_| x + dx < map.width) else {
                    continue;
                };
                if !there.flags.contains(CellFlags::GROUND_PATHABLE)
                    || here.level == there.level
                    || ramp_along(here.ramp, there.ramp, dx == 1)
                {
                    continue;
                }
                if dx == 1 {
                    let wall = (fx + 1.0) * s;
                    b.rect(wall - 1.0, fy * s, wall, (fy + 1.0) * s);
                } else {
                    let wall = (fy + 1.0) * s;
                    b.rect(fx * s, wall - 1.0, (fx + 1.0) * s, wall);
                }
            }
        }
    }
    b.rect(152.0, 32.0, 155.0, 37.0);
    b.rect(152.0, 43.0, 155.0, 48.0);
    Ok(())
}

/// The parts of the whole-cell rectangle `(x0, y0, x1, y1)` (world units) not already walled
/// in `scene`, as rectangles: each row's runs of free cells, a run merged with the one below it
/// while both span the same cells. The simulation refuses a structure on a blocked cell, where
/// the prototype's `addStruct` simply overlaps the rock (module documentation).
fn free_pieces(scene: &Scene, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> Vec<(f64, f64, f64, f64)> {
    let walled = |x: u32, y: u32| {
        let (qx, qy) = (i64::from(x) * QUARTERS, i64::from(y) * QUARTERS);
        scene
            .walls
            .iter()
            .any(|w| w.x0 <= qx && qx < w.x1 && w.y0 <= qy && qy < w.y1)
    };
    let mut open: Vec<(u32, u32, u32)> = Vec::new(); // (run start, run end, first row)
    let mut out = Vec::new();
    let close = |run: (u32, u32, u32), y: u32, out: &mut Vec<(f64, f64, f64, f64)>| {
        out.push((
            f64::from(run.0),
            f64::from(run.2),
            f64::from(run.1),
            f64::from(y),
        ));
    };
    for y in y0..=y1 {
        let mut runs = Vec::new();
        if y < y1 {
            let mut x = x0;
            while x < x1 {
                if walled(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < x1 && !walled(x, y) {
                    x += 1;
                }
                runs.push((start, x));
            }
        }
        let mut next = Vec::new();
        for run in open.drain(..) {
            if runs.contains(&(run.0, run.1)) {
                next.push(run);
            } else {
                close(run, y, &mut out);
            }
        }
        for (a, b) in runs {
            if !next.iter().any(|r| (r.0, r.1) == (a, b)) {
                next.push((a, b, y));
            }
        }
        open = next;
    }
    out
}

/// `big_choke`: `n` (400) runners in rows of 25, 0.95 apart, ordered to [`GOAL`].
///
/// # Errors
/// [`HarnessError::World`] when the canyon map cannot be read; [`HarnessError::Scene`] for a
/// type the fixture lacks.
pub fn big_choke(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 400);
    let mut b = Builder::new("big_choke", p, (SIDE, SIDE), types);
    stamp_canyon(&mut b)?;
    let us = b.block("runner", 0, n, START, 25, 0.95, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(GOAL.0, GOAL.1),
        },
    );
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 0,
        cross: None,
    };
    Ok(b.finish(9000, us, watch))
}

/// `big_fog`: `n` (120) runners in rows of 15 on `big_choke`'s route, with three structures of
/// player 1 that player 0 has not seen standing on it.
///
/// # Errors
/// As [`big_choke`].
pub fn big_fog(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 120);
    let mut b = Builder::new("big_fog", p, (SIDE, SIDE), types);
    stamp_canyon(&mut b)?;
    for rect in [(112, 140, 150, 146), (96, 96, 136, 102), (126, 52, 134, 76)] {
        for piece in free_pieces(&b.scene, rect) {
            b.structure(piece, 0, false);
        }
    }
    let us = b.block("runner", 0, n, START, 15, 0.95, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(GOAL.0, GOAL.1),
        },
    );
    let watch = Watch::Fog {
        units: us.clone(),
        reveal: true,
    };
    Ok(b.finish(9000, us, watch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::cleanroom::world::build_world;
    use crate::harness::RunOptions;

    #[test]
    fn the_canyon_stamps_rock_cliffs_and_the_choke_on_whole_cells() -> Result<(), HarnessError> {
        let types = TypeTable::load()?;
        let scene = big_choke(&Params::none(), &types)?;
        assert_eq!(scene.size, (SIDE, SIDE));
        assert!(
            scene.walls.iter().all(|w| w.whole_cells()),
            "every wall on whole cells"
        );
        // 180 rock cells of the canyon, its cliff walls, and the choke's two walls.
        assert!(scene.walls.len() > 182, "{} walls", scene.walls.len());
        assert_eq!(scene.units.len(), 400);
        Ok(())
    }

    #[test]
    fn both_large_scenes_build_a_world() -> Result<(), HarnessError> {
        let types = TypeTable::load()?;
        let options = RunOptions::default();
        for scene in [
            big_choke(&Params::none().num("n", 25.0), &types)?,
            big_fog(&Params::none().num("n", 15.0), &types)?,
        ] {
            let built = build_world(&scene, &options)?;
            assert_eq!(built.ids.len(), scene.units.len(), "{}", scene.name);
        }
        Ok(())
    }

    #[test]
    fn a_structure_splits_into_the_free_cells_it_covers() -> Result<(), HarnessError> {
        let types = TypeTable::load()?;
        let mut b = Builder::new("t", &Params::none(), (16, 16), &types);
        b.rect(4.0, 2.0, 6.0, 4.0); // walls cells x 4..6, y 2..4
        let pieces = free_pieces(&b.scene, (2, 1, 8, 5));
        // Row 1 and row 4 are whole; rows 2-3 split round the wall.
        assert_eq!(
            pieces,
            vec![
                (2.0, 1.0, 8.0, 2.0),
                (2.0, 2.0, 4.0, 4.0),
                (6.0, 2.0, 8.0, 4.0),
                (2.0, 4.0, 8.0, 5.0),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_ramp_opens_only_the_step_it_runs_along() {
        assert!(ramp_along(Some(RampDir::East), None, true));
        assert!(!ramp_along(Some(RampDir::East), None, false));
        assert!(ramp_along(None, Some(RampDir::North), false));
        assert!(!ramp_along(None, None, true));
    }
}
