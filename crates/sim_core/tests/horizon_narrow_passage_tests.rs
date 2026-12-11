//! # Integration Test: a Walker Passes a Friend That Holds by a Wall, Without Touching It (B-359)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 41 (§45), rule `D-H19`, trial
//! Z: under `Horizon`, the polar step has no bearing into a single-file passage the walker does
//! not already stand in (§45.1): the passage between a standing body and terrain admits the
//! walker's disc (the 5.0.14 fit, `Radius` against the unit and `InnerRadius` against the grid)
//! but no straight ray from outside it reaches the lane its centre must follow. `D-H19` walks the
//! walker along the passage's middle circle round the body. §45.8 tests 5, 6 and 7 live here,
//! because they play whole scenes through the harness's scene player; tests 1 to 4 are unit tests
//! of `movement/horizon.rs`.
//!
//! The scene, written out by hand rather than generated (scenes chosen by properties, C5):
//! - a corridor along a 64 × 16 map whose south face is the line `y = 6` and whose north face is
//!   the line `y = 9` (radii 1/2) or `y = 8` (radii 3/8);
//! - a friend that holds position (Hold Position never moves, owner 2026-11-29) at x = 30, its
//!   centre `f + ε` from the south face, where `f = r_friend + r_walker + terrain radius` is the
//!   fit, so the south passage is single-file with slack `ε`; the north face lies nearer the
//!   friend's centre than `f`, so the north passage is shut;
//! - a walker of the friend's side, two diameters behind the friend on its line, told to move to
//!   the point two diameters beyond it on the same line.
//!
//! A `StarCraft` II 5.0.14 unit walks round the friend into the gap and through it (§45.6).
//!
//! # Invariants
//! - The scratch archetypes are written here (C5); no shipped archetype is named.
//! - Positions are converted to `f64` for reporting only; the bars compare raw Q32.32 values.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::corpus::{
    Answer, MapSpec, Role, Scenario, ScratchArchetype, Spawn, LATTICE,
};
use sim_fixtures::harness::{Family, RunOptions, ScenePlay};
use sim_types::{EntityId, SimScalar, SimVec2};

/// The pursuit's stall abandon, ticks: `movement::tuning::STALL_ABANDON_TICKS` (10 seconds at 25
/// ticks per second). The walker must arrive within its straight walking time plus this.
const STALL_ABANDON_TICKS: u32 = 250;

/// The walker's top speed, world units per tick.
const SPEED: f64 = 0.1;

/// The friend's centre x, world units.
const FRIEND_X: i64 = 30;

/// The corridor's south face, world units: cells with `y < 6` are cliffs.
const SOUTH_FACE: u32 = 6;

/// One raw Q32.32 unit.
const RAW_ONE: i128 = 1;

/// The slacks `ε` of §45.8 test 5, thousandths of a world unit: the passage is wider than the fit
/// by 0.02, by 0.044 (`deep-queue` 601's slack, §44.1) and by 0.089 (`corridor` 788's, §45.1).
const SLACKS: [i64; 3] = [20, 44, 89];

/// The two radius pairs of §45.8 test 5 (friend, walker), sixty-fourths: (0.5, 0.5) and
/// (0.375, 0.375).
const RADII: [i64; 2] = [32, 24];

/// A unit of radius `radius` sixty-fourths and speed [`SPEED`], unarmed, push priority 10.
const fn body(radius: i64) -> ScratchArchetype {
    ScratchArchetype {
        radius,
        speed: "0.1",
        range: None,
        priority: 10,
    }
}

/// One case of the scene: the radius of both units (sixty-fourths) and the slack (thousandths;
/// negative for a shut passage).
#[derive(Clone, Copy, Debug)]
struct Case {
    radius: i64,
    slack: i64,
}

impl Case {
    /// The radius, world units.
    fn r(self) -> f64 {
        self.radius as f64 / LATTICE as f64
    }

    /// The friend's centre, raw Q32.32: `f + ε` north of the south face, with `f = 3 r` (two
    /// radii and the walker's terrain radius, which equals its radius here).
    fn friend_raw(self) -> (i64, i64) {
        let one = 1_i64 << 32;
        let f_raw = 3 * self.radius * (one / LATTICE);
        let slack_raw = i64::try_from(i128::from(self.slack) * i128::from(one) / 1_000)
            .expect("invariant: a slack of thousandths fits");
        (
            FRIEND_X * one,
            i64::from(SOUTH_FACE) * one + f_raw + slack_raw,
        )
    }

