//! Integration tests of the constrained Delaunay navigation mesh (sc2 pathfinding WP5).
//!
//! # Responsibility
//! Checks the mesh's construction laws through the public API: exact predicates on adversarial
//! input, a valid counter-clockwise triangulation that tiles the map, the constrained Delaunay
//! property, every constraint run present as an edge, labels that agree with the terrain cell by
//! cell, independence from structure insertion order, exact restoration after a structure is
//! removed, and a pinned digest of the showcase mesh.
//!
//! # How it fits
//! The mesh is latent (plan `docs/plans/2026-11-09-sc2-pathfinding.md`, WP5): the search and the
//! segment predicate are tested in `funnel_tests.rs`, `pathfinding_properties.rs` and
//! `reachability_tests.rs`. Two tests of plan `2026-12-14-partial-knowledge-navigation` live here
//! because they need this file's maps: B-286's request on its ported map (`support/retry_map.rs`)
//! and P-12 (a pass's work bound under the visit cap on a lattice of unknown structures).
//!
//! # Invariants
//! The digest test embeds the shipped map bytes so it also runs under `wasm32-wasip1`, where the
//! file system is not mapped: `cargo test -p sim_map --test navmesh_tests --target wasm32-wasip1
//! -- digest`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::expect_used,
    clippy::panic,
    clippy::many_single_char_names,
    reason = "test maps are at most 64 cells a side, so every index fits every integer type; \
              a broken mesh law must fail the test loudly"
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
#[path = "support/retry_map.rs"]
mod retry_map;

use mesh_laws::{check_mesh_laws, check_runs};
use proptest::collection::vec;
use proptest::prelude::*;
use sim_map::navmesh::predicates::{
    incircle, orient2d, LatticePoint, LATTICE_PER_CELL, NAV_MESH_MAX_DIMENSION,
};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, MapFile, NavMesh, TriangleKind};
use sim_types::{EntityId, SimScalar, SimVec2};

fn mesh_of(map: &GameMap) -> NavMesh {
    NavMesh::build(map).expect("invariant: test maps are far below the mesh size limit")
}

fn masked_map(side: u32, blocked: &[bool]) -> GameMap {
    let mut map = GameMap::new(side, side, MapCell::default_ground(CliffLevel(1)))
        .expect("invariant: a positive side is a valid map size");
    for (cell, &is_blocked) in map.cells_mut().iter_mut().zip(blocked) {
        if is_blocked {
            cell.flags = CellFlags::empty();
        }
    }
    map
}

