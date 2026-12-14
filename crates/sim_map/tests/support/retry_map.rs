//! The map and request of B-286 (plan `2026-12-03-tastar-legal-retry-cap` §2.2 and Amendment 3):
//! a route from a wedged start beside a straight structure wall whose pull did not converge.
//!
//! # Responsibility
//! Builds the route-check property's 48 × 48 map (`sim_core`'s
//! `a_fresh_route_passes_the_route_check_under_its_own_knowledge`, seed `0x0B_0263`): twelve
//! 5.0.14 contour structures and the cells of them the request knows, written out as constants
//! dumped from that property's generator (plan WP0), so the tests need no `sim_core` and no RNG.
//! Optionally one more known 1 × 1 structure in the corner cell (47, 0), whose outline is the
//! triangle at the map corner (48, 0); on a mesh with B-250's map-corner bevels it stands beside
//! the bevel. And the request: a start inside the circle of a mid-wall vertex, where the disc does
//! not fit. On `main` before Amendment 3 its pull oscillated to the refinement's round bound and
//! the request fell back to the portal midpoints, with or without the corner structure (R3).
//!
//! # How it fits
//! `navmesh_tests.rs` (A3-1 and A3-2 of Amendment 3) includes this file with
//! `#[path = "support/retry_map.rs"] mod retry_map;`.
//!
//! # Invariants
//! - The structures are placed in the generator's order with its entity ids, so the map is the
//!   property's map exactly; every placement succeeds.
//! - The request's points and radius are raw `SimScalar` values, exact on every target.

#![allow(dead_code, reason = "each test binary uses the subset it needs")]

use sim_map::{CliffLevel, GameMap, MapCell, StructureFootprint};
use sim_types::{EntityId, FootprintShape, QuarterOutline, SimScalar, SimVec2};

/// Side of the map, in cells.
pub const SIDE: u32 = 48;

/// The property's twelve structures in placement order: top-left cell, `Place` size in cells,
/// and the contour's half extent and chamfer in quarter cells.
pub const STRUCTURES: [((u32, u32), u8, u16, u16); 12] = [
    ((10, 12), 2, 4, 2),
    ((22, 23), 3, 6, 3),
    ((38, 32), 2, 4, 2),
    ((36, 24), 2, 2, 1),
    ((21, 33), 2, 2, 1),
    ((38, 23), 5, 10, 6),
    ((27, 19), 3, 6, 3),
    ((30, 5), 2, 2, 1),
    ((38, 10), 3, 6, 3),
    ((5, 23), 5, 10, 6),
    ((29, 11), 5, 10, 6),
    ((38, 36), 2, 2, 1),
];

/// The structure cells the request knows (the property's per-cell coin flips), `(x, y)`.
pub const KNOWN_CELLS: [(u32, u32); 62] = [
    (30, 5),
    (30, 6),
    (31, 6),
    (33, 11),
    (38, 11),
    (40, 11),
    (10, 12),
    (31, 12),
    (33, 12),
    (39, 12),
    (40, 12),
    (11, 13),
    (30, 13),
    (31, 13),
    (29, 14),
    (30, 14),
    (31, 14),
    (32, 14),
    (33, 14),
    (30, 15),
    (31, 15),
    (32, 15),
    (33, 15),
    (27, 19),
    (28, 19),
    (29, 19),
    (28, 20),
    (5, 23),
    (7, 23),
    (8, 23),
    (24, 23),
    (38, 23),
    (40, 23),
    (5, 24),
    (6, 24),
    (7, 24),
    (23, 24),
    (41, 24),
    (5, 25),
    (6, 25),
    (7, 25),
    (8, 25),
    (9, 25),
    (22, 25),
    (24, 25),
    (36, 25),
    (38, 25),
    (39, 25),
    (40, 25),
    (41, 25),
    (42, 25),
    (8, 26),
    (6, 27),
    (8, 27),
    (39, 27),
    (40, 27),
    (41, 27),
    (22, 33),
    (21, 34),
    (22, 34),
    (39, 36),
    (39, 37),
];

/// The corner cell of the added structure.
pub const CORNER_CELL: (u32, u32) = (47, 0);

/// The added structure's outline in quarter cells from its cell's centre: the triangle
/// (48, 0.5), (47.5, 0), (48, 0) at the map corner.
pub const CORNER_OUTLINE: [(i16, i16); 3] = [(2, 0), (0, -2), (2, -2)];

/// The request's start, raw: about (41.388, 11.598), where the disc does not fit (wedged).
pub const START: (i64, i64) = (177_760_017_545, 49_812_353_398);
/// The request's goal, raw: about (35.472, 41.428).
pub const GOAL: (i64, i64) = (152_348_992_770, 177_930_191_072);
/// The request's radius, raw: about 0.7327.
pub const RADIUS: i64 = 3_147_011_907;

/// A raw point.
#[must_use]
pub fn raw(point: (i64, i64)) -> SimVec2 {
    SimVec2::new(SimScalar::from_raw(point.0), SimScalar::from_raw(point.1))
}

/// The property's map, with the corner structure when `corner`, and the request's knowledge mask
/// (row-major, the corner structure known).
///
/// # Errors
/// A message when the map cannot be built or a placement fails, which would mean the map is no
/// longer the property's.
pub fn map(corner: bool) -> Result<(GameMap, Vec<bool>), String> {
    let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))
        .map_err(|e| e.to_string())?;
    for (index, &(cell, size, half, chamfer)) in (0_u32..).zip(STRUCTURES.iter()) {
        let footprint = StructureFootprint {
            width: size,
            height: size,
            shape: FootprintShape::Box {
                half_width_q: half,
                half_height_q: half,
                chamfer_q: chamfer,
            },
        };
        map.place_structure(EntityId(9_400 + index), cell, footprint)
            .map_err(|e| format!("structure {index} of the property's map: {e}"))?;
    }
    let mut known = vec![false; (SIDE * SIDE) as usize];
    for &(x, y) in &KNOWN_CELLS {
        known[(y * SIDE + x) as usize] = true;
    }
    if corner {
        let outline = QuarterOutline::new(&CORNER_OUTLINE)
            .ok_or("the corner outline exceeds the outline capacity")?;
        let footprint = StructureFootprint {
            width: 1,
            height: 1,
            shape: FootprintShape::Outline(outline),
        };
        map.place_structure(EntityId(9_500), CORNER_CELL, footprint)
            .map_err(|e| format!("the corner structure: {e}"))?;
        known[(CORNER_CELL.1 * SIDE + CORNER_CELL.0) as usize] = true;
    }
    Ok((map, known))
}
