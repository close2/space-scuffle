//! Integration tests for building placement invariants, ramp wall-offs,
//! and multi-clearance pathfinding apertures.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::uninlined_format_args,
    clippy::doc_markdown
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/arena.rs"]
mod arena;

#[path = "support/radii.rs"]
mod radii;
#[path = "support/way.rs"]
mod way;
use radii::{LARGE_RADIUS, SMALL_RADIUS};

use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, MapError, PathRequest, Pathfinder,
    PlacementFailureReason, RampDir,
};
use sim_types::{EntityId, SimScalar, SimVec2};
use way::way_exists;

#[test]
fn test_building_placement_invariants() {
    let arena = arena::default_arena();
    let mut map = arena;

    let building_1 = EntityId(201);
    let building_2 = EntityId(202);

    // 1. Valid placement: 3x3 dome on flat low ground (Cliff 1)
    let res = map.place_structure(
        building_1,
        (10, 10),
        sim_map::StructureFootprint::square(3, 3),
    );
    assert!(
        res.is_ok(),
        "Placing 3x3 on flat Cliff 1 should succeed: {:?}",
        res
    );

    // 2. Overlapping existing structure: Placing 2x2 at (11, 11) overlaps building_1
    let overlap_res = map.place_structure(
        building_2,
        (11, 11),
        sim_map::StructureFootprint::square(2, 2),
    );
    assert!(matches!(
        overlap_res,
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::OccupiedByStructure(id),
            ..
        }) if id == building_1
    ));

    // 3. Overlapping a ramp: Ramp is at x in [30..34), y in [30..34)
    let ramp_res = map.place_structure(
        building_2,
        (30, 31),
        sim_map::StructureFootprint::square(2, 2),
    );
    assert!(matches!(
        ramp_res,
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::OverlapsRamp,
            ..
        })
    ));

    // 4. Cliff level mismatch: Straddling Cliff 1 (y < 30) and Cliff 2 (y >= 34)
    // Map cell (20, 29) is Cliff 1, (20, 34) is Cliff 2; on default_arena y=29 is Cliff 1, y=34 is Cliff 2.
    // Straddling y=29 to y=31 spans Cliff 1 and unpassable cliff boundary, or across cliff boundary
    let cliff_res = map.place_structure(
        building_2,
        (10, 29),
        sim_map::StructureFootprint::square(3, 3),
    );
    // The cliff cells between the levels are not walkable ground, which placement checks first
    // (plan `2026-11-18-contour-footprints` D-5).
    assert!(matches!(
        cliff_res,
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::CliffLevelMismatch
                | PlacementFailureReason::UnbuildableTerrain
                | PlacementFailureReason::UnpathableTerrain,
            ..
        })
    ));

    // 5. Structure removal restores buildability and pathability
    let removed = map.remove_structure(building_1);
    assert!(removed.is_ok());
    assert_eq!(removed.unwrap().id, building_1);

    // Can now place building_2 at the exact location previously occupied
    let replace_res = map.place_structure(
        building_2,
        (10, 10),
        sim_map::StructureFootprint::square(3, 3),
    );
    assert!(replace_res.is_ok());
}

