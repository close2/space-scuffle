//! Terrain classes on the map: the class-taking connectivity predicates, the face rule of cuts and
//! bevels, and one navigation mesh per class (plan `2026-12-10-cliff-walkers-and-jumpers` WP1,
//! D-2, D-3; properties P-1 and P-2).
//!
//! # Responsibility
//! - **P-1 (map predicate):** on every shipped map and fixture, for every pair of adjacent cells,
//!   the ground form of the predicate is the name without a class, and under step `s` a pair
//!   connects exactly when ground connects it or both cells are usable flat cells whose levels
//!   differ by at most `s` (both cardinal routes for a diagonal pair). Every edge touching a ramp
//!   is equal under every class (B-352: a ramp's side walls stay walls).
//! - **P-2 (meshes):** per class, on every shipped map and fixture, the mesh obeys the laws of
//!   every mesh (`support/mesh_laws.rs`), its labels are the cell's terrain, and a cut's or
//!   bevel's triangle is open exactly when the face rule holds; the ground mesh is the mesh built
//!   without a class, digest for digest.
//! - The pathfinder holds one mesh per class, selects it by the request's class, refuses an
//!   unknown class with a typed error, and routes a class straight over a cliff it may step.
//! - The segment predicate refuses an endpoint in, and a crossing into, a triangle closed to the
//!   class, and allows both where the triangle is open.
//!
//! # How it fits
//! `sim_map` knows no catalog: the classes here are the shipped catalog's steps (1 for the cliff
//! walker, 2 for the cliff jumper, plan D-1) written as numbers. The simulation threads them in
//! WP3.
//!
//! # Invariants
//! Every map is either a shipped map loaded through the production path or a fixture authored
//! here or in `support/`; nothing is fitted.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    reason = "a broken fixture or law must fail the test loudly; test maps are small"
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/arena.rs"]
mod arena;
#[path = "support/bevel.rs"]
mod bevel;
#[path = "support/diagonal.rs"]
mod diagonal;
#[path = "support/mesh_laws.rs"]
mod mesh_laws;
#[path = "support/way.rs"]
mod way;
use way::way_exists;

use diagonal::{abyss, ground, ramp_cell};
use mesh_laws::{check_mesh_laws, check_runs};
use sim_map::{
    CellFlags, GameMap, MapCell, MapError, NavMesh, PathRequestWithVision, Pathfinder, RampDir,
    StructureFootprint, TerrainClass, TriangleKind,
};
use sim_types::{EntityId, SimScalar, SimVec2};

/// The classes of the shipped catalog (plan D-1): ground, the cliff walker's step and the cliff
/// jumper's.
const CLASSES: [TerrainClass; 3] = [
    TerrainClass::GROUND,
    TerrainClass::with_step(1),
    TerrainClass::with_step(2),
];

/// The class fixture, one row per `y` from 0. Background level 1.
/// - `x 6..=11, y 1..=8`: a level-2 plateau, a one-level straight cliff, climbed at rows 4..=6 by
///   a two-cell ramp `r` ascending east from `x = 5`; its side walls face level-2 cells.
/// - `x 18..=23, y 1..=8`: a level-3 plateau, a two-level straight cliff, with an abyss column `a`
///   west of it at rows 4..=6.
/// - `x 29..=38, y 2..=10`: a level-2 staircase over level 1, cut and bevelled one level down.
/// - `x 3..=6, y 13..=14` with level 2 at `x 7..=9, y 14`: a level-3 block whose corner at
///   `(6, 14)` towards `(1, 1)` drops one level east and two north, a bevel the step-1 class
///   crosses on one side only.
const CLASS_FIXTURE_ROWS: [&str; 16] = [
    "1111111111111111111111111111111111111111",
    "1111112222221111113333331111111111111111",
    "1111112222221111113333331111122222222221",
    "1111112222221111113333331111112222222221",
    "11111rr2222211111a3333331111111222222221",
    "11111rr2222211111a3333331111111122222221",
    "11111rr2222211111a3333331111111112222221",
    "1111112222221111113333331111111111222221",
    "1111112222221111113333331111111111122221",
    "1111111111111111111111111111111111112221",
    "1111111111111111111111111111111111111221",
    "1111111111111111111111111111111111111111",
    "1111111111111111111111111111111111111111",
    "1113333111111111111111111111111111111111",
    "1113333222111111111111111111111111111111",
    "1111111111111111111111111111111111111111",
];

