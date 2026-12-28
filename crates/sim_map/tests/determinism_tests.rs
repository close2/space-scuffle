//! Determinism and performance validation tests for sim_map.
//!
//! Validates:
//! 1. Bit-for-bit cross-platform determinism across 1,000 queries using xxHash64.
//! 2. Performance quality gates for 100 simultaneous path queries and 400 visibility updates.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::items_after_statements,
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
use radii::{LARGE_RADIUS, MEDIUM_RADIUS, SMALL_RADIUS};

use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use sim_map::{PathRequest, Pathfinder, PlayerVisionMap, VisionSource};
use sim_types::{MoverType, PlayerId, SimScalar, SimVec2};
use std::time::Instant;
use xxhash_rust::xxh64::Xxh64;

/// Feeds `hasher` the mesh's answers to `request`, by raw bits: whether a way exists
/// ([`Pathfinder::reaches`]: 0 no, 1 yes, 2 an invalid end) and the nearest reachable point (its
/// raw coordinates, or one byte for none and for an invalid start). Returns whether a way exists.
fn hash_mesh_answers(
    hasher: &mut Xxh64,
    pathfinder: &mut Pathfinder,
    map: &sim_map::GameMap,
    request: PathRequest,
) -> bool {
    let request = request.into();
    let reached = pathfinder.reaches(map, &request);
    hasher.update(&[match reached {
        Ok(false) => 0,
        Ok(true) => 1,
        Err(_) => 2,
    }]);
    match pathfinder.nearest_reachable_point(map, &request) {
        Ok(Some(point)) => {
            hasher.update(&point.x.raw().to_le_bytes());
            hasher.update(&point.y.raw().to_le_bytes());
        }
        Ok(None) => hasher.update(&[3]),
        Err(_) => hasher.update(&[4]),
    }
    reached == Ok(true)
}

#[test]
fn test_cross_platform_determinism_checksum() {
    let arena = arena::default_arena();
    let mut pathfinder = Pathfinder::new(&arena);
    let mut vision = PlayerVisionMap::new(arena.width(), arena.height());

    let mut rng = ChaCha8Rng::seed_from_u64(0x5ca1_ab1e_cafe_babe);
    let mut hasher = Xxh64::new(0);

    vision.begin_tick_update();

    for i in 0..1000 {
        let sx = rng.gen_range::<i32, _>(2..62);
        let sy = rng.gen_range::<i32, _>(2..62);
        let gx = rng.gen_range::<i32, _>(2..62);
        let gy = rng.gen_range::<i32, _>(2..62);

        let radius = match rng.gen_range::<i32, _>(0..3) {
            0 => SMALL_RADIUS,
            1 => MEDIUM_RADIUS,
            _ => LARGE_RADIUS,
        };

        let request = PathRequest {
            start: SimVec2::new(
                SimScalar::from_num(sx) + SimScalar::HALF,
                SimScalar::from_num(sy) + SimScalar::HALF,
            ),
            goal: SimVec2::new(
                SimScalar::from_num(gx) + SimScalar::HALF,
                SimScalar::from_num(gy) + SimScalar::HALF,
            ),
            radius,
        };

        hash_mesh_answers(&mut hasher, &mut pathfinder, &arena, request);

        let vx = rng.gen_range::<i32, _>(2..62);
        let vy = rng.gen_range::<i32, _>(2..62);
        let r = rng.gen_range::<i32, _>(4..14);
        let mover = if rng.gen_bool(0.25) {
            MoverType::Air
        } else {
            MoverType::Ground
        };

        let source = VisionSource {
            pos: SimVec2::new(
                SimScalar::from_num(vx) + SimScalar::HALF,
                SimScalar::from_num(vy) + SimScalar::HALF,
            ),
            mover_type: mover,
            sight_radius: SimScalar::from_num(r),
            detection_radius: if rng.gen_bool(0.1) {
                SimScalar::from_num(r)
            } else {
                SimScalar::ZERO
            },
        };

        vision.apply_vision_source(&arena, &source);

        if (i + 1) % 100 == 0 {
            vision.apply_watchtowers(&arena, PlayerId(1));
            vision.end_tick_update();

            for state in vision.states() {
                let code: u8 = match state {
                    sim_types::VisibilityState::Unexplored => 0,
                    sim_types::VisibilityState::Fogged => 1,
                    sim_types::VisibilityState::Visible => 2,
                };
                hasher.update(&[code]);
            }

            vision.begin_tick_update();
        }
    }

    let final_checksum = hasher.digest();
    eprintln!("sim_map reference checksum: 0x{:016x}", final_checksum);

    // Fixed-seed reference of the mesh answers ([`hash_mesh_answers`]) and the vision states.
    // Re-recorded when the mesh route search was removed (before, 0x0875_3f04_b63d_f2ee, which
    // hashed each route's waypoints and length): the hash now eats, per request, whether a way
    // exists and the nearest reachable point. The vision part is unchanged.
    const EXPECTED_CHECKSUM: u64 = 0x5c35_b349_ed91_1539;
    assert_eq!(
        final_checksum, EXPECTED_CHECKSUM,
        "Checksum diverged from reference"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "wall-clock timing measures the pathfinder and vision code; it never enters simulation state"
)]
fn test_performance_quality_gate() {
    let arena = arena::default_arena();
    let mut pathfinder = Pathfinder::new(&arena);
    let mut vision = PlayerVisionMap::new(arena.width(), arena.height());

    // Quality Gate 1: 100 reachability queries on the default arena
    let mut rng = ChaCha8Rng::seed_from_u64(42);
    let start_time = Instant::now();
    let mut successful_queries = 0;

    for _ in 0..100 {
        let sx = rng.gen_range::<i32, _>(2..62);
        let sy = rng.gen_range::<i32, _>(2..62);
        let gx = rng.gen_range::<i32, _>(2..62);
        let gy = rng.gen_range::<i32, _>(2..62);

        let req = PathRequest {
            start: SimVec2::new(
                SimScalar::from_num(sx) + SimScalar::HALF,
                SimScalar::from_num(sy) + SimScalar::HALF,
            ),
            goal: SimVec2::new(
                SimScalar::from_num(gx) + SimScalar::HALF,
                SimScalar::from_num(gy) + SimScalar::HALF,
            ),
            radius: MEDIUM_RADIUS,
        };

        if pathfinder.reaches(&arena, &req.into()) == Ok(true) {
            successful_queries += 1;
        }
    }
    let path_duration = start_time.elapsed();
    eprintln!(
        "100 reachability queries took {:?} ({} successful)",
        path_duration, successful_queries
    );
    let max_path_allowed = if cfg!(debug_assertions) { 250 } else { 100 };
    assert!(
        path_duration.as_millis() < max_path_allowed,
        "100 reachability queries took too long: {:?}",
        path_duration
    );

    // Quality Gate 2: 400 active units visibility update
    let vis_start = Instant::now();
    vision.begin_tick_update();
    for _ in 0..400 {
        let vx = rng.gen_range::<i32, _>(2..62);
        let vy = rng.gen_range::<i32, _>(2..62);
        let source = VisionSource {
            pos: SimVec2::new(
                SimScalar::from_num(vx) + SimScalar::HALF,
                SimScalar::from_num(vy) + SimScalar::HALF,
            ),
            mover_type: MoverType::Ground,
            sight_radius: SimScalar::from_num(10),
            detection_radius: SimScalar::ZERO,
        };
        vision.apply_vision_source(&arena, &source);
    }
    vision.end_tick_update();
    let vis_duration = vis_start.elapsed();
    eprintln!("400-unit vision update took {:?}", vis_duration);
    let max_vis_allowed = if cfg!(debug_assertions) { 250 } else { 100 };
    assert!(
        vis_duration.as_millis() < max_vis_allowed,
        "400-unit vision update took too long: {:?}",
        vis_duration
    );
}