#[test]
fn test_ramp_wall_off_geometry() {
    let width = 30u32;
    let height = 30u32;
    let mut map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(1))).unwrap();

    // High ground on north half (y >= 15)
    for y in 15..height {
        for x in 0..width {
            let cell = map.cell_mut(x, y).unwrap();
            cell.cliff_level = CliffLevel(2);
        }
    }

    // Impassable cliff wall at y = 14 except for 3-cell ramp at x in [12, 15)
    for x in 0..width {
        let cell = map.cell_mut(x, 14).unwrap();
        if (12..15).contains(&x) {
            cell.ramp = Some(RampDir::North);
            cell.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
        } else {
            cell.flags = CellFlags::UNPASSABLE_CLIFF;
        }
    }

    let mut pathfinder = Pathfinder::new(&map);

    let start_pos = SimVec2::new(SimScalar::from_num(13.5), SimScalar::from_num(8.5)); // Low ground
    let goal_pos = SimVec2::new(SimScalar::from_num(13.5), SimScalar::from_num(22.5)); // High ground

    // Open ramp: both Large and Small units can traverse
    let req_small = PathRequest {
        start: start_pos,
        goal: goal_pos,
        radius: SMALL_RADIUS,
    };
    let req_large = PathRequest {
        start: start_pos,
        goal: goal_pos,
        radius: LARGE_RADIUS,
    };

    assert!(way_exists(&mut pathfinder, &map, req_small));
    assert!(way_exists(&mut pathfinder, &map, req_large));

    // Place complete wall-off at top of ramp:
    // Ramp exit is x in 12..15 at y = 15.
    // Structure 1: 2x2 at (11, 15), covers x=11..13, y=15..17
    // Structure 2: 2x2 at (13, 15), covers x=13..15, y=15..17
    map.place_structure(
        EntityId(1),
        (11, 15),
        sim_map::StructureFootprint::square(2, 2),
    )
    .unwrap();
    map.place_structure(
        EntityId(2),
        (13, 15),
        sim_map::StructureFootprint::square(2, 2),
    )
    .unwrap();
    pathfinder.recompute_clearance(&map);

    // Fully walled off: neither can path through
    assert!(!way_exists(&mut pathfinder, &map, req_small));
    assert!(!way_exists(&mut pathfinder, &map, req_large));

    // Create a 1-cell diagonal choke gap by shifting Structure 2 to (14, 16)
    map.remove_structure(EntityId(2)).unwrap();
    map.place_structure(
        EntityId(2),
        (14, 16),
        sim_map::StructureFootprint::square(2, 2),
    )
    .unwrap();
    pathfinder.recompute_clearance(&map);

    // Diagonal gap at (13, 15) allows Small unit (Marine) through
    assert!(
        way_exists(&mut pathfinder, &map, req_small),
        "Small unit should slip through diagonal 1-cell wall-off gap"
    );

    // Large unit (Siege Tank) requires 2x2 clearance, which is blocked by the 1-cell gap
    assert!(
        !way_exists(&mut pathfinder, &map, req_large),
        "Large unit must be blocked by 1-cell gap"
    );
}

/// A flat map with one placed 3x3 structure at (4, 4), one unbuildable cell and one plateau.
fn placement_map() -> (GameMap, EntityId) {
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 400];
    cells[10 * 20 + 10].flags.remove(CellFlags::BUILDABLE);
    cells[15 * 20 + 15] = MapCell::default_ground(CliffLevel(1));
    let mut map = GameMap::from_cells(20, 20, cells, Vec::new(), Vec::new())
        .expect("a 20x20 grid has exactly 400 cells");
    let occupant = EntityId(7);
    map.place_structure(occupant, (4, 4), sim_map::StructureFootprint::square(3, 3))
        .expect("open ground accepts the structure");
    (map, occupant)
}

#[test]
fn a_structure_the_predicate_ignores_does_not_block() {
    let (map, _) = placement_map();
    assert!(map.can_place_building(4, 4, 2, 2).is_err());
    assert!(map
        .can_place_building_where(4, 4, 2, 2, |_, _, _| false)
        .is_ok());
    assert!(map
        .can_place_building_where(3, 3, 3, 3, |_, _, _| false)
        .is_ok());
}

#[test]
fn the_predicate_sees_each_occupied_cell_and_its_occupant() {
    let (map, occupant) = placement_map();
    let result = map.can_place_building_where(5, 5, 3, 3, |x, y, id| {
        assert_eq!(id, occupant);
        (x, y) == (6, 6)
    });
    assert!(matches!(
        result,
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::OccupiedByStructure(id),
            ..
        }) if id == occupant
    ));
}