/// The class fixture, built from [`CLASS_FIXTURE_ROWS`].
fn class_fixture() -> GameMap {
    let width = CLASS_FIXTURE_ROWS[0].len() as u32;
    let mut map = GameMap::new(width, CLASS_FIXTURE_ROWS.len() as u32, ground(1))
        .expect("invariant: the fixture's size is valid");
    for (y, row) in (0_u32..).zip(CLASS_FIXTURE_ROWS) {
        assert_eq!(row.len() as u32, width, "row {y} has the map's width");
        for (x, symbol) in (0_u32..).zip(row.chars()) {
            let cell = match symbol {
                'a' => abyss(),
                'r' => ramp_cell(1, RampDir::East),
                digit => ground(
                    digit
                        .to_digit(10)
                        .and_then(|d| u8::try_from(d).ok())
                        .expect("a plateau level digit"),
                ),
            };
            *map.cell_mut(x, y).expect("the row lies on the map") = cell;
        }
    }
    map
}

/// Every map the properties run on: both shipped maps, the class fixture, and the diagonal and
/// bevel fixtures of the walkability plan (staircases one and two levels high, the void, ramps).
fn maps() -> Vec<(&'static str, GameMap)> {
    vec![
        (
            arena::DEFAULT_ARENA_FILE,
            arena::load_game_map(arena::DEFAULT_ARENA_FILE),
        ),
        (
            arena::SHOWCASE_CANYON_FILE,
            arena::load_game_map(arena::SHOWCASE_CANYON_FILE),
        ),
        ("class fixture", class_fixture()),
        ("diagonal fixture", diagonal::diagonal_fixture()),
        ("bevel fixture", bevel::bevel_fixture()),
    ]
}

/// Whether a cell is usable terrain, read from its flags directly: pathable or occupied, and no
/// `UNPASSABLE_CLIFF`.
fn usable(cell: &MapCell) -> bool {
    cell.flags.intersects(
        CellFlags::GROUND_PATHABLE
            | CellFlags::OCCUPIED_BY_STRUCTURE
            | CellFlags::OCCUPIED_BY_RESOURCE,
    ) && !cell.flags.contains(CellFlags::UNPASSABLE_CLIFF)
}

/// P-1's rule for one cardinal edge under `class`, from the ground answer and the two cells.
fn expected_cardinal(map: &GameMap, class: TerrainClass, a: (u32, u32), b: (u32, u32)) -> bool {
    let ground = map.terrain_step_is_connected(a, b);
    let (Ok(ca), Ok(cb)) = (map.cell(a.0, a.1), map.cell(b.0, b.1)) else {
        return ground;
    };
    let flat = ca.ramp.is_none() && cb.ramp.is_none();
    ground
        || (flat
            && usable(ca)
            && usable(cb)
            && ca.cliff_level.0.abs_diff(cb.cliff_level.0) <= class.max_cliff_step)
}