/// Plan `2026-11-18-contour-footprints` WP3: 1,000 seeded requests on the default arena among
/// eight 5.0.14 contour structures, their mesh answers ([`hash_mesh_answers`]) hashed by raw bits
/// and replayed on every target. Every draw is a fixed-width integer range.
///
/// Until the mesh route search was removed this hashed each route's waypoints and length (last
/// value `0x3a86_838e_d98c_13e1`). The corpus found 803 routes then; the flood finds a way for
/// 802 of the same requests and for no other. The one it refuses, (17.0, 11.25) -> (2.0, 39.5)
/// at radius 0.5, starts wedged in the chamfer of the structure at (17, 11): the route search
/// let a wedged disc through every narrow triangle it overlapped, the flood only out of its own
/// (measured against the tree before the removal, request by request).
#[test]
fn contour_answer_checksum() {
    let mut map = arena::default_arena();
    let contours: [((u32, u32), u8, u16, u16); 8] = [
        ((8, 8), 5, 10, 6),
        ((14, 8), 3, 6, 2),
        ((17, 11), 3, 6, 3),
        ((20, 8), 2, 4, 2),
        ((22, 10), 2, 4, 2),
        ((40, 12), 5, 10, 6),
        ((45, 17), 3, 6, 2),
        ((12, 20), 2, 2, 1),
    ];
    for (index, (cell, size, half, chamfer)) in (0_u32..).zip(contours) {
        let footprint = sim_map::StructureFootprint {
            width: size,
            height: size,
            shape: sim_types::FootprintShape::Box {
                half_width_q: half,
                half_height_q: half,
                chamfer_q: chamfer,
            },
        };
        map.place_structure(sim_types::EntityId(500 + index), cell, footprint)
            .expect("invariant: the seeded sites are open ground");
    }
    let mut pathfinder = Pathfinder::new(&map);
    let mut rng = ChaCha8Rng::seed_from_u64(0xc047_0e5e_ed00_0001);
    let mut hasher = Xxh64::new(0);
    let mut ways = 0_u32;
    let quarter = SimScalar::from_raw(1 << 30);
    for _ in 0..1000 {
        let point = |rng: &mut ChaCha8Rng| {
            SimVec2::new(
                SimScalar::from_num(rng.gen_range::<i32, _>(2..62))
                    + quarter * rng.gen_range::<i32, _>(0..4),
                SimScalar::from_num(rng.gen_range::<i32, _>(2..62))
                    + quarter * rng.gen_range::<i32, _>(0..4),
            )
        };
        let (start, goal) = (point(&mut rng), point(&mut rng));
        let radius = SimScalar::from_raw(rng.gen_range::<i64, _>(5..17) << 28);
        let request = PathRequest {
            start,
            goal,
            radius,
        };
        ways += u32::from(hash_mesh_answers(
            &mut hasher,
            &mut pathfinder,
            &map,
            request,
        ));
    }
    let checksum = hasher.digest();
    eprintln!("contour answer checksum: 0x{checksum:016x}");
    assert_eq!(ways, 802, "requests with a way");
    const CONTOUR_ANSWER_CHECKSUM: u64 = 0xc5c5_965b_ddc2_106d;
    assert_eq!(
        checksum, CONTOUR_ANSWER_CHECKSUM,
        "contour answers diverged"
    );
}