#[test]
fn the_predicate_never_excuses_terrain() {
    let (map, _) = placement_map();
    let terrain = |x, y, w, h| match map.can_place_building_where(x, y, w, h, |_, _, _| false) {
        Err(MapError::PlacementBlocked { reason, .. }) => Some(reason),
        _ => None,
    };
    assert_eq!(
        terrain(10, 10, 1, 1),
        Some(PlacementFailureReason::UnbuildableTerrain)
    );
    assert_eq!(
        terrain(14, 14, 2, 2),
        Some(PlacementFailureReason::CliffLevelMismatch)
    );
    assert_eq!(
        terrain(19, 19, 2, 2),
        Some(PlacementFailureReason::OutOfBounds)
    );

    let arena = arena::default_arena();
    assert!(matches!(
        arena.can_place_building_where(30, 31, 2, 2, |_, _, _| false),
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::OverlapsRamp,
            ..
        })
    ));
}

#[test]
fn the_terrain_beside_an_ignored_structure_still_counts() {
    let (mut map, _) = placement_map();
    map.place_structure(
        EntityId(9),
        (14, 15),
        sim_map::StructureFootprint::square(1, 1),
    )
    .expect("flat ground beside the plateau accepts the structure");
    assert!(matches!(
        map.can_place_building_where(14, 15, 2, 1, |_, _, _| false),
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::CliffLevelMismatch,
            ..
        })
    ));
}

