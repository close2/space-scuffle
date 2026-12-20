//! Property tests of the clean-room contact and clamp layers on generated crowds (plan
//! `2026-12-20-cleanroom-movement` §8.2, deferred to WP-C5b by Amendment 10, A10-10).
//!
//! # Responsibility
//! Generates crowds of [`ContactBody`] values (owners, modes, Hold Position, positions on the
//! 1/64 lattice) in a 20 × 20 world-unit box with a concave corner, runs layers 4 and 5
//! ([`contact::resolve`]) once and checks the firm rules of CR-§3.4 and CR-§3.5:
//! - **a holder never moves**, whatever pushes it;
//! - **no enemy displacement**: a unit that is not moving is never displaced by a moving enemy,
//!   including one the terrain holds (B-416); the crowd's standing units have only enemies within
//!   reach and stand clear of terrain, so any displacement could only come from an enemy. Two
//!   overlapping enemies of which neither moves separate evenly (the prototype's rule, Q0265);
//! - **terrain wins**: after the clamp no unit that is not holding penetrates terrain by more than
//!   1/64 world unit, starting from at most one fine cell inside it (a step's reach);
//! - **pair-order permutation**: the crowd handed over in any order and put back in id order
//!   (the layer's contract) resolves to the same positions. The fixed order makes this trivially
//!   true today; the test guards against a future parallel pass.
//!
//! The world-level guards (`T-F5` with every layer live, and the same scene under a rotated
//! processing order) are in `cleanroom_live_tests.rs`.
//!
//! # Invariants
//! - Generated data only; no scene seed of the movement harness is played.

use proptest::prelude::*;
use sim_core::movement::cleanroom::contact::{self, ContactBody, ContactParams};
use sim_core::movement::cleanroom::fixed::milli;
use sim_core::movement::cleanroom::memory::CleanroomMode;
use sim_core::movement::cleanroom::neighbours::NeighbourGrid;
use sim_map::fields::{FineLattice, WallDistanceField, WallMask};
use sim_types::{CollisionClass, EntityId, PlayerId, SimScalar, SimVec2};

/// Fine lattice points per side: 20 world units at 1/4 unit.
const POINTS: u32 = 81;

/// Fine points per world unit.
const FINE_PER_UNIT: i64 = 4;

/// Raw Q32.32 units per 1/64 world unit.
const SIXTY_FOURTH_RAW: i64 = 1 << 26;

/// A body's clearance (its radius, 0.375 world units) in 1/64 world units.
const CLEARANCE: i32 = 24;

/// The rules the shipped catalog authors (plan §5.2).
const PARAMS: ContactParams = ContactParams {
    moving_overlap_permille: 120,
    anchored_slide_mobility_permille: 300,
    anchored_slide_per_tick: milli(40),
};

/// The box: a wall round the border (fine points up to 0.75 world units in) and a concave L (the corner the clamp's gradient
/// is zero in) whose arms run from (10, 10) to (16, 11) and from (10, 10) to (11, 16).
fn walls() -> Result<WallDistanceField, TestCaseError> {
    let lattice = FineLattice::with_points(POINTS, POINTS)
        .map_err(|e| TestCaseError::fail(format!("{e:?}")))?;
    let mut mask = WallMask::open(lattice);
    let side = i64::from(POINTS) - 1;
    for y in 0..=side {
        for x in 0..=side {
            let border = x < FINE_PER_UNIT
                || y < FINE_PER_UNIT
                || x > side - FINE_PER_UNIT
                || y > side - FINE_PER_UNIT;
            let in_l = (40..=64).contains(&x) && (40..=44).contains(&y)
                || (40..=44).contains(&x) && (40..=64).contains(&y);
            if border || in_l {
                if let Some(index) = lattice.index(x, y) {
                    mask.set(index);
                }
            }
        }
    }
    Ok(WallDistanceField::build(&mask))
}

/// A position from 1/64 world units.
fn at(x: i64, y: i64) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_raw(x * SIXTY_FOURTH_RAW),
        SimScalar::from_raw(y * SIXTY_FOURTH_RAW),
    )
}

/// One generated body: owner, mode, hold flag, position in 1/64 units.
type Seed = (u8, u8, bool, i64, i64);

fn mode_of(code: u8) -> CleanroomMode {
    match code % 4 {
        0 => CleanroomMode::Idle,
        1 => CleanroomMode::Move,
        2 => CleanroomMode::Attack,
        _ => CleanroomMode::Wait,
    }
}

fn body(id: u32, (owner, mode, hold, x, y): Seed) -> ContactBody {
    let mode = mode_of(mode);
    let position = at(x, y);
    ContactBody {
        id: EntityId(id),
        owner: PlayerId(owner % 2),
        class: CollisionClass::GROUND,
        position,
        previous: position,
        radius: milli(375),
        clearance: CLEARANCE,
        push_priority: 10,
        hold,
        mode,
        moving: mode == CleanroomMode::Move,
        no_detour: false,
        anchor: (mode == CleanroomMode::Attack).then(|| at(x + 64, y)),
        wall_hit: false,
    }
}

fn resolve(bodies: &mut [ContactBody], walls: &WallDistanceField) -> Result<(), TestCaseError> {
    contact::resolve(
        bodies,
        &mut NeighbourGrid::default(),
        walls,
        PARAMS,
        &mut Vec::new(),
    )
    .map_err(|e| TestCaseError::fail(format!("{e:?}")))
}