    /// The north face: the first whole cell boundary above the friend whose distance from the
    /// friend's centre is below the fit `3 r`, so the north passage is shut.
    fn north_face(self) -> u32 {
        let (_, y) = self.friend_raw();
        let centre = y as f64 / 4_294_967_296.0;
        let face = (centre + 3.0 * self.r()).floor();
        assert!(
            face - centre < 3.0 * self.r() && face - centre > self.r(),
            "premise: {self:?}"
        );
        face as u32
    }

    /// The lattice point nearest the friend's centre, sixty-fourths.
    fn friend_lattice(self) -> (i64, i64) {
        let (x, y) = self.friend_raw();
        let per = (1_i64 << 32) / LATTICE;
        (x / per, (y + per / 2) / per)
    }

    /// The walker's spawn and goal, sixty-fourths: two walker diameters clear of the friend's
    /// disc behind it and beyond it, on the friend's line (nearest lattice row).
    fn walker_ends(self) -> ((i64, i64), (i64, i64)) {
        let (fx, fy) = self.friend_lattice();
        let off = 2 * self.radius + 4 * self.radius;
        ((fx - off, fy), (fx + off, fy))
    }
}

/// The scenario of `case` (see the module documentation).
fn scene(case: Case) -> Scenario {
    let north = case.north_face();
    let blocked = (0..16_u32)
        .filter(|y| !(SOUTH_FACE..north).contains(y))
        .flat_map(|y| (0..64_u32).map(move |x| (x, y)))
        .collect();
    let (from, goal) = case.walker_ends();
    Scenario {
        family: Family::Corridor,
        seed: 0,
        relabel: false,
        params: format!("hand-built: narrow passage {case:?}"),
        map: MapSpec {
            size: (64, 16),
            blocked,
            geysers: Vec::new(),
        },
        archetypes: vec![body(case.radius)],
        spawns: vec![
            Spawn {
                archetype: 0,
                owner: 0,
                at: case.friend_lattice(),
                role: Role::Hold,
            },
            Spawn {
                archetype: 0,
                owner: 0,
                at: from,
                role: Role::OwnMove { goal },
            },
        ],
        ticks: 0,
        expected: 1,
        answer: Answer::Moves,
        script: Vec::new(),
        known: None,
    }
}