/// P-1: the predicate per class on every pair of adjacent cells of every map.
#[test]
fn p1_the_class_predicate_is_ground_or_a_flat_step_within_the_class() {
    for (name, map) in maps() {
        let (w, h) = (map.width(), map.height());
        let mut failures = Vec::new();
        for y in 0..h {
            for x in 0..w {
                for (dx, dy) in [(1_i32, 0_i32), (0, 1), (1, 1), (-1, 1)] {
                    let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
                    else {
                        continue;
                    };
                    if nx >= w || ny >= h {
                        continue;
                    }
                    let (a, b) = ((x, y), (nx, ny));
                    let ramp = |c: (u32, u32)| map.cell(c.0, c.1).is_ok_and(|c| c.ramp.is_some());
                    for class in CLASSES {
                        let got = map.terrain_step_is_connected_in(class, a, b);
                        let expected = if dx != 0 && dy != 0 {
                            let (xc, yc) = ((nx, y), (x, ny));
                            expected_cardinal(&map, class, a, xc)
                                && expected_cardinal(&map, class, xc, b)
                                && expected_cardinal(&map, class, a, yc)
                                && expected_cardinal(&map, class, yc, b)
                        } else {
                            expected_cardinal(&map, class, a, b)
                        };
                        if got != expected {
                            failures.push(format!("{a:?}->{b:?} {class:?}: {got}"));
                        }
                        if got != map.terrain_step_is_connected_in(class, b, a) {
                            failures.push(format!("{a:?}->{b:?} {class:?}: not symmetric"));
                        }
                        if class.is_ground() && got != map.terrain_step_is_connected(a, b) {
                            failures.push(format!("{a:?}->{b:?}: ground form differs"));
                        }
                        // B-352: an edge touching a ramp is the ground edge for every class.
                        if dx * dy == 0
                            && (ramp(a) || ramp(b))
                            && got != map.terrain_step_is_connected(a, b)
                        {
                            failures.push(format!("{a:?}->{b:?} {class:?}: ramp edge differs"));
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{name}: {failures:#?}");
    }
}

/// The class fixture's named edges, so P-1's rule is seen on the cases the plan names.
#[test]
fn p1_the_fixture_edges_follow_their_step() {
    let map = class_fixture();
    let [g, s1, s2] = CLASSES;
    let edge = |class, a, b| map.terrain_step_is_connected_in(class, a, b);
    // One-level straight cliff (1 | 2).
    assert!(!edge(g, (5, 2), (6, 2)));
    assert!(edge(s1, (5, 2), (6, 2)));
    assert!(edge(s2, (5, 2), (6, 2)));
    // Two-level straight cliff (1 | 3).
    assert!(!edge(s1, (17, 2), (18, 2)));
    assert!(edge(s2, (17, 2), (18, 2)));
    // The abyss column stays a wall for every class.
    for class in CLASSES {
        assert!(!edge(class, (16, 5), (17, 5)), "{class:?}");
        assert!(!edge(class, (17, 5), (18, 5)), "{class:?}");
    }
    // The ramp joins its landings for every class, and its side walls stay walls (B-352).
    for class in CLASSES {
        assert!(edge(class, (4, 5), (5, 5)), "{class:?}: low landing");
        assert!(edge(class, (6, 5), (7, 5)), "{class:?}: high landing");
        assert!(
            !edge(class, (6, 6), (6, 7)),
            "{class:?}: side wall to level 2"
        );
        assert!(
            !edge(class, (5, 4), (5, 3)),
            "{class:?}: side wall to level 1"
        );
    }
    // A diagonal step needs both cardinal routes under the class.
    assert!(edge(s1, (5, 1), (6, 2)));
    assert!(!edge(g, (5, 1), (6, 2)));
}

/// The points a face check reads inside a clip's triangle: an eighth of a cell from the corner
/// `C` along the diagonal into the cell, which lies in a cut's outer triangle and in a bevel's
/// `T_V` alike.
fn inside_clip(cell: (u32, u32), dir: (i8, i8)) -> SimVec2 {
    let corner = |v: u32, d: i8| i64::from(v) + i64::from(d > 0);
    let eighth = 1_i64 << 29;
    let at = |v: u32, d: i8| SimScalar::from_raw((corner(v, d) << 32) - i64::from(d) * eighth);
    SimVec2::new(at(cell.0, dir.0), at(cell.1, dir.1))
}

/// Every clip of a map: its cell and corner direction, cuts and bevels alike.
fn clips(map: &GameMap) -> Vec<((u32, u32), (i8, i8))> {
    let mut out = Vec::new();
    for y in 0..map.height() {
        for x in 0..map.width() {
            if let Some(cut) = map.diagonal_cut(x, y) {
                out.push(((x, y), cut.dir));
            }
            out.extend(
                map.convex_bevels(x, y)
                    .directions()
                    .map(|dir| ((x, y), dir)),
            );
        }
    }
    out
}

/// Every cell centre lies in a triangle labelled with the cell's terrain; a cut cell's centre
/// lies on its foot, so it is read an eighth of a cell behind it.
fn check_cell_labels(map: &GameMap, mesh: &NavMesh) -> Result<(), String> {
    for y in 0..map.height() {
        for x in 0..map.width() {
            let mut centre = map.cell_to_world_center(x, y).map_err(|e| e.to_string())?;
            if let Some(cut) = map.diagonal_cut(x, y) {
                let eighth = SimScalar::from_raw(1 << 29);
                let step = |d: i8| if d > 0 { eighth } else { -eighth };
                centre = SimVec2::new(centre.x - step(cut.dir.0), centre.y - step(cut.dir.1));
            }
            let t = mesh.locate(centre).ok_or("cell centre off the mesh")?;
            let label = mesh.label(t);
            let cell = map.cell(x, y).map_err(|e| e.to_string())?;
            let usable = map.terrain_step_is_connected((x, y), (x, y));
            let expected = if !usable {
                TriangleKind::Blocked
            } else if let Some(id) = cell.occupying_structure {
                TriangleKind::Structure(id)
            } else {
                TriangleKind::Open
            };
            if label.kind != expected {
                return Err(format!("cell ({x}, {y}): {expected:?} but {label:?}"));
            }
            if usable && (label.cliff_level != cell.cliff_level.0 || label.ramp != cell.ramp) {
                return Err(format!("cell ({x}, {y}): tag differs from {label:?}"));
            }
        }
    }
    Ok(())
}

/// D-2's face rule on the mesh: a clip's triangle is open, at its cell's level, exactly when the
/// class crosses both of the cell's edges towards the cells the clip faces; and the segment
/// predicate's endpoint test agrees.
fn check_faces(map: &GameMap, mesh: &NavMesh, class: TerrainClass) -> Result<(), String> {
    for (cell, dir) in clips(map) {
        let step = |offset: (i8, i8)| {
            let other = (
                cell.0.checked_add_signed(i32::from(offset.0)),
                cell.1.checked_add_signed(i32::from(offset.1)),
            );
            let (Some(ox), Some(oy)) = other else {
                return false;
            };
            map.terrain_step_is_connected_in(class, cell, (ox, oy))
        };
        let rule = step((dir.0, 0)) && step((0, dir.1));
        if map.clip_is_open_in(class, cell, dir) != rule {
            return Err(format!(
                "{cell:?} {dir:?}: clip_is_open_in disagrees with D-2"
            ));
        }
        if class.is_ground() && rule {
            return Err(format!("{cell:?} {dir:?}: a clip open to ground"));
        }
        let p = inside_clip(cell, dir);
        let t = mesh.locate(p).ok_or("clip point off the mesh")?;
        let label = mesh.label(t);
        let level = map
            .cell(cell.0, cell.1)
            .map_err(|e| e.to_string())?
            .cliff_level
            .0;
        let open = label.kind == TriangleKind::Open && label.cliff_level == level;
        if open != rule || (!rule && label.kind != TriangleKind::Blocked) {
            return Err(format!("{cell:?} {dir:?}: rule {rule}, triangle {label:?}"));
        }
        // A cut's outer triangle may hold another cell's bevel point; the predicate's endpoint
        // test is checked on the point alone.
        if map.ground_segment_is_connected_in(class, p, p, |_, _| true) != rule {
            return Err(format!(
                "{cell:?} {dir:?}: endpoint test disagrees with the rule {rule}"
            ));
        }
    }
    Ok(())
}

/// P-2: every class's mesh obeys the laws of every mesh, its labels and the face rule; the ground
/// mesh is the classless mesh.
#[test]
fn p2_every_class_mesh_obeys_the_mesh_laws_labels_and_the_face_rule() {
    for (name, map) in maps() {
        let classless = NavMesh::build(&map).expect("invariant: test maps are within the limit");
        for class in CLASSES {
            let mesh =
                NavMesh::build_for(&map, class).unwrap_or_else(|e| panic!("{name} {class:?}: {e}"));
            assert_eq!(mesh.class(), class);
            check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{name} {class:?}: {e}"));
            check_runs(&mesh).unwrap_or_else(|e| panic!("{name} {class:?}: {e}"));
            check_cell_labels(&map, &mesh).unwrap_or_else(|e| panic!("{name} {class:?}: {e}"));
            check_faces(&map, &mesh, class).unwrap_or_else(|e| panic!("{name} {class:?}: {e}"));
        }
        let ground = NavMesh::build_for(&map, TerrainClass::GROUND).expect("built above");
        assert_eq!(ground.digest(), classless.digest(), "{name}: ground digest");
        assert_eq!(ground, classless, "{name}: ground mesh");
    }
}

/// The fixtures hold every case the face rule distinguishes, so P-2 tests each: a clip closed to
/// every class, one open to step 1, one open only to step 2, and one the step-1 class crosses on
/// one side only.
#[test]
fn p2_the_fixtures_hold_every_case_of_the_face_rule() {
    let [_, s1, s2] = CLASSES;
    let mut seen = [false; 3];
    for (_, map) in maps() {
        for (cell, dir) in clips(&map) {
            let (o1, o2) = (
                map.clip_is_open_in(s1, cell, dir),
                map.clip_is_open_in(s2, cell, dir),
            );
            seen[0] |= o1;
            seen[1] |= !o1 && o2;
            seen[2] |= !o2;
        }
    }
    assert_eq!(
        seen, [true; 3],
        "open to step 1, to step 2 only, to neither"
    );
    let map = class_fixture();
    assert!(map.convex_bevels(6, 14).contains((1, 1)));
    assert!(map.terrain_step_is_connected_in(s1, (6, 14), (7, 14)));
    assert!(!map.clip_is_open_in(s1, (6, 14), (1, 1)), "one side only");
    assert!(map.clip_is_open_in(s2, (6, 14), (1, 1)));
}

/// A segment of the step-1 class may cross the one edge of a half-open bevel only off the bevel's
/// leg: across the half of the edge from the midpoint to the far corner, not the half from the
/// corner `C` (module docs of `traversal`, "Terrain classes"). Ground crosses the edge nowhere.
#[test]
fn a_half_open_bevel_refuses_crossings_along_its_leg_only() {
    let map = class_fixture();
    let [g, s1, s2] = CLASSES;
    let p = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    // Cell (6, 14) is level 3; its bevel at C = (7, 15) faces (7, 14) at level 2 and (6, 15) at
    // level 1. The shared edge with (7, 14) is x = 7, y in [14, 15]; the leg is y in (14.5, 15).
    let on_leg = (p(6.5, 14.8), p(7.5, 14.8));
    let off_leg = (p(6.5, 14.2), p(7.5, 14.2));
    assert!(!map.ground_segment_is_connected_in(s1, on_leg.0, on_leg.1, |_, _| true));
    assert!(!map.ground_segment_is_connected_in(s1, on_leg.1, on_leg.0, |_, _| true));
    assert!(map.ground_segment_is_connected_in(s1, off_leg.0, off_leg.1, |_, _| true));
    assert!(map.ground_segment_is_connected_in(s1, off_leg.1, off_leg.0, |_, _| true));
    // Step 2 opens the bevel, so both cross; ground crosses neither.
    assert!(map.ground_segment_is_connected_in(s2, on_leg.0, on_leg.1, |_, _| true));
    assert!(!map.ground_segment_is_connected_in(g, off_leg.0, off_leg.1, |_, _| true));
    // A slanted crossing is judged where it meets the edge: from below the midpoint to above it
    // and back.
    assert!(!map.ground_segment_is_connected_in(s1, p(6.5, 14.2), p(7.5, 14.9), |_, _| true));
    assert!(map.ground_segment_is_connected_in(s1, p(6.5, 14.0625), p(7.5, 14.875), |_, _| true));
}

/// The radius of the test requests: a small unit's body, world units.
fn radius() -> SimScalar {
    SimScalar::from_num(0.375)
}

/// A request of `class` from `start` to `goal`, seeing every structure.
fn request(class: TerrainClass, start: SimVec2, goal: SimVec2) -> PathRequestWithVision<'static> {
    PathRequestWithVision {
        start,
        goal,
        radius: radius(),
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class,
    }
}

fn point(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The pathfinder holds a mesh per class, ground first, rebuilds them together, keeps the ground
/// mesh the classless one, and refuses an unknown class with a typed error.
#[test]
fn the_pathfinder_holds_one_mesh_per_class() {
    let map = class_fixture();
    let [g, s1, s2] = CLASSES;
    let mut pathfinder = Pathfinder::with_classes(&map, &[s2, s1, s2]);
    assert_eq!(pathfinder.classes().collect::<Vec<_>>(), CLASSES);
    let classless = Pathfinder::new(&map);
    assert_eq!(classless.classes().collect::<Vec<_>>(), [g]);
    assert_eq!(
        pathfinder.navmesh().map(NavMesh::digest),
        classless.navmesh().map(NavMesh::digest)
    );
    for class in CLASSES {
        let mesh = pathfinder.navmesh_for(class).expect("a held class");
        assert_eq!(mesh.map(NavMesh::class), Some(class));
    }
    let unknown = TerrainClass::with_step(3);
    assert_eq!(
        classless.navmesh_for(s1).err(),
        Some(MapError::UnknownTerrainClass { class: s1 })
    );
    let req = request(unknown, point(3.5, 2.5), point(9.5, 2.5));
    assert_eq!(
        pathfinder.reaches(&map, &req).err(),
        Some(MapError::UnknownTerrainClass { class: unknown })
    );
    assert_eq!(
        pathfinder.nearest_reachable_point(&map, &req).err(),
        Some(MapError::UnknownTerrainClass { class: unknown })
    );
    assert!(!pathfinder.segment_is_passable(&map, &req, req.start, req.start));
    assert!(!pathfinder.is_clear_within_in(unknown, &map, req.start, radius()));
    let version = pathfinder.nav_version();
    pathfinder.recompute_clearance(&map);
    assert_eq!(
        pathfinder.nav_version(),
        version.wrapping_add(1),
        "one bump per rebuild"
    );
}

/// A mesh is built when it is first read, but describes the map of the last
/// `recompute_clearance`: two changes with no read between them, a change of the map after it
/// that nobody announced, and a pathfinder made from a copy of the map between the change and
/// the read all give the mesh an eager build of that state gives.
#[test]
fn a_mesh_read_late_describes_the_last_announced_map() {
    let mut map = class_fixture();
    let mut pathfinder = Pathfinder::with_classes(&map, &CLASSES);
    let version = pathfinder.nav_version();
    let site = StructureFootprint::square(2, 2);
    let digests = |pathfinder: &Pathfinder| {
        CLASSES.map(|class| {
            let mesh = pathfinder.navmesh_for(class).expect("a held class");
            mesh.map(NavMesh::digest)
        })
    };
    let eager = |map: &GameMap| {
        CLASSES.map(|class| {
            NavMesh::build_for(map, class)
                .ok()
                .map(|mesh| mesh.digest())
        })
    };
    let bare = eager(&map);
    assert_eq!(digests(&pathfinder), bare, "the first state");

    map.place_structure(EntityId(1), (12, 10), site)
        .expect("open ground");
    pathfinder.recompute_clearance(&map);
    let one = eager(&map);
    map.place_structure(EntityId(2), (15, 10), site)
        .expect("open ground");
    pathfinder.recompute_clearance(&map);
    assert_eq!(pathfinder.nav_version(), version.wrapping_add(2));
    let two = eager(&map);
    assert!(one != two && one != bare, "each change shows in the mesh");

    let copy = map.clone();
    map.remove_structure(EntityId(1)).expect("placed above");
    // Ground's mesh is read now, the others after the next unannounced change.
    assert_eq!(pathfinder.navmesh().map(NavMesh::digest), two[0]);
    map.remove_structure(EntityId(2)).expect("placed above");
    assert_eq!(digests(&pathfinder), two);
    assert_eq!(digests(&Pathfinder::with_classes(&copy, &CLASSES)), two);

    pathfinder.recompute_clearance(&map);
    assert_eq!(digests(&pathfinder), bare, "the read meshes are replaced");
}

/// A class walks straight over a cliff it may step and has no way over one it may not; ground
/// takes the ramp. The segment predicate of each class's mesh agrees.
#[test]
fn each_class_finds_its_way_on_its_own_mesh() {
    let map = class_fixture();
    let [g, s1, s2] = CLASSES;
    let mut pathfinder = Pathfinder::with_classes(&map, &[s1, s2]);
    let (low, high) = (point(3.5, 2.5), point(9.5, 2.5));
    assert!(
        !pathfinder.segment_is_passable(&map, &request(g, low, high), low, high),
        "ground does not step the cliff"
    );
    assert!(
        way_exists(&mut pathfinder, &map, request(g, low, high)),
        "ground reaches level 2 by the ramp"
    );
    for class in [s1, s2] {
        assert!(
            pathfinder.segment_is_passable(&map, &request(class, low, high), low, high),
            "{class:?} walks straight over the one-level cliff"
        );
        assert!(way_exists(&mut pathfinder, &map, request(class, low, high)));
    }
    // The level-3 plateau: only step 2 reaches it; step 1 and ground have no way.
    let (outside, plateau) = (point(15.5, 2.5), point(20.5, 2.5));
    let jump = request(s2, outside, plateau);
    assert!(
        pathfinder.segment_is_passable(&map, &jump, outside, plateau),
        "step 2 crosses the two-level cliff"
    );
    assert!(way_exists(&mut pathfinder, &map, jump));
    for class in [g, s1] {
        assert!(
            !way_exists(&mut pathfinder, &map, request(class, outside, plateau)),
            "{class:?} has no way onto the level-3 plateau"
        );
    }
}

/// The clean-room route layer's per-class walls (plan `2026-12-20-cleanroom-movement`
/// Amendment 18, A18-4): `WallMask::terrain_for` is `WallMask::terrain` for ground; under steps
/// 0, 1 and 2, on the straight cliffs of the class fixture and the diagonal and bevel fixtures,
/// a straight edge between two flat cells is walled exactly when the class does not connect them,
/// and a cut's or bevel's triangle is walled exactly when it is closed to the class; a larger
/// step never adds a wall.
#[test]
fn terrain_for_walls_follow_the_class_step() {
    use sim_map::fields::WallMask;
    let steps = i64::from(sim_map::fields::FINE_STEPS_PER_CELL);
    let mut checked = [0_u32; 2];
    for (name, map) in maps() {
        let ground = WallMask::terrain(&map).expect("invariant: shipped maps fit the lattice");
        assert_eq!(
            WallMask::terrain_for(&map, TerrainClass::GROUND)
                .as_ref()
                .ok(),
            Some(&ground),
            "{name}: ground equals the terrain mask"
        );
        let mut previous = ground.clone();
        for class in CLASSES {
            let mask = WallMask::terrain_for(&map, class).expect("invariant: the lattice fits");
            let lattice = mask.lattice();
            let wall = |qx: i64, qy: i64| lattice.index(qx, qy).is_some_and(|i| mask.is_wall(i));
            for index in 0..lattice.len() {
                let index = index as u32;
                assert!(
                    !mask.is_wall(index) || previous.is_wall(index),
                    "{name}: {class:?} adds a wall at point {index}"
                );
            }
            let clipped = |x: u32, y: u32| {
                map.diagonal_cut(x, y).is_some() || map.convex_bevels(x, y).directions().count() > 0
            };
            for y in 0..map.height() {
                for x in 0..map.width().saturating_sub(1) {
                    let (a, b) = ((x, y), (x + 1, y));
                    let flat = [a, b].iter().all(|&(cx, cy)| {
                        map.cell(cx, cy)
                            .is_ok_and(|c| c.ramp.is_none() && usable(c))
                            && map.terrain_step_is_connected((cx, cy), (cx, cy))
                            && !clipped(cx, cy)
                    });
                    if !flat {
                        continue;
                    }
                    let open = map.terrain_step_is_connected_in(class, a, b);
                    let mid = (i64::from(x + 1) * steps, i64::from(y) * steps + steps / 2);
                    assert_eq!(
                        wall(mid.0, mid.1),
                        !open,
                        "{name}: {class:?} edge {a:?}-{b:?}"
                    );
                    checked[0] += u32::from(!map.terrain_step_is_connected(a, b));
                }
            }
            for (cell, dir) in clips(&map) {
                if !map.terrain_step_is_connected(cell, cell) {
                    continue;
                }
                let corner = |v: u32, d: i8| (i64::from(v) + i64::from(d > 0)) * steps;
                let (qx, qy) = (
                    corner(cell.0, dir.0) - i64::from(dir.0),
                    corner(cell.1, dir.1) - i64::from(dir.1),
                );
                let open = map.clip_is_open_in(class, cell, dir);
                assert_eq!(
                    wall(qx, qy),
                    !open,
                    "{name}: {class:?} clip {cell:?} {dir:?}"
                );
                checked[1] += 1;
            }
            previous = mask;
        }
    }
    assert!(
        checked[0] > 0 && checked[1] > 0,
        "cliff edges and clips were checked: {checked:?}"
    );
}

/// A cliff jumper's route walls (plan `2026-12-20-cleanroom-movement` Amendment 22 (c), B-426):
/// `WallMask::terrain_for_with` passes the predicate exactly the cardinal edges that ground
/// walls and the class opens (each once); accepting every seam gives `terrain_for`, refusing
/// every seam walls every straight edge ground walls, and refusing one seam walls that edge's
/// points and no point the class's own walls leave open elsewhere.
#[test]
fn terrain_for_with_walls_exactly_the_refused_seams() {
    use sim_map::fields::{CliffSeam, WallMask};
    let steps = i64::from(sim_map::fields::FINE_STEPS_PER_CELL);
    let mut refused_any = false;
    for (name, map) in maps() {
        for class in CLASSES.into_iter().filter(|c| !c.is_ground()) {
            let open = WallMask::terrain_for(&map, class).expect("invariant: the lattice fits");
            let mut seen = Vec::new();
            let all = WallMask::terrain_for_with(&map, class, |seam| {
                seen.push(seam);
                true
            })
            .expect("invariant: the lattice fits");
            assert_eq!(all, open, "{name}: {class:?} accepting every seam");
            let mut expected = Vec::new();
            for y in 0..map.height() {
                for x in 0..map.width() {
                    let cell = (x, y);
                    if !map.terrain_step_is_connected(cell, cell) {
                        continue;
                    }
                    for neighbour in [(x + 1, y), (x, y + 1)] {
                        if neighbour.0 < map.width()
                            && neighbour.1 < map.height()
                            && map.terrain_step_is_connected(neighbour, neighbour)
                            && map.terrain_step_is_connected_in(class, cell, neighbour)
                            && !map.terrain_step_is_connected(cell, neighbour)
                        {
                            expected.push(CliffSeam { cell, neighbour });
                        }
                    }
                }
            }
            seen.sort_by_key(|s| (s.cell.1, s.cell.0, s.neighbour.1, s.neighbour.0));
            expected.sort_by_key(|s| (s.cell.1, s.cell.0, s.neighbour.1, s.neighbour.0));
            assert_eq!(seen, expected, "{name}: {class:?} seams offered");
            let Some(&victim) = expected.first() else {
                continue;
            };
            let one = WallMask::terrain_for_with(&map, class, |seam| seam != victim)
                .expect("invariant: the lattice fits");
            let lattice = one.lattice();
            let (cx, cy) = (i64::from(victim.cell.0), i64::from(victim.cell.1));
            let on_edge = |qx: i64, qy: i64| {
                if victim.neighbour.0 > victim.cell.0 {
                    qx == (cx + 1) * steps && (cy * steps..=(cy + 1) * steps).contains(&qy)
                } else {
                    qy == (cy + 1) * steps && (cx * steps..=(cx + 1) * steps).contains(&qx)
                }
            };
            for qy in 0..i64::from(lattice.height()) {
                for qx in 0..i64::from(lattice.width()) {
                    let index = lattice.index(qx, qy).expect("invariant: on the lattice");
                    let expect = open.is_wall(index) || on_edge(qx, qy);
                    assert_eq!(
                        one.is_wall(index),
                        expect,
                        "{name}: {class:?} point ({qx}, {qy})"
                    );
                }
            }
            refused_any = true;
        }
    }
    assert!(refused_any, "some fixture offers a cliff seam");
}