/// Every cell centre lies in a triangle whose label is the cell's terrain.
fn check_labels(map: &GameMap, mesh: &NavMesh) -> Result<(), String> {
    for y in 0..map.height() {
        for x in 0..map.width() {
            let mut centre = map.cell_to_world_center(x, y).map_err(|e| e.to_string())?;
            if let Some(cut) = map.diagonal_cut(x, y) {
                // A cut cell's centre lies on its foot, a wall between its open half and the
                // blocked outer triangle (plan `2026-12-02-diagonal-cliff-walkability` D-3): the
                // law is read an eighth of a cell behind the foot, and beyond it is `Blocked`.
                let eighth = SimScalar::from_raw(1 << 29);
                let step = |d: i8| if d > 0 { eighth } else { -eighth };
                let beyond = SimVec2::new(centre.x + step(cut.dir.0), centre.y + step(cut.dir.1));
                let t = mesh.locate(beyond).ok_or("cut cell off the mesh")?;
                if mesh.label(t).kind != TriangleKind::Blocked {
                    return Err(format!(
                        "cut cell ({x}, {y}): beyond the foot is {:?}",
                        mesh.label(t)
                    ));
                }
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
                return Err(format!(
                    "cell ({x}, {y}): {expected:?} but triangle says {label:?}"
                ));
            }
            if usable && (label.cliff_level != cell.cliff_level.0 || label.ramp != cell.ramp) {
                return Err(format!(
                    "cell ({x}, {y}) tag differs from triangle {label:?}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn predicates_are_exact_on_adversarial_input() {
    let p = LatticePoint::new;
    // Collinear points far apart and close together.
    assert_eq!(orient2d(p(0, 0), p(1023, 1023), p(512, 512)), 0);
    assert!(orient2d(p(0, 0), p(1024, 1023), p(512, 511)) < 0);
    // Cocircular lattice points: a square and a 3-4-5 set on the same circle.
    assert_eq!(incircle(p(0, 0), p(1024, 0), p(1024, 1024), p(0, 1024)), 0);
    assert_eq!(incircle(p(5, 0), p(0, 5), p(-5, 0), p(3, -4)), 0);
    assert!(incircle(p(5, 0), p(0, 5), p(-5, 0), p(3, -3)) > 0);
    assert!(incircle(p(5, 0), p(0, 5), p(-5, 0), p(4, -4)) < 0);
    // A sliver at the largest supported coordinate stays exact.
    let m = NAV_MESH_MAX_DIMENSION as i32;
    assert!(orient2d(p(0, 0), p(m, m - 1), p(m - 1, m - 2)) != 0);
    assert!(incircle(p(0, 0), p(m, 0), p(m, m), p(m - 1, 1)) > 0);
}

#[test]
fn shipped_maps_satisfy_every_mesh_law() {
    for file in [arena::DEFAULT_ARENA_FILE, arena::SHOWCASE_CANYON_FILE] {
        let map = arena::load_game_map(file);
        let mesh = mesh_of(&map);
        check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{file}: {e}"));
        check_runs(&mesh).unwrap_or_else(|e| panic!("{file}: {e}"));
        check_labels(&map, &mesh).unwrap_or_else(|e| panic!("{file}: {e}"));
    }
}

/// An open map is its rectangle with its four corners bevelled (plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3): the four corners and the two ends of
/// each corner's toe are the only vertices, each corner's triangle beyond its toe is `Blocked`,
/// and the rest is open. Before the bevels the mesh was the rectangle's two triangles.
#[test]
fn an_open_map_is_its_rectangle_with_bevelled_corners() {
    let map = masked_map(8, &[false; 64]);
    let mesh = mesh_of(&map);
    assert_eq!(mesh.vertex_count(), 12);
    let blocked = (0..mesh.triangle_count() as u32)
        .filter(|&t| mesh.label(t).kind == TriangleKind::Blocked)
        .count();
    assert_eq!(blocked, 4, "one triangle beyond each corner's toe");
    // An octagon of eight vertices triangulates into six triangles.
    assert_eq!(mesh.triangle_count(), 4 + 6);
}

#[test]
fn structure_order_does_not_matter_and_removal_restores_the_terrain_mesh() {
    let terrain = arena::default_arena();
    let base = mesh_of(&terrain);
    let (a, b) = (EntityId(9_001), EntityId(9_002));
    let mut forward = terrain.clone();
    forward
        .place_structure(a, (10, 10), sim_map::StructureFootprint::square(3, 3))
        .expect("invariant: open ground");
    forward
        .place_structure(b, (13, 10), sim_map::StructureFootprint::square(2, 2))
        .expect("invariant: open ground");
    let mut backward = terrain.clone();
    backward
        .place_structure(b, (13, 10), sim_map::StructureFootprint::square(2, 2))
        .expect("invariant: open ground");
    backward
        .place_structure(a, (10, 10), sim_map::StructureFootprint::square(3, 3))
        .expect("invariant: open ground");
    let with_both = mesh_of(&forward);
    assert_eq!(with_both, mesh_of(&backward));
    assert_ne!(with_both, base);
    check_mesh_laws(&with_both).unwrap_or_else(|e| panic!("{e}"));
    check_labels(&forward, &with_both).unwrap_or_else(|e| panic!("{e}"));
    forward
        .remove_structure(a)
        .expect("invariant: placed above");
    forward
        .remove_structure(b)
        .expect("invariant: placed above");
    let restored = mesh_of(&forward);
    assert_eq!(restored, base);
    assert_eq!(restored.digest(), base.digest());
}

#[test]
fn pathfinder_rebuilds_its_mesh_on_structure_change() {
    let mut map = arena::default_arena();
    let mut pathfinder = sim_map::Pathfinder::new(&map);
    let before = pathfinder.navmesh().map(NavMesh::digest);
    map.place_structure(
        EntityId(77),
        (20, 20),
        sim_map::StructureFootprint::square(2, 2),
    )
    .expect("invariant: open ground");
    pathfinder.recompute_clearance(&map);
    let placed = pathfinder.navmesh().map(NavMesh::digest);
    assert_ne!(before, placed);
    map.remove_structure(EntityId(77))
        .expect("invariant: placed above");
    pathfinder.recompute_clearance(&map);
    assert_eq!(pathfinder.navmesh().map(NavMesh::digest), before);
}

/// The showcase mesh digest, pinned. It must be identical on every target, including
/// `wasm32-wasip1`; a change to the construction must re-pin it deliberately.
///
/// Re-pinned for plan `2026-11-18-contour-footprints` `WP1a`: the digest now eats world coordinates
/// and reduced widths; the mesh is unchanged.
///
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` WP2 (B-251) (before, `0x4a14_9269_337f_3464`): the showcase's 24 diagonal
/// cut cells carry their feet as diagonal `Wall` constraints and label the triangles beyond them
/// `Blocked`. A map with no cut builds the mesh it built before (`default_arena`'s pins hold).
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (B-250) (before,
/// `0x0bc3_0260_c964_b99f`): every convex plateau corner, the map's four corners included, carries its
/// bevel's toe as two diagonal `Wall` edges between the edge midpoints beside it and labels the
/// triangle beyond it `Blocked`; the toe ends are inserted after every other vertex.
const SHOWCASE_MESH_DIGEST: u64 = 0x8464_cb61_34f4_24ab;

#[test]
fn digest_of_the_showcase_mesh_is_pinned() {
    let text = include_str!("../../../assets/maps/showcase_canyon.scmap.ron");
    let map = MapFile::from_ron_str(text)
        .and_then(|file| file.decode())
        .and_then(|document| document.to_game_map())
        .expect("invariant: the shipped showcase map decodes");
    let mesh = mesh_of(&map);
    assert_eq!(
        mesh.digest(),
        SHOWCASE_MESH_DIGEST,
        "digest {:#x}",
        mesh.digest()
    );
    assert_eq!(
        mesh_of(&map),
        mesh,
        "construction is deterministic within a run"
    );
}

#[test]
fn a_point_on_a_vertex_or_edge_locates_to_a_touching_triangle() {
    let map = arena::default_arena();
    let mesh = mesh_of(&map);
    for v in 0..mesh.vertex_count() as u32 {
        let p = mesh.vertex(v);
        let Some(t) = mesh.locate(p.to_sim()) else {
            panic!("vertex {p:?} is on the map");
        };
        let corners = mesh.triangle_vertices(t).map(|i| mesh.vertex(i));
        assert!((0..3).all(|k| orient2d(corners[(k + 1) % 3], corners[(k + 2) % 3], p) >= 0));
    }
    assert!(mesh
        .locate(SimVec2::new(-SimScalar::ONE, SimScalar::ONE))
        .is_none());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_masks_give_valid_constrained_delaunay_meshes(
        blocked in vec((0..4u8).prop_map(|roll| roll == 0), 20 * 20),
    ) {
        let map = masked_map(20, &blocked);
        let mesh = mesh_of(&map);
        check_mesh_laws(&mesh).map_err(TestCaseError::fail)?;
        check_runs(&mesh).map_err(TestCaseError::fail)?;
        check_labels(&map, &mesh).map_err(TestCaseError::fail)?;
    }

    #[test]
    fn rebuilding_after_place_and_remove_equals_a_fresh_build(
        blocked in vec((0..6u8).prop_map(|roll| roll == 0), 20 * 20),
        x in 1u32..16, y in 1u32..16, w in 1u8..4, h in 1u8..4,
    ) {
        let mut map = masked_map(20, &blocked);
        let fresh = mesh_of(&map);
        if map.place_structure(EntityId(5), (x, y), sim_map::StructureFootprint::square(w, h)).is_ok() {
            let placed = mesh_of(&map);
            check_mesh_laws(&placed).map_err(TestCaseError::fail)?;
            check_labels(&map, &placed).map_err(TestCaseError::fail)?;
            map.remove_structure(EntityId(5)).map_err(|e| TestCaseError::fail(e.to_string()))?;
        }
        prop_assert_eq!(mesh_of(&map), fresh);
    }
}

/// A seeded draw in `[low, high)` (`SplitMix64`), so the property below is reproducible on every
/// target without a random-number crate.
fn draw(state: &mut u64, low: f64, high: f64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    #[expect(clippy::cast_precision_loss, reason = "a test draw")]
    let unit = (z >> 11) as f64 / (1_u64 << 53) as f64;
    low + (high - low) * unit
}

/// T-13 of plan `2026-11-18-inner-radius` (property): a smaller disc routes wherever a larger
/// one does. On both shipped maps, bare and with seeded 2 × 2 structures, 500 seeded start and
/// goal pairs are searched, each at one of the radius pairs of the terrain radius in turn
/// (0.3125 against 0.375, 0.375 against 0.5625, 0.5 against 0.625, 0.5625 against 1.0, in world
/// units; 125 pairs each, which keeps the target fast): whenever the larger disc has a route,
/// the smaller one has one too. The terrain radius only ever shrinks
/// a body against terrain, so this is what keeps it from losing a route the collision radius
/// had.
#[test]
fn a_smaller_disc_routes_wherever_a_larger_one_does() {
    const PAIRS: [(f64, f64); 4] = [
        (0.3125, 0.375),
        (0.375, 0.5625),
        (0.5, 0.625),
        (0.5625, 1.0),
    ];
    let mut rng = 0x1B_116_u64;
    let mut both = 0_u32;
    for file in [arena::DEFAULT_ARENA_FILE, arena::SHOWCASE_CANYON_FILE] {
        for with_structures in [false, true] {
            let mut map = arena::load_game_map(file);
            let (width, height) = (f64::from(map.width()), f64::from(map.height()));
            if with_structures {
                let mut placed = 0;
                for index in 0..24_u32 {
                    let x = draw(&mut rng, 1.0, width - 3.0) as u32;
                    let y = draw(&mut rng, 1.0, height - 3.0) as u32;
                    // A site on a cliff or ramp is refused; the others stand.
                    placed += u32::from(
                        map.place_structure(
                            EntityId(100 + index),
                            (x, y),
                            sim_map::StructureFootprint::square(2, 2),
                        )
                        .is_ok(),
                    );
                }
                assert!(placed >= 8, "{file}: only {placed} structures stand");
            }
            let mut pathfinder = sim_map::Pathfinder::new(&map);
            for index in 0..500 {
                let start = SimVec2::new(
                    SimScalar::from_num(draw(&mut rng, 0.0, width)),
                    SimScalar::from_num(draw(&mut rng, 0.0, height)),
                );
                let goal = SimVec2::new(
                    SimScalar::from_num(draw(&mut rng, 0.0, width)),
                    SimScalar::from_num(draw(&mut rng, 0.0, height)),
                );
                {
                    let (small, large) = PAIRS[index % PAIRS.len()];
                    let request = |radius: f64| sim_map::PathRequest {
                        start,
                        goal,
                        radius: SimScalar::from_num(radius),
                    };
                    if pathfinder.find_path(&map, &request(large)).is_ok() {
                        assert!(
                            pathfinder.find_path(&map, &request(small)).is_ok(),
                            "{file} (structures: {with_structures}): {start:?} to {goal:?} \
                             routes at {large} but not at {small}"
                        );
                        both += 1;
                    }
                }
            }
        }
    }
    assert!(both > 250, "only {both} searches found a route");
}

// ---------------------------------------------------------------------------------------------
// Contour footprints (plan `2026-11-18-contour-footprints` WP3, D-4).
// ---------------------------------------------------------------------------------------------

/// A seeded integer draw in `0..bound` (`SplitMix64`).
fn draw_below(state: &mut u64, bound: u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    z % bound
}

/// The 5.0.14 footprints of §2.3 as `(cells, half-width, half-height, chamfer)` in quarter
/// cells, plus a scratch 3×2.
const SHAPES: [(u8, u8, u16, u16, u16); 7] = [
    (5, 5, 10, 10, 6),
    (3, 3, 6, 6, 2),
    (3, 3, 6, 6, 3),
    (2, 2, 4, 4, 2),
    (2, 2, 2, 2, 1),
    (1, 1, 2, 2, 0),
    (3, 2, 6, 4, 2),
];

fn footprint(index: usize, square: bool) -> sim_map::StructureFootprint {
    let (width, height, hw, hh, c) = SHAPES[index % SHAPES.len()];
    if square {
        return sim_map::StructureFootprint::square(width, height);
    }
    sim_map::StructureFootprint {
        width,
        height,
        shape: sim_types::FootprintShape::Box {
            half_width_q: hw,
            half_height_q: hh,
            chamfer_q: c,
        },
    }
}

/// Places up to `count` seeded structures of the §2.3 sizes on `map`, each where it fits;
/// `square` gives every one the full box of its cells. Returns how many were placed.
fn place_seeded(map: &mut GameMap, seed: u64, count: u32, square: bool) -> u32 {
    let mut state = seed;
    let mut placed = 0;
    for attempt in 0..count * 8 {
        if placed == count {
            break;
        }
        let shape = draw_below(&mut state, SHAPES.len() as u64) as usize;
        let x = draw_below(&mut state, u64::from(map.width() - 5)) as u32;
        let y = draw_below(&mut state, u64::from(map.height() - 5)) as u32;
        if map
            .place_structure(EntityId(20_000 + attempt), (x, y), footprint(shape, square))
            .is_ok()
        {
            placed += 1;
        }
    }
    placed
}

fn showcase_map() -> GameMap {
    let text = include_str!("../../../assets/maps/showcase_canyon.scmap.ron");
    MapFile::from_ron_str(text)
        .and_then(|file| file.decode())
        .and_then(|document| document.to_game_map())
        .expect("invariant: the shipped showcase map decodes")
}

/// The digest of the showcase mesh with 24 seeded square structures, computed by this same test
/// on the tree before the contour cut (WP2 of plan `2026-11-18-contour-footprints`, where
/// structures cut whole cells).
///
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` WP2 (B-251) (before, `0xb220_7731_a3e3_10c8`): the showcase's diagonal
/// cuts wall their feet and block their outer triangles, and placement refuses a footprint on a
/// cut cell.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (B-250) (before,
/// `0x156a_ef01_20fc_a372`): every convex plateau corner, the map's four corners included, carries its
/// bevel's toe as two diagonal `Wall` edges between the edge midpoints beside it and labels the
/// triangle beyond it `Blocked`; the toe ends are inserted after every other vertex.
const SQUARE_STRUCTURES_MESH_DIGEST: u64 = 0x1d4e_0974_17a3_5150;

/// D-4's equivalence: a structure whose shape is the full box of its cells cuts exactly the mesh
/// the cell cut made.
#[test]
fn a_square_shape_cuts_the_mesh_as_cells_did() {
    let mut map = showcase_map();
    assert_eq!(place_seeded(&mut map, 0x5eed, 24, true), 24);
    let mesh = mesh_of(&map);
    check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_labels(&map, &mesh).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        mesh.digest(),
        SQUARE_STRUCTURES_MESH_DIGEST,
        "digest {:#x}",
        mesh.digest()
    );
}

/// The vertex sum of triangle `t` in lattice units: three times its centroid.
fn centroid_sum(mesh: &NavMesh, t: u32) -> (i64, i64) {
    mesh.triangle_vertices(t)
        .map(|v| mesh.vertex(v))
        .iter()
        .fold((0, 0), |(x, y), p| (x + i64::from(p.x), y + i64::from(p.y)))
}

/// Whether the point whose coordinates times three are `(sx, sy)` lattice units (a triangle's
/// vertex sum, [`centroid_sum`]) lies in the open triangle `T_V` beyond the toe of some convex
/// bevel, by `support/bevel.rs`'s independent rule (plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-1′; B-290). Exact: with `C` the
/// bevel's corner and `(dx, dy)` its direction, both in grid cells, the point is strictly inside
/// the corner's cell on each leg (`d·(s − 3·L·C) < 0` per axis, `L` lattice units per cell) and
/// strictly beyond the toe `dx·x + dy·y = dx·Cx + dy·Cy − ½`.
fn in_a_bevel_triangle(map: &GameMap, (sx, sy): (i64, i64)) -> bool {
    let per_cell = 3 * i64::from(LATTICE_PER_CELL);
    let (Ok(x), Ok(y)) = (
        u32::try_from(sx.div_euclid(per_cell)),
        u32::try_from(sy.div_euclid(per_cell)),
    ) else {
        return false;
    };
    bevel::bevels_near(map, x, y).iter().any(|bevel| {
        let (cx, cy) = bevel::bevel_corner(bevel);
        let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
        let inside = dx * (sx - per_cell * cx) < 0 && dy * (sy - per_cell * cy) < 0;
        let beyond = 2 * (dx * sx + dy * sy) - per_cell * (2 * (dx * cx + dy * cy) - 1) > 0;
        inside && beyond
    })
}

/// Every structure triangle lies in one footprint cell and inside its structure's shape, and
/// outside every bevel triangle. A triangle inside a shape and beyond a convex bevel's toe is
/// `Blocked`: terrain no ground unit enters, known to every player, so it stays closed to a
/// request that does not know the structure (plan `2026-12-02-diagonal-cliff-walkability`
/// Amendment 3, D-3′ item 5; B-290). Every other triangle's centroid is outside every shape.
fn check_contour_labels(map: &GameMap, mesh: &NavMesh) -> Result<(), String> {
    let per_cell = i64::from(LATTICE_PER_CELL);
    for t in 0..mesh.triangle_count() as u32 {
        let (sx, sy) = centroid_sum(mesh, t);
        let inside: Vec<EntityId> = map
            .structures()
            .values()
            .filter(|placed| placed.contains_open_scaled(sx, sy, 3))
            .map(|placed| placed.id)
            .collect();
        let beyond_toe = in_a_bevel_triangle(map, (sx, sy));
        match mesh.label(t).kind {
            TriangleKind::Structure(id) => {
                if inside != [id] {
                    return Err(format!("structure triangle {t} of {id:?} is in {inside:?}"));
                }
                if beyond_toe {
                    return Err(format!(
                        "structure triangle {t} of {id:?} lies beyond a bevel's toe"
                    ));
                }
                let corners = mesh.triangle_vertices(t).map(|v| mesh.vertex(v));
                let (cx, cy) = (sx.div_euclid(3 * per_cell), sy.div_euclid(3 * per_cell));
                for p in corners {
                    let (x, y) = (i64::from(p.x), i64::from(p.y));
                    if x < cx * per_cell
                        || x > (cx + 1) * per_cell
                        || y < cy * per_cell
                        || y > (cy + 1) * per_cell
                    {
                        return Err(format!("structure triangle {t} leaves cell ({cx}, {cy})"));
                    }
                }
            }
            TriangleKind::Resource(node) => {
                return Err(format!(
                    "triangle {t} is node {node:?}'s, but no node stands"
                ));
            }
            TriangleKind::Blocked => {
                if !inside.is_empty() && !beyond_toe {
                    return Err(format!(
                        "triangle {t} lies in {inside:?}, beyond no bevel's toe, but is not \
                         labelled"
                    ));
                }
            }
            TriangleKind::Open => {
                if !inside.is_empty() {
                    return Err(format!(
                        "triangle {t} lies in {inside:?} but is not labelled"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// B-290: the layout `contour_meshes_build_for_seeded_layouts` drew from seed
/// `15621195361901409399` with five structures, placed explicitly. The 1x1 full-cell structure at
/// `(63, 29)` covers a cell whose north-east corner `(64, 30)` is a convex plateau corner against
/// the map's east border, so its bevel triangle `{(256, 120), (256, 118), (254, 120)}` (lattice
/// units) lies inside the shape. The mesh labels it `Blocked`, beyond the toe (plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-3′ item 5), never `Open`, and the rest
/// of the cell is the structure's.
#[test]
fn a_bevel_triangle_under_a_structure_is_blocked() {
    let mut map = arena::default_arena();
    let layout = [
        (30_000, 1, (3, 7)),
        (30_001, 6, (55, 27)),
        (30_002, 3, (58, 27)),
        (30_006, 6, (60, 27)),
        (30_007, 5, (63, 29)),
    ];
    for (id, shape, cell) in layout {
        map.place_structure(EntityId(id), cell, footprint(shape, false))
            .expect("invariant: the seeded layout placed this structure here");
    }
    let id = EntityId(30_007);
    assert!(
        map.convex_bevels(63, 29).contains((1, 1)),
        "premise: (63, 29) is bevelled towards its north-east corner"
    );
    let mesh = mesh_of(&map);
    check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_runs(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_contour_labels(&map, &mesh).unwrap_or_else(|e| panic!("{e}"));
    check_run_geometry(&map, &mesh).unwrap_or_else(|e| panic!("{e}"));
    let (mut blocked, mut structure) = (0, 0);
    for t in 0..mesh.triangle_count() as u32 {
        let (sx, sy) = centroid_sum(&mesh, t);
        let placed = map.structures().get(&id).expect("invariant: placed above");
        if !placed.contains_open_scaled(sx, sy, 3) {
            continue;
        }
        let corners = mesh.triangle_vertices(t).map(|v| mesh.vertex(v));
        match mesh.label(t).kind {
            TriangleKind::Blocked => {
                blocked += 1;
                let mut points: Vec<(i32, i32)> = corners.iter().map(|p| (p.x, p.y)).collect();
                points.sort_unstable();
                assert_eq!(points, [(254, 120), (256, 118), (256, 120)], "triangle {t}");
                assert!(in_a_bevel_triangle(&map, (sx, sy)), "triangle {t}");
            }
            TriangleKind::Structure(owner) => {
                assert_eq!(owner, id, "triangle {t}");
                structure += 1;
            }
            other => panic!("triangle {t} inside {id:?} is {other:?}"),
        }
    }
    assert_eq!(blocked, 1, "the one bevel triangle under the structure");
    assert!(structure > 0, "the rest of the cell is the structure's");
}

#[test]
fn contour_structure_triangles_lie_in_one_cell() {
    let mut map = arena::default_arena();
    assert_eq!(place_seeded(&mut map, 0xc0de, 12, false), 12);
    let mesh = mesh_of(&map);
    check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_runs(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_contour_labels(&map, &mesh).unwrap_or_else(|e| panic!("{e}"));
}

/// D-8, plan §2.2: a 5×5 contour's corner cell centre is open ground (0.354 from its chamfer),
/// while a 3×3 contour's corner cell centre is inside its shape.
#[test]
fn a_cut_corner_is_open_ground() {
    let mut map = arena::default_arena();
    map.place_structure(EntityId(1), (10, 10), footprint(0, false))
        .expect("invariant: open ground");
    map.place_structure(EntityId(2), (20, 10), footprint(1, false))
        .expect("invariant: open ground");
    let mesh = mesh_of(&map);
    let label_at = |x: u32, y: u32| {
        let centre = map
            .cell_to_world_center(x, y)
            .expect("invariant: on the map");
        mesh.label(mesh.locate(centre).expect("invariant: on the map"))
            .kind
    };
    for (x, y) in [(10, 10), (14, 10), (10, 14), (14, 14)] {
        assert_eq!(
            label_at(x, y),
            TriangleKind::Open,
            "5x5 corner cell ({x}, {y})"
        );
    }
    assert_eq!(label_at(12, 12), TriangleKind::Structure(EntityId(1)));
    for (x, y) in [(20, 10), (22, 10), (20, 12), (22, 12)] {
        assert_eq!(
            label_at(x, y),
            TriangleKind::Structure(EntityId(2)),
            "3x3 corner cell ({x}, {y})"
        );
    }
}

#[test]
fn removing_a_contour_structure_restores_the_terrain_mesh() {
    let terrain = arena::default_arena();
    let base = mesh_of(&terrain);
    let mut map = terrain.clone();
    map.place_structure(EntityId(3), (12, 12), footprint(0, false))
        .expect("invariant: open ground");
    map.place_structure(EntityId(4), (17, 17), footprint(1, false))
        .expect("invariant: open ground");
    map.place_structure(EntityId(5), (20, 12), footprint(4, false))
        .expect("invariant: open ground");
    let placed = mesh_of(&map);
    assert_ne!(placed.digest(), base.digest());
    for id in [3, 4, 5] {
        map.remove_structure(EntityId(id))
            .expect("invariant: placed above");
    }
    let restored = mesh_of(&map);
    assert_eq!(restored, base);
    assert_eq!(restored.digest(), base.digest());
}

/// Every constraint run lies on a structure's contour, on one of its interior cell lines, or on
/// a cell edge (terrain).
fn check_run_geometry(map: &GameMap, mesh: &NavMesh) -> Result<(), String> {
    let per_cell = LATTICE_PER_CELL;
    for run in mesh.constraint_runs() {
        let (a, b) = (run.from, run.to);
        let axis = a.x == b.x || a.y == b.y;
        let on_cell_line =
            (a.x == b.x && a.x % per_cell == 0) || (a.y == b.y && a.y % per_cell == 0);
        if axis && on_cell_line {
            continue;
        }
        // A convex bevel's toe runs from the edge midpoint `B` to the edge midpoint `L` beside
        // its corner (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-3′).
        let on_toe = (0..map.height()).any(|y| {
            (0..map.width()).any(|x| {
                map.convex_bevels(x, y).bevels((x, y)).any(|bevel| {
                    let (cx, cy) = bevel.corner();
                    let (cx, cy) = (cx as i32 * per_cell, cy as i32 * per_cell);
                    let half = per_cell / 2;
                    let (dx, dy) = (i32::from(bevel.dir.0), i32::from(bevel.dir.1));
                    let ends = [(cx, cy - half * dy), (cx - half * dx, cy)];
                    ends.contains(&(a.x, a.y)) && ends.contains(&(b.x, b.y)) && a != b
                })
            })
        });
        if on_toe {
            continue;
        }
        // Otherwise it must lie on some structure's contour.
        let on_contour = map.structures().values().any(|placed| {
            let footprint = placed.footprint();
            let vertices = footprint.contour();
            let count = vertices.len();
            (0..count).any(|i| {
                let (u, v) = (vertices[i], vertices[(i + 1) % count]);
                let collinear = |p: LatticePoint| {
                    i64::from(v.x - u.x) * i64::from(p.y - u.y)
                        == i64::from(v.y - u.y) * i64::from(p.x - u.x)
                };
                let within = |p: LatticePoint| {
                    p.x >= u.x.min(v.x)
                        && p.x <= u.x.max(v.x)
                        && p.y >= u.y.min(v.y)
                        && p.y <= u.y.max(v.y)
                };
                collinear(a) && collinear(b) && within(a) && within(b)
            })
        });
        if !on_contour {
            return Err(format!(
                "run {run:?} is neither a cell edge nor on a contour"
            ));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Seeded layouts of up to 12 contour structures, touching, face-adjacent, diagonal and
    /// beside cliffs on the default arena: the build never fails, labels follow the shapes, and
    /// every constraint lies on a contour, a clipped cell line or a terrain edge.
    #[test]
    fn contour_meshes_build_for_seeded_layouts(seed in any::<u64>(), count in 1u32..=12) {
        let mut map = arena::default_arena();
        let mut state = seed;
        let mut placed = 0;
        let mut previous: Option<(u32, u32, u8, u8)> = None;
        for attempt in 0..count * 6 {
            if placed == count {
                break;
            }
            let shape = draw_below(&mut state, SHAPES.len() as u64) as usize;
            let print = footprint(shape, false);
            // Half the time, put the next structure flush against the previous one's east or
            // north face, or on its north-east corner.
            let cell = match (previous, draw_below(&mut state, 6)) {
                (Some((x, y, w, _)), 0) => (x + u32::from(w), y),
                (Some((x, y, _, h)), 1) => (x, y + u32::from(h)),
                (Some((x, y, w, h)), 2) => (x + u32::from(w), y + u32::from(h)),
                _ => (
                    draw_below(&mut state, u64::from(map.width() - 5)) as u32,
                    draw_below(&mut state, u64::from(map.height() - 5)) as u32,
                ),
            };
            if map.place_structure(EntityId(30_000 + attempt), cell, print).is_ok() {
                placed += 1;
                previous = Some((cell.0, cell.1, print.width, print.height));
            }
        }
        let mesh = NavMesh::build(&map).map_err(|e| TestCaseError::fail(e.to_string()))?;
        check_mesh_laws(&mesh).map_err(TestCaseError::fail)?;
        check_runs(&mesh).map_err(TestCaseError::fail)?;
        check_contour_labels(&map, &mesh).map_err(TestCaseError::fail)?;
        check_run_geometry(&map, &mesh).map_err(TestCaseError::fail)?;
    }
}

/// Funnel fallbacks to portal midpoints among seeded structures on the default arena: routes at
/// the shipped terrain radii between seeded points where the disc fits, as `(routed, fallbacks,
/// exact fits)`. An exact fit is a fallback a disc 1/4096 smaller avoids: a disc exactly as wide
/// as a bent channel, which TA* admits (`(2r)² ≤ w²`) and no polyline rounds under the strict
/// segment predicate.
fn fallback_counts(layouts: u64, square: bool) -> (u32, u32, u32) {
    let (mut routed, mut fallbacks, mut exact) = (0, 0, 0);
    for layout in 0..layouts {
        let mut state = layout.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut map = arena::default_arena();
        let count = 1 + (layout % 12) as u32;
        let mut placed = 0;
        for attempt in 0..count * 6 {
            if placed == count {
                break;
            }
            let shape = draw_below(&mut state, SHAPES.len() as u64) as usize;
            let cell = (
                draw_below(&mut state, u64::from(map.width() - 5)) as u32,
                draw_below(&mut state, u64::from(map.height() - 5)) as u32,
            );
            if map
                .place_structure(EntityId(40_000 + attempt), cell, footprint(shape, square))
                .is_ok()
            {
                placed += 1;
            }
        }
        let mut pathfinder = sim_map::Pathfinder::new(&map);
        for _ in 0..16 {
            let mut cell = || {
                let x = draw_below(&mut state, u64::from(map.width())) as u32;
                let y = draw_below(&mut state, u64::from(map.height())) as u32;
                map.cell_to_world_center(x, y).ok()
            };
            let (Some(start), Some(goal)) = (cell(), cell()) else {
                continue;
            };
            let radius = SHIPPED_TERRAIN_RADII
                [draw_below(&mut state, SHIPPED_TERRAIN_RADII.len() as u64) as usize];
            let request = sim_map::PathRequest {
                start,
                goal,
                radius: SimScalar::from_raw(radius << 28),
            };
            let fits = |p: SimVec2, pathfinder: &mut sim_map::Pathfinder| {
                pathfinder.segment_is_passable(&map, &request.into(), p, p)
            };
            if !fits(start, &mut pathfinder) || !fits(goal, &mut pathfinder) {
                continue;
            }
            let Ok(route) = pathfinder.find_route_mesh(&map, &request.into()) else {
                continue;
            };
            routed += 1;
            if route.fallback {
                fallbacks += 1;
                let smaller = sim_map::PathRequest {
                    radius: request.radius - SimScalar::from_raw(1 << 20),
                    ..request
                };
                exact += u32::from(
                    pathfinder
                        .find_route_mesh(&map, &smaller.into())
                        .is_ok_and(|route| !route.fallback),
                );
            }
        }
    }
    (routed, fallbacks, exact)
}

/// The shipped terrain radii, in sixteenths of a world unit: 0.3125 to 1.0.
const SHIPPED_TERRAIN_RADII: [i64; 9] = [5, 6, 8, 9, 10, 12, 14, 15, 16];

/// Plan `2026-11-18-contour-footprints` Amendment 1, as plan `2026-11-19-funnel-fallbacks`
/// completes it (B-141): on 150 seeded layouts of the §2.3 shapes, with contours and with full
/// squares, no route between points where the disc fits falls back to the portal midpoints.
/// Before the zero-room retry (D-2) and the obstacle vertices near a leg (D-3), 11 of 1,729
/// contour routes and 14 of 1,722 square routes did, all of them zero-room pinches.
#[test]
fn contours_add_no_funnel_fallbacks() {
    let (contour_routed, contour_fallbacks, contour_exact) = fallback_counts(150, false);
    let (square_routed, square_fallbacks, square_exact) = fallback_counts(150, true);
    eprintln!(
        "contour: {contour_fallbacks} of {contour_routed} ({contour_exact} exact fits); \
         square: {square_fallbacks} of {square_routed} ({square_exact} exact fits)"
    );
    assert!(contour_routed > 1_000 && square_routed > 1_000);
    assert_eq!((contour_fallbacks, square_fallbacks), (0, 0));
}

// ---- Plan `2026-11-20-resource-footprints` WP1: outline shapes. ----

/// The 5.0.14 geyser outline (void Footprint:18-19, plan §2.2 rule 3) on a 3×3 footprint.
fn geyser_footprint() -> sim_map::StructureFootprint {
    let outline = sim_types::QuarterOutline::new(&[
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
    .expect("invariant: sixteen vertices fit");
    sim_map::StructureFootprint {
        width: 3,
        height: 3,
        shape: sim_types::FootprintShape::Outline(outline),
    }
}

/// A structure with the non-convex 16-gon cuts the mesh: the build never errors, triangles are
/// labelled by containment, and every constraint lies on a cell line or an outline, beside box
/// structures, flush against one and on its own.
#[test]
fn an_outline_shape_cuts_the_mesh() {
    let mut map = arena::default_arena();
    let mut cells = vec![(12, 12), (15, 12), (12, 15), (20, 20)];
    cells.retain(|&cell| {
        map.place_structure(
            EntityId(40_000 + cell.0 * 64 + cell.1),
            cell,
            geyser_footprint(),
        )
        .is_ok()
    });
    assert_eq!(cells.len(), 4, "every geyser cell is open ground");
    map.place_structure(EntityId(41_000), (18, 12), footprint(1, false))
        .expect("invariant: open ground east of the second geyser");
    let mesh = mesh_of(&map);
    check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_runs(&mesh).unwrap_or_else(|e| panic!("{e}"));
    check_contour_labels(&map, &mesh).unwrap_or_else(|e| panic!("{e}"));
    check_run_geometry(&map, &mesh).unwrap_or_else(|e| panic!("{e}"));
    // The middle of a recessed side is open ground, and the centre is the structure's.
    // Points in sixteenths of a cell.
    let label_at = |x: i64, y: i64| {
        let point = SimVec2::new(SimScalar::from_raw(x << 28), SimScalar::from_raw(y << 28));
        mesh.label(mesh.locate(point).expect("invariant: on the map"))
            .kind
    };
    let id = EntityId(40_000 + 20 * 64 + 20);
    // Centre (21.5, 21.5); the south recess at y = 20.5; the south-west lobe's diagonal on
    // x + y = 41.
    assert_eq!(label_at(344, 344), TriangleKind::Structure(id));
    assert_eq!(
        label_at(344, 326),
        TriangleKind::Open,
        "below the south recess"
    );
    assert_eq!(label_at(344, 330), TriangleKind::Structure(id), "above it");
    assert_eq!(label_at(326, 326), TriangleKind::Open, "outside the lobe");
    assert_eq!(
        label_at(330, 330),
        TriangleKind::Structure(id),
        "in the lobe"
    );
}

/// The digest of the showcase mesh with 24 seeded contour (chamfered box) structures, computed
/// by this same test on `e58f1af1`, the tree before plan `2026-11-20-resource-footprints` WP1
/// placed every shape as a general outline.
///
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` WP2 (B-251) (before, `0x5e8c_93b7_2c28_94f5`): the showcase's diagonal
/// cuts wall their feet and block their outer triangles, and placement refuses a footprint on a
/// cut cell.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (B-250) (before,
/// `0xdc60_01ee_8e08_2bd7`): every convex plateau corner, the map's four corners included, carries its
/// bevel's toe as two diagonal `Wall` edges between the edge midpoints beside it and labels the
/// triangle beyond it `Blocked`; the toe ends are inserted after every other vertex.
const CONTOUR_STRUCTURES_MESH_DIGEST: u64 = 0xa302_f5da_3afb_b521;

/// Guard of WP1 (§7 rule 1): box shapes cut exactly the mesh they cut before the general
/// outline, as `SHOWCASE_MESH_DIGEST`, `SQUARE_STRUCTURES_MESH_DIGEST` and the contour corpus
/// pins (`CONTOUR_PATH_GOLDEN`, `contour_route_checksum`) also hold.
#[test]
fn box_shapes_cut_the_mesh_as_before() {
    let mut map = showcase_map();
    assert_eq!(place_seeded(&mut map, 0x0b0c5, 24, false), 24);
    let mesh = mesh_of(&map);
    check_mesh_laws(&mesh).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        mesh.digest(),
        CONTOUR_STRUCTURES_MESH_DIGEST,
        "digest {:#x}",
        mesh.digest()
    );
}

// ---------------------------------------------------------------------------------------------
// Partial-knowledge navigation (plan `2026-12-14-partial-knowledge-navigation` WP1, P-12).
// ---------------------------------------------------------------------------------------------

/// B-286's request on its map (`support/retry_map.rs`), with the corner structure when `corner`,
/// and a pathfinder built for that map.
fn retry_request(corner: bool) -> (GameMap, Vec<bool>, sim_map::Pathfinder) {
    let (map, known) =
        retry_map::map(corner).expect("invariant: the property's map is built as dumped");
    let pathfinder = sim_map::Pathfinder::new(&map);
    (map, known, pathfinder)
}

/// The request of [`retry_map`] under the knowledge mask `known`.
fn retry_query(known: &[bool]) -> sim_map::PathRequestWithVision<'_> {
    sim_map::PathRequestWithVision {
        start: retry_map::raw(retry_map::START),
        goal: retry_map::raw(retry_map::GOAL),
        radius: SimScalar::from_raw(retry_map::RADIUS),
        vision: None,
        block_unexplored_ramps: false,
        known_structures: Some(known),
        class: sim_map::TerrainClass::GROUND,
    }
}

/// B-286's request on its ported map (`support/retry_map.rs`, plan
/// `2026-12-14-partial-knowledge-navigation` WP1), bare and with the corner structure: the map is
/// the route-check property's, so the request starts wedged (the disc does not fit at the start),
/// its goal holds the disc, and the mesh search returns a route from the one to the other. Whether
/// that route is the retry's portal-midpoint fallback is B-286 itself, still open: the plan's
/// P-4, which asserted no fallback, was withdrawn with its D-4 (Amendment 4), and the map stays
/// for that bug's next fix.
#[test]
fn b286s_request_starts_wedged_and_is_routed() {
    for corner in [false, true] {
        let (map, known, mut pathfinder) = retry_request(corner);
        let request = retry_query(&known);
        assert!(
            !pathfinder.segment_is_passable(&map, &request, request.start, request.start),
            "corner {corner}: the start is wedged"
        );
        assert!(
            pathfinder.segment_is_passable(&map, &request, request.goal, request.goal),
            "corner {corner}: the goal holds the disc"
        );
        let route = pathfinder
            .find_route_mesh(&map, &request)
            .expect("invariant: the request's goal is open and a channel reaches it");
        assert!(
            route.waypoints.len() >= 2,
            "corner {corner}: a route of {} points",
            route.waypoints.len()
        );
        assert_eq!(
            route.waypoints.last(),
            Some(&request.goal),
            "corner {corner}: the route ends at the goal"
        );
    }
}

/// P-1 of plan `2026-12-16-refine-cycle-closure` (A3-1 of plan `2026-12-03-tastar-legal-retry-cap`
/// Amendment 3; B-286, B-289): B-286's request, bare and with the corner structure, starts inside
/// the circles of the wall that wedges it, so its shortest channel's refinement has no reachable
/// fixed point and cycled to its round bound, and the route fell back to the portal midpoints
/// (58 points, 63.697 on `main` `1274885e`). With cycle closure the pull ends on the cycle's
/// well-turned list with the shortest emitted route, and the route is legal on both maps: every
/// leg from the first waypoint where the disc fits passes the segment predicate under the
/// request's knowledge, and every wedged leg before it passes for the unit's centre, as the
/// search's own legality check holds it. Planning: 11 points, 32.987 on both.
#[test]
#[ignore = "B-289, WP2"]
fn a_wedged_start_beside_a_wall_pulls_its_legal_channel() {
    for corner in [false, true] {
        let (map, known, mut pathfinder) = retry_request(corner);
        let request = retry_query(&known);
        let centre_only = sim_map::PathRequestWithVision {
            radius: SimScalar::ZERO,
            ..request
        };
        assert!(
            !pathfinder.segment_is_passable(&map, &request, request.start, request.start),
            "corner {corner}: the start is wedged"
        );
        let route = pathfinder
            .find_route_mesh(&map, &request)
            .expect("invariant: the request's goal is open and a channel reaches it");
        eprintln!(
            "corner {corner}: {} points, {}",
            route.waypoints.len(),
            route.total_length.to_f32()
        );
        assert!(
            !route.fallback,
            "corner {corner}: the route fell back to {} portal midpoints ({})",
            route.waypoints.len(),
            route.total_length.to_f32()
        );
        let mut fits = false;
        for leg in route.waypoints.windows(2) {
            fits = fits || pathfinder.segment_is_passable(&map, &request, leg[0], leg[0]);
            let held = if fits { &request } else { &centre_only };
            assert!(
                pathfinder.segment_is_passable(&map, held, leg[0], leg[1]),
                "corner {corner}: the leg {:?} -> {:?} is illegal (disc fits {fits})",
                leg[0],
                leg[1]
            );
        }
        assert!(fits, "corner {corner}: the disc fits at no waypoint");
    }
}

/// P-2 of plan `2026-12-16-refine-cycle-closure` on P-1's two requests (A3-2 of plan
/// `2026-12-03-tastar-legal-retry-cap` Amendment 3): no funnel pull of any stage (TA*, its second
/// pass, the pinned, fitted and zero-room pulls, the legal-only retry) ends at the refinement's
/// round bound. On `main` `1274885e` 110 pulls of the two requests reached it, every one in a
/// cycle of period 2.
#[test]
#[ignore = "B-289, WP2"]
fn a_wedged_start_pull_converges_below_its_round_bound() {
    for corner in [false, true] {
        let (map, known, mut pathfinder) = retry_request(corner);
        let request = retry_query(&known);
        pathfinder
            .find_route_mesh(&map, &request)
            .expect("invariant: the request's goal is open and a channel reaches it");
        eprintln!(
            "corner {corner}: {} cycles closed",
            pathfinder.mesh_refine_closures()
        );
        assert_eq!(
            pathfinder.mesh_refine_bound_hits(),
            0,
            "corner {corner}: a pull of the request ended at the refinement's round bound"
        );
    }
}

/// Side, in cells, of [`lattice_map`].
const LATTICE_SIDE: u32 = 24;

/// First cell, on both axes, of [`lattice_map`]'s footprint, and its side in cells.
const LATTICE_FOOTPRINT: (u32, u32) = (4, 16);

/// P-12's map: open ground with a 16 × 16 footprint of 1 × 1 square structures. The request
/// knows only the four in its middle (cells 11 and 12 on both axes); every other one is unknown.
/// Each structure's outline is a run of mesh constraints, so the footprint is a lattice of free
/// vertices and narrow triangles that a request round the known block may thread in many equally
/// short ways: the worst case for a path-based search's work.
fn lattice_map() -> (GameMap, Vec<bool>) {
    let mut map = GameMap::new(
        LATTICE_SIDE,
        LATTICE_SIDE,
        MapCell::default_ground(CliffLevel(0)),
    )
    .expect("invariant: a positive side is a valid map size");
    let (first, side) = LATTICE_FOOTPRINT;
    let mut known = vec![false; (LATTICE_SIDE * LATTICE_SIDE) as usize];
    for y in first..first + side {
        for x in first..first + side {
            map.place_structure(
                EntityId(60_000 + y * LATTICE_SIDE + x),
                (x, y),
                sim_map::StructureFootprint::square(1, 1),
            )
            .expect("invariant: the lattice's cells are open ground and distinct");
            known[(y * LATTICE_SIDE + x) as usize] =
                (11..=12).contains(&x) && (11..=12).contains(&y);
        }
    }
    (map, known)
}

/// P-12 of plan `2026-12-14-partial-knowledge-navigation`: on [`lattice_map`], every request across
/// the footprint through its centre (from each cell row beside its west side to the mirrored row
/// beside its east side, and from the south to the north, two radii), whose straight leg the known
/// block refuses, expands at most `3 × NAV_TA_STAR_TRIANGLE_VISITS × T` nodes per TA* pass for a
/// mesh of `T` triangles, the module's work bound (`search.rs`); a route's `expansions` sums at
/// most its two passes (without and with the start and goal reach checks). The plan's ceiling,
/// which was to replace the visit cap here, was withdrawn (Amendment 4), so the bound is the cap's.
#[test]
fn the_visit_cap_bounds_a_pass() {
    let (map, known) = lattice_map();
    let mut pathfinder = sim_map::Pathfinder::new(&map);
    let triangles = pathfinder
        .navmesh()
        .expect("invariant: a 24 × 24 map has a mesh")
        .triangle_count() as u64;
    let per_pass = 3 * u64::from(sim_map::navmesh::search::NAV_TA_STAR_TRIANGLE_VISITS) * triangles;
    let (first, side) = LATTICE_FOOTPRINT;
    let (near, far) = (first - 2, first + side + 1);
    let mut searched = 0;
    let mut most = 0;
    for &radius in &[0.5, 1.0] {
        let radius = SimScalar::from_num(radius);
        for a in first..first + side {
            let mirrored = LATTICE_SIDE - 1 - a;
            for (start, goal) in [((near, a), (far, mirrored)), ((a, near), (mirrored, far))] {
                let centre = |(x, y): (u32, u32)| {
                    map.cell_to_world_center(x, y)
                        .expect("invariant: the cell is on the map")
                };
                let request = sim_map::PathRequestWithVision {
                    start: centre(start),
                    goal: centre(goal),
                    radius,
                    vision: None,
                    block_unexplored_ramps: false,
                    known_structures: Some(&known),
                    class: sim_map::TerrainClass::GROUND,
                };
                let route = pathfinder
                    .find_route_mesh(&map, &request)
                    .expect("invariant: only the middle block is known, so a route exists");
                let expansions = u64::from(route.expansions);
                most = most.max(expansions);
                assert!(
                    expansions <= 2 * per_pass,
                    "{start:?} -> {goal:?} r {}: {expansions} expansions above two passes of \
                     {per_pass}",
                    radius.to_f32()
                );
                searched += u32::from(expansions > 0);
            }
        }
    }
    eprintln!("{searched} searched requests, at most {most} expansions, {per_pass} per pass");
    assert_eq!(
        searched,
        2 * 16 * 2,
        "a request across the centre took its straight leg"
    );
}