fn xy(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

/// What one play of a case showed.
struct Walk {
    /// The first tick (1-based) at whose end the walker had no order and stood within its radius
    /// of the goal.
    arrived_at: Option<u32>,
    /// The first tick at whose end the walker had no order away from its goal (an order given
    /// up).
    gave_up_at: Option<u32>,
    /// The least squared distance between the two centres over the play, raw Q32.32 squared.
    nearest_sq: i128,
    /// The first tick at whose end the friend stood elsewhere than its place.
    friend_moved_at: Option<u32>,
    /// The walker's raw position at the end of every tick.
    track: Vec<(i64, i64)>,
    /// The world's checksum after the last tick.
    checksum: u64,
}

/// The ticks a case is given: the walker's straight walking time plus
/// [`STALL_ABANDON_TICKS`].
fn limit(case: Case) -> u32 {
    let (from, goal) = case.walker_ends();
    let straight = (goal.0 - from.0) as f64 / LATTICE as f64;
    (straight / SPEED).ceil() as u32 + STALL_ABANDON_TICKS
}

/// Plays `case` under `Horizon` with the processing order rotated by `rotation`, for `ticks`.
fn play(case: Case, rotation: u32, ticks: u32) -> Walk {
    let scenario = scene(case);
    let options = RunOptions {
        order_rotation: rotation,
        ..RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules")
    };
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let (friend, walker): (EntityId, EntityId) = (play.ids[0], play.ids[1]);
    let (fx, fy) = case.friend_raw();
    let place = SimVec2::new(SimScalar::from_raw(fx), SimScalar::from_raw(fy));
    play.world
        .entities
        .get_mut(&friend)
        .expect("invariant: the friend was spawned")
        .teleport_to(place);
    let goal = {
        let (_, (gx, gy)) = case.walker_ends();
        (gx as f64 / LATTICE as f64, gy as f64 / LATTICE as f64)
    };
    let mut walk = Walk {
        arrived_at: None,
        gave_up_at: None,
        nearest_sq: i128::MAX,
        friend_moved_at: None,
        track: Vec::new(),
        checksum: 0,
    };
    for tick in 1..=ticks {
        play.step();
        let world = &play.world;
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        let (f, w) = (&world.entities[&friend], &world.entities[&walker]);
        if f.position != place && walk.friend_moved_at.is_none() {
            walk.friend_moved_at = Some(tick);
        }
        let (dx, dy) = (
            i128::from(w.position.x.raw()) - i128::from(f.position.x.raw()),
            i128::from(w.position.y.raw()) - i128::from(f.position.y.raw()),
        );
        walk.nearest_sq = walk.nearest_sq.min(dx * dx + dy * dy);
        walk.track.push((w.position.x.raw(), w.position.y.raw()));
        let at = xy(w.position);
        let near_goal = (at.0 - goal.0).hypot(at.1 - goal.1) <= case.r();
        if w.order_queue.is_empty() {
            if near_goal && walk.arrived_at.is_none() && walk.gave_up_at.is_none() {
                walk.arrived_at = Some(tick);
            } else if !near_goal && walk.gave_up_at.is_none() && walk.arrived_at.is_none() {
                walk.gave_up_at = Some(tick);
            }
        }
    }
    walk.checksum = play.world.compute_checksum();
    walk
}

/// The radius sum of `case` less one raw unit, squared (raw Q32.32 squared).
fn floor_sq(case: Case) -> i128 {
    let sum = i128::from(2 * case.radius * ((1_i64 << 32) / LATTICE)) - RAW_ONE;
    sum * sum
}

/// §45.8 test 5: in every case (radii 1/2 and 3/8, slack 0.02, 0.044, 0.089) the walker arrives
/// within its straight walking time plus `STALL_ABANDON_TICKS`, gives up no order, never comes
/// nearer the friend than the radius sum less one raw unit, and the friend never moves. Red
/// before `D-H19` at least for radii 1/2 and slack 0.044 (B-359).
#[test]
fn a_walker_passes_a_friend_that_holds_by_a_wall_without_touching_it() {
    let mut failures = Vec::new();
    for radius in RADII {
        for slack in SLACKS {
            let case = Case { radius, slack };
            let walk = play(case, 0, limit(case));
            let last = walk
                .track
                .last()
                .map(|&(x, y)| (x as f64 / 4_294_967_296.0, y as f64 / 4_294_967_296.0));
            let ok = walk.arrived_at.is_some()
                && walk.gave_up_at.is_none()
                && walk.nearest_sq >= floor_sq(case)
                && walk.friend_moved_at.is_none();
            eprintln!(
                "case r {} eps {}: arrived {:?} (limit {}), gave up {:?}, nearest {:.6} (sum {}), \
                 friend moved {:?}, last {last:?}: {}",
                case.r(),
                slack as f64 / 1_000.0,
                walk.arrived_at,
                limit(case),
                walk.gave_up_at,
                (walk.nearest_sq as f64).sqrt() / 4_294_967_296.0,
                2.0 * case.r(),
                walk.friend_moved_at,
                if ok { "pass" } else { "FAIL" }
            );
            if !ok {
                failures.push(case);
            }
        }
    }
    assert!(failures.is_empty(), "failing cases: {failures:?}");
}

/// HB's walker track at the shut passage of test 6 (`main` `f7b38c25`, the base of trial Z):
/// FNV-1a over the raw end-of-tick positions of [`SHUT_TICKS`] ticks, and the last position.
const SHUT_TRACK_HB: (u64, (i64, i64)) =
    (3_631_619_255_636_923_286, (125_107_980_907, 30_059_475_919));

/// The ticks test 6 plays: test 5's limit for radii 1/2.
const SHUT_TICKS: u32 = 310;

fn fnv(track: &[(i64, i64)]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &(x, y) in track {
        for byte in x.to_le_bytes().into_iter().chain(y.to_le_bytes()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// §45.8 test 6: test 5's scene with radii 1/2 and slack −0.01 (the passage is shut, under the
/// fit): the walker's positions are HB's, tick for tick, and the friend never moves.
#[test]
fn a_shut_passage_is_waited_at() {
    let case = Case {
        radius: 32,
        slack: -10,
    };
    let walk = play(case, 0, SHUT_TICKS);
    let last = *walk.track.last().expect("invariant: ticks were played");
    eprintln!("shut passage: track {} last {last:?}", fnv(&walk.track));
    assert_eq!(walk.friend_moved_at, None, "the friend never moves");
    assert_eq!(
        (fnv(&walk.track), last),
        SHUT_TRACK_HB,
        "the walk equals HB's"
    );
}

/// §45.8 test 7: test 5's case (radii 1/2, slack 0.044) played under rotated processing orders
/// (`--permute`'s offsets 1 to 7) ends with the same checksum as the plain order.
#[test]
fn the_narrow_passage_walk_does_not_depend_on_the_processing_order() {
    let case = Case {
        radius: 32,
        slack: 44,
    };
    let ticks = limit(case);
    let plain = play(case, 0, ticks).checksum;
    for rotation in 1..=7 {
        assert_eq!(
            play(case, rotation, ticks).checksum,
            plain,
            "rotation {rotation}"
        );
    }
}