/// Plan `2026-11-18-contour-footprints` D-5: the ground under a structure is walkable. A cell
/// that is buildable but not walkable refuses the site as `UnpathableTerrain`, before the
/// buildable check, and the predicate that ignores structures never excuses it.
#[test]
fn placement_refuses_unwalkable_ground() {
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 400];
    cells[8 * 20 + 9].flags.remove(CellFlags::GROUND_PATHABLE);
    cells[12 * 20 + 12]
        .flags
        .remove(CellFlags::GROUND_PATHABLE | CellFlags::BUILDABLE);
    let mut map = GameMap::from_cells(20, 20, cells, Vec::new(), Vec::new())
        .expect("a 20x20 grid has exactly 400 cells");
    assert!(map.cell(9, 8).unwrap().flags.contains(CellFlags::BUILDABLE));
    let refused =
        |map: &GameMap, x, y| match map.can_place_building_where(x, y, 2, 2, |_, _, _| false) {
            Err(MapError::PlacementBlocked { reason, .. }) => Some(reason),
            _ => None,
        };
    assert_eq!(
        refused(&map, 8, 7),
        Some(PlacementFailureReason::UnpathableTerrain)
    );
    assert_eq!(
        refused(&map, 11, 11),
        Some(PlacementFailureReason::UnpathableTerrain)
    );
    assert_eq!(refused(&map, 2, 2), None);
    assert!(matches!(
        map.place_structure(
            EntityId(5),
            (9, 8),
            sim_map::StructureFootprint::square(1, 1)
        ),
        Err(MapError::PlacementBlocked {
            reason: PlacementFailureReason::UnpathableTerrain,
            ..
        })
    ));
    assert!(map.structures().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Contour walls (plan `2026-11-18-contour-footprints` WP3, §2.2 rule 3, S9 and S10).
// ---------------------------------------------------------------------------------------------

/// The side of the contour-wall maps, in cells.
const WALL_SIDE: u32 = 24;

/// A world unit fraction `k / 256` as a radius.
fn radius_256(k: i64) -> SimScalar {
    SimScalar::from_raw(k << 24)
}

fn cell_centre(x: u32, y: u32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

/// A 2×2, 3×3 or 5×5 footprint with its 5.0.14 contour (§2.3): corners cut by 0.5, 0.5, 1.5.
fn contour(size: u8) -> sim_map::StructureFootprint {
    let chamfer_q = if size == 5 { 6 } else { 2 };
    sim_map::StructureFootprint {
        width: size,
        height: size,
        shape: sim_types::FootprintShape::Box {
            half_width_q: 2 * u16::from(size),
            half_height_q: 2 * u16::from(size),
            chamfer_q,
        },
    }
}

/// The staircase map of `clearance_field_tests::f7_no_tier_passes_between_structures_touching_
/// at_a_corner` (terrain blocks `(i, i)` and `(i + 1, i)` below cell 10 and from cell 14), with
/// two 2×2 contours at cells (10, 10) and (12, 12). `mirror` reflects the layout across the
/// anti-diagonal, `(x, y) -> (23 - y, 23 - x)`. Returns the map, the start and the goal.
fn diagonal_depot_wall(mirror: bool) -> (GameMap, SimVec2, SimVec2) {
    let flip = |(x, y): (u32, u32)| {
        if mirror {
            (WALL_SIDE - 1 - y, WALL_SIDE - 1 - x)
        } else {
            (x, y)
        }
    };
    let mut map = GameMap::new(WALL_SIDE, WALL_SIDE, MapCell::default_ground(CliffLevel(1)))
        .expect("invariant: a positive side is a valid map size");
    let mut blocked = Vec::new();
    for i in (0..10).chain(14..WALL_SIDE) {
        blocked.push((i, i));
        if i + 1 < WALL_SIDE {
            blocked.push((i + 1, i));
        }
    }
    for cell in blocked {
        let (x, y) = flip(cell);
        map.cell_mut(x, y).expect("invariant: on the map").flags = CellFlags::empty();
    }
    // A 2×2 at cells (x, y) to (x + 1, y + 1) mirrors to the 2×2 whose minimum cell is the
    // image of (x + 1, y + 1).
    for (id, cell) in [(1, (10, 10)), (2, (12, 12))] {
        let origin = if mirror {
            flip((cell.0 + 1, cell.1 + 1))
        } else {
            cell
        };
        map.place_structure(EntityId(id), origin, contour(2))
            .expect("invariant: open ground");
    }
    let (start, goal) = (flip((3, 18)), flip((18, 3)));
    (
        map,
        cell_centre(start.0, start.1),
        cell_centre(goal.0, goal.1),
    )
}

/// A wall of terrain bands and the given contours separating the north-west of a 32-cell map
/// from its south-east, with a gap only where the structures leave one. Each band is the cells
/// within 2 of a diagonal, running from `low` (the south-west corner of the lowest structure)
/// to the map's south-west and from `high` (the north-east corner of the highest) to its
/// north-east, so a chamfered corner's pocket is closed by the band's faces.
fn banded_wall(
    structures: &[((u32, u32), sim_map::StructureFootprint)],
    low: (i64, i64),
    high: (i64, i64),
) -> GameMap {
    let side = 32_u32;
    let mut map = GameMap::new(side, side, MapCell::default_ground(CliffLevel(1)))
        .expect("invariant: a positive side is a valid map size");
    let inside = |x: i64, y: i64| {
        structures.iter().any(|&((left, bottom), footprint)| {
            (i64::from(left)..i64::from(left) + i64::from(footprint.width)).contains(&x)
                && (i64::from(bottom)..i64::from(bottom) + i64::from(footprint.height)).contains(&y)
        })
    };
    for y in 0..i64::from(side) {
        for x in 0..i64::from(side) {
            let below = (x - y - (low.0 - low.1)).abs() <= 2 && x + y <= low.0 + low.1;
            let above = (x - y - (high.0 - high.1)).abs() <= 2 && x + y >= high.0 + high.1 - 2;
            if (below || above) && !inside(x, y) {
                let (cx, cy) = (u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0));
                map.cell_mut(cx, cy).expect("invariant: on the map").flags = CellFlags::empty();
            }
        }
    }
    for (index, &(cell, footprint)) in structures.iter().enumerate() {
        map.place_structure(
            EntityId(u32::try_from(index).unwrap_or(0) + 1),
            cell,
            footprint,
        )
        .expect("invariant: open ground");
    }
    map
}

/// Whether a disc of `radius` has a way from `start` to `goal` on `map`.
fn routes(map: &GameMap, start: SimVec2, goal: SimVec2, radius: SimScalar) -> bool {
    let request = PathRequest {
        start,
        goal,
        radius,
    };
    way_exists(&mut Pathfinder::new(map), map, request)
}

/// S10, the owner's case (Q0087): two 2×2 contours corner to corner leave a diagonal gap of
/// `1/√2 ≈ 0.707`. A worker (terrain radius 0.3125) passes; the Zergling analogue (0.375)
/// does not. The same holds mirrored across the anti-diagonal.
#[test]
fn a_diagonal_contour_wall_passes_a_worker_and_stops_a_zergling() {
    for mirror in [false, true] {
        let (map, start, goal) = diagonal_depot_wall(mirror);
        assert!(
            routes(&map, start, goal, radius_256(80)),
            "worker, mirror {mirror}"
        );
        assert!(
            !routes(&map, start, goal, radius_256(96)),
            "zergling, mirror {mirror}"
        );
    }
}

/// The gap admits exactly the discs that fit: for `t = k / 256`, `k` in 64 to 115, a route
/// exists iff `2t ≤ √2 / 2`, that is `8t² ≤ 1`.
#[test]
fn a_diagonal_contour_gap_admits_exactly_the_discs_that_fit() {
    let (map, start, goal) = diagonal_depot_wall(false);
    for k in 64..=115_i64 {
        let fits = 8 * k * k <= 256 * 256;
        assert_eq!(
            routes(&map, start, goal, radius_256(k)),
            fits,
            "t = {k}/256"
        );
    }
}

/// S9: a 5×5 and a 3×3 corner to corner leave a gap of √2: a Stalker-sized disc (0.6875)
/// passes, a tank-sized one (0.75) does not.
#[test]
fn a_5x5_and_a_3x3_corner_to_corner_pass_medium_units() {
    let map = banded_wall(
        &[((8, 8), contour(5)), ((13, 13), contour(3))],
        (8, 8),
        (16, 16),
    );
    let (start, goal) = (cell_centre(3, 28), cell_centre(28, 3));
    assert!(routes(&map, start, goal, radius_256(176)));
    assert!(!routes(&map, start, goal, radius_256(192)));
}

/// S9: a 3×3 sharing one cell of border with a 5×5's face, corner beside chamfer, is a
/// semi-wall: the 3×3's chamfer vertex is `1/√2` from the 5×5's chamfer, so 0.3125 passes and
/// 0.375 does not. Sharing two cells, the faces meet: no route even at 0.0625.
#[test]
fn a_5x5_sharing_one_cell_of_border_is_a_semi_wall_and_two_cells_is_tight() {
    let (start, goal) = (cell_centre(3, 28), cell_centre(28, 3));
    let one = banded_wall(
        &[((8, 8), contour(5)), ((13, 12), contour(3))],
        (8, 8),
        (16, 15),
    );
    assert!(routes(&one, start, goal, radius_256(80)));
    assert!(!routes(&one, start, goal, radius_256(96)));
    let two = banded_wall(
        &[((8, 8), contour(5)), ((13, 11), contour(3))],
        (8, 8),
        (16, 14),
    );
    assert!(!routes(&two, start, goal, radius_256(16)));
}

/// S9: buildings side by side share a face and completely block units.
#[test]
fn face_adjacent_contours_are_tight() {
    let (start, goal) = (cell_centre(3, 28), cell_centre(28, 3));
    let map = banded_wall(
        &[((10, 10), contour(3)), ((13, 10), contour(3))],
        (10, 10),
        (16, 13),
    );
    assert!(!routes(&map, start, goal, radius_256(16)));
}

/// A disc with a quarter of the corner margin to spare: it fits the 2×2 diagonal gap (`1/√2`)
/// with `w - 2t = CORNER_SAFETY_MARGIN / 4`, so there is a way; a hair more than the gap, none.
#[test]
fn the_gap_passes_a_disc_with_a_quarter_margin_to_spare() {
    // √2 / 2 in raw Q32.32 units, rounded down: 3,037,000,499.97...
    let gap = SimScalar::from_raw(3_037_000_499);
    let spare = SimScalar::from_raw(sim_map::CORNER_SAFETY_MARGIN.raw() / 4);
    for mirror in [false, true] {
        let (map, start, goal) = diagonal_depot_wall(mirror);
        assert!(routes(&map, start, goal, (gap - spare) / 2), "{mirror}");
        assert!(!routes(&map, start, goal, (gap + spare) / 2), "{mirror}");
    }
}

// --- Gaps in plain walls, exact on the mesh (from the removed `funnel_tests.rs`).

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A wall across the map with one opening of `gap` cells at `x = 8`.
fn wall_with_gap(gap: u32) -> GameMap {
    let mut map = GameMap::new(20, 12, MapCell::default_ground(CliffLevel(1))).unwrap();
    for x in (0..20).filter(|&x| !(8..8 + gap).contains(&x)) {
        map.cell_mut(x, 6).unwrap().flags = CellFlags::empty();
    }
    map
}

#[test]
fn a_gap_of_exactly_two_radii_passes_and_a_hair_less_does_not() {
    let (start, goal) = (at(8.5, 2.5), at(8.5, 10.5));
    for (gap, radius) in [(1, SimScalar::HALF), (2, SimScalar::ONE)] {
        let map = wall_with_gap(gap);
        assert!(
            routes(&map, start, goal, radius),
            "gap {gap} must admit radius {radius}"
        );
        let wider = radius + SimScalar::EPSILON;
        assert!(
            !routes(&map, start, goal, wider),
            "gap {gap} must refuse radius {wider}"
        );
    }
}

#[test]
fn a_diagonal_gap_between_wall_corners_is_exact() {
    // Row 5 is blocked for x < 6 and row 7 for x >= 7: the only way up passes between the
    // corners (6, 6) and (7, 7), sqrt(2) = 1.41421 apart.
    let mut map = GameMap::new(14, 12, MapCell::default_ground(CliffLevel(1))).unwrap();
    for x in 0..6 {
        map.cell_mut(x, 5).unwrap().flags = CellFlags::empty();
    }
    for x in 7..14 {
        map.cell_mut(x, 7).unwrap().flags = CellFlags::empty();
    }
    for y in 5..=7 {
        map.cell_mut(13, y).unwrap().flags = CellFlags::empty();
    }
    let (start, goal) = (at(10.5, 2.5), at(2.5, 10.5));
    assert!(routes(
        &map,
        start,
        goal,
        SimScalar::from_num(7071) / 10_000
    ));
    assert!(!routes(
        &map,
        start,
        goal,
        SimScalar::from_num(7072) / 10_000
    ));
}

#[test]
fn structures_touching_at_a_corner_block_every_radius() {
    // A barrier of column 7 above y = 9 and column 8 below y = 7, closed by two one-cell
    // structures at (7, 8) and (8, 7) that touch only at the point (8, 8).
    let mut map = GameMap::new(18, 16, MapCell::default_ground(CliffLevel(1))).unwrap();
    for y in 9..16 {
        map.cell_mut(7, y).unwrap().flags = CellFlags::empty();
    }
    for y in 0..7 {
        map.cell_mut(8, y).unwrap().flags = CellFlags::empty();
    }
    for (id, cell) in [(1, (7, 8)), (2, (8, 7))] {
        map.place_structure(
            EntityId(id),
            cell,
            sim_map::StructureFootprint::square(1, 1),
        )
        .unwrap();
    }
    let (start, goal) = (at(3.5, 7.5), at(14.5, 7.5));
    for radius in [0.05, 0.25, 0.375, 0.5] {
        assert!(
            !routes(&map, start, goal, SimScalar::from_num(radius)),
            "radius {radius}"
        );
    }
}
