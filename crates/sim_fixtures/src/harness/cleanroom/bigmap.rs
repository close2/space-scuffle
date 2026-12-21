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
//! # Rows as the prototype reads them
//! The prototype takes the map file's row index as y; [`MapDocument`] decodes the first row
//! (north) to `y = height − 1`. [`file_cell`] reads the decoded cells back in file-row order, so
//! the scene is the prototype's and not its top-to-bottom mirror (plan Amendment 16: the
//! mirrored port of Amendment 14 put part of the start block inside rock and the goal beside it).
//! `big_fog`'s three structures then stand whole on open ground, as in the prototype; a
//! structure on rock would be refused by the simulation, loudly.
//!
//! # Deviations from `bigmap.js` (evidence §4)
//! - **Cliff walls on whole cells.** The prototype rasterises each cliff wall from half a unit
//!   before the step to half a unit after it; the harness keeps fractional walls as structure
//!   entities with one footprint each, and the walls of a corner would overlap. Each wall here is
//!   the whole cell row or column just before the step (one unit thick, shifted half a unit
//!   towards −x or −y), so every wall keeps its thickness and every passage between two walls
//!   (ramps, the gaps beside them) keeps its width.
//! - **No `sameComp` self-check.** The prototype throws if start and goal are not connected;
//!   here an unconnected goal shows as units that never arrive.
//! - **`big_multi` is not ported** (Amendment 14): its spawn and goal draws filter candidate
//!   points by the prototype's own wall distance (`wdAt ≥ 6.5`) and radius-1 component labels;
//!   the simulation's signed field samples differently, so a port would draw different scenes.
//!
//! # Invariants
//! - A scene is a function of its parameters and the shipped canyon map file.

use super::scenes::{point, Builder, Command, Params, Scene, Watch};
use super::types::TypeTable;
use crate::harness::HarnessError;
use sim_map::{CellFlags, MapCellSpec, MapDocument, MapFile, RampDir};
use std::path::PathBuf;

/// World units per canyon map cell (the prototype's `S`).
pub const SCALE: u32 = 4;

/// The map side, world units.
pub const SIDE: u32 = 256;

/// The group goal on the north-east high ground (`GOAL`).
pub const GOAL: (f64, f64) = (215.0, 45.0);

/// The start block's front on the south-west high ground (`START`).
pub const START: (f64, f64) = (45.0, 205.0);

/// `big_fog`'s three structures, whole cells `(x0, y0, x1, y1)` (world units).
const FOG_STRUCTURES: [(u32, u32, u32, u32); 3] =
    [(112, 140, 150, 146), (96, 96, 136, 102), (126, 52, 134, 76)];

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

/// The canyon cell in column `x` of the map file's row `y` (row 0 is the file's first row), or
/// `None` off the map.
///
/// The prototype reads the file's row strings with the row index as its y coordinate, so its
/// scene has the file's first row at y = 0. [`MapDocument`] stores that row at
/// `y = height − 1` (`sim_map::map_format`: north at row 0), so reading the decoded cells by
/// their own y would mirror the whole scene top to bottom (plan Amendment 16).
fn file_cell(map: &MapDocument, x: u32, y: u32) -> Option<&MapCellSpec> {
    if x >= map.width || y >= map.height {
        return None;
    }
    let decoded_y = map.height - 1 - y;
    map.cells.get((decoded_y * map.width + x) as usize)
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
    for y in 0..map.height {
        for x in 0..map.width {
            let Some(here) = file_cell(&map, x, y) else {
                continue;
            };
            let (fx, fy) = (f64::from(x), f64::from(y));
            if !here.flags.contains(CellFlags::GROUND_PATHABLE) {
                b.rect(fx * s, fy * s, (fx + 1.0) * s, (fy + 1.0) * s);
                continue;
            }
            for (dx, dy) in [(1, 0), (0, 1)] {
                let Some(there) = file_cell(&map, x + dx, y + dy) else {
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
    for (x0, y0, x1, y1) in FOG_STRUCTURES {
        b.structure(
            (f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1)),
            0,
            false,
        );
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
    use crate::harness::cleanroom::scenes::QUARTERS;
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

    /// Whether any wall of `scene` covers the world point `(x, y)`.
    fn walled(scene: &Scene, (x, y): (f64, f64)) -> bool {
        let (qx, qy) = (
            super::super::scenes::to_quarter(x),
            super::super::scenes::to_quarter(y),
        );
        scene
            .walls
            .iter()
            .any(|w| w.x0 <= qx && qx < w.x1 && w.y0 <= qy && qy < w.y1)
    }

    #[test]
    fn the_scene_keeps_the_map_files_rows_as_the_prototype_reads_them() -> Result<(), HarnessError>
    {
        let types = TypeTable::load()?;
        let scene = big_choke(&Params::none(), &types)?;
        // The file's first row holds rock in columns 20-23 (world x 80-96, y 0-4); its last
        // row holds rock in columns 40-43. Mirrored, the two would swap.
        assert!(walled(&scene, (82.0, 2.0)), "rock of the file's row 0");
        assert!(
            !walled(&scene, (82.0, 254.0)),
            "row 63 is open at column 20"
        );
        assert!(walled(&scene, (162.0, 254.0)), "rock of the file's row 63");
        // Start and goal stand on open high ground, and so does the whole start block.
        assert!(!walled(&scene, START) && !walled(&scene, GOAL));
        for unit in &scene.units {
            let world = |v: i64| f64::from(i32::try_from(v).unwrap_or(i32::MIN)) / 4096.0;
            let at = (world(unit.at.0), world(unit.at.1));
            assert!(!walled(&scene, at), "unit at {at:?} stands in a wall");
        }
        Ok(())
    }

    #[test]
    fn the_fog_structures_stand_whole_on_open_ground() -> Result<(), HarnessError> {
        let types = TypeTable::load()?;
        let scene = big_fog(&Params::none(), &types)?;
        assert_eq!(scene.structures.len(), FOG_STRUCTURES.len());
        for s in &scene.structures {
            let r = s.rect;
            for y in r.y0 / QUARTERS..r.y1 / QUARTERS {
                for x in r.x0 / QUARTERS..r.x1 / QUARTERS {
                    let centre = (
                        f64::from(i32::try_from(x).unwrap_or(-1)) + 0.5,
                        f64::from(i32::try_from(y).unwrap_or(-1)) + 0.5,
                    );
                    assert!(!walled(&scene, centre), "{r:?} covers a wall at {centre:?}");
                }
            }
        }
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