/// A crowd anywhere in the box (positions from 1 to 19 world units).
fn crowd() -> impl Strategy<Value = Vec<Seed>> {
    prop::collection::vec(
        (
            0_u8..2,
            0_u8..4,
            prop::bool::weighted(0.2),
            64_i64..1216,
            64_i64..1216,
        ),
        1..28,
    )
}

/// Bodies in id order (ids 1, 2, …), dropping any that starts more than one fine cell (16/64)
/// inside terrain: steering never moves a unit further than a step into a wall.
fn bodies(seeds: &[Seed], walls: &WallDistanceField) -> Vec<ContactBody> {
    seeds
        .iter()
        .zip(1_u32..)
        .map(|(seed, id)| body(id, *seed))
        .filter(|b| walls.sample(b.position) >= CLEARANCE - 16)
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_holder_never_moves(seeds in crowd()) {
        let walls = walls()?;
        let mut crowd = bodies(&seeds, &walls);
        let before = crowd.clone();
        resolve(&mut crowd, &walls)?;
        for (a, b) in before.iter().zip(&crowd) {
            if a.hold {
                prop_assert_eq!(a.position, b.position, "holder {:?} moved", a.id);
            }
        }
    }

    #[test]
    fn after_the_clamp_no_unit_penetrates_terrain_by_more_than_a_sixty_fourth(seeds in crowd()) {
        let walls = walls()?;
        let mut crowd = bodies(&seeds, &walls);
        resolve(&mut crowd, &walls)?;
        for b in crowd.iter().filter(|b| !b.hold) {
            let have = walls.sample(b.position);
            prop_assert!(
                have >= CLEARANCE - 1,
                "{:?} at {:?}: wall distance {have}/64 below its clearance {CLEARANCE}/64",
                b.id,
                b.position
            );
        }
    }

    #[test]
    fn a_standing_unit_is_never_displaced_by_an_enemy(
        standing in prop::collection::vec((0_u8..4, 0_i64..6, 0_i64..6), 1..12),
        movers in prop::collection::vec((0_u8..4, 64_i64..640, 64_i64..640), 1..20),
    ) {
        // Player 0 stands (idle or waiting, never Hold) on a lattice 1.0 apart in the open
        // south-west quarter, so no two of its units touch and none touches terrain; player 1
        // moves through and round it, some held against the border wall (B-416). Two
        // overlapping enemies of which neither moves separate evenly (Q0265), so every player 1
        // unit here moves.
        let walls = walls()?;
        let mut crowd = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (mode, i, j) in standing {
            if seen.insert((i, j)) {
                let code = if mode % 2 == 0 { 0 } else { 3 };
                crowd.push((0_u8, code, false, 128 + 64 * i, 128 + 64 * j));
            }
        }
        let standing_count = crowd.len();
        crowd.extend(movers.into_iter().map(|(_, x, y)| (1_u8, 1, false, x, y)));
        let mut bodies: Vec<ContactBody> =
            crowd.iter().zip(1_u32..).map(|(seed, id)| body(id, *seed)).collect();
        let before = bodies.clone();
        resolve(&mut bodies, &walls)?;
        for (a, b) in before.iter().zip(&bodies).take(standing_count) {
            prop_assert_eq!(a.position, b.position, "standing {:?} displaced", a.id);
        }
    }

    #[test]
    fn any_hand_over_order_resolves_to_the_same_positions(
        seeds in crowd(),
        keys in prop::collection::vec(any::<u32>(), 28),
    ) {
        let walls = walls()?;
        let mut reference = bodies(&seeds, &walls);
        let mut shuffled = reference.clone();
        // A permutation: sort by generated keys, then hand back in id order as the contract asks.
        let mut keyed: Vec<(u32, ContactBody)> =
            shuffled.drain(..).zip(keys.iter().cycle()).map(|(b, k)| (*k, b)).collect();
        keyed.sort_by_key(|(k, b)| (*k, b.id));
        let mut permuted: Vec<ContactBody> = keyed.into_iter().map(|(_, b)| b).collect();
        permuted.sort_by_key(|b| b.id);
        resolve(&mut reference, &walls)?;
        resolve(&mut permuted, &walls)?;
        prop_assert_eq!(reference, permuted);
    }
}

/// B-416: a moving enemy the terrain holds against a standing unit made the standing unit give
/// way in the pinned pass (prototype `pairPass(1, true)` gives way regardless of owner). The
/// standing unit is now never displaced, and the pair waits.
#[test]
fn a_wall_held_enemy_does_not_shove_a_standing_unit() -> Result<(), TestCaseError> {
    let walls = walls()?;
    // The border wall's last points are at 0.75; the mover's clearance holds it at 1.125. It
    // stands 0.64 from the standing unit (radius sum 0.75), so the passes push it into the wall
    // and the clamp pushes it back.
    let mut crowd = vec![
        body(1, (0, 0, false, 113, 160)),
        body(2, (1, 1, false, 72, 160)),
    ];
    let before = crowd[0].position;
    resolve(&mut crowd, &walls)?;
    prop_assert_eq!(
        crowd[0].position,
        before,
        "standing unit displaced: {:?}",
        crowd
    );
    Ok(())
}
