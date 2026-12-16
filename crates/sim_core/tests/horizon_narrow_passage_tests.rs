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
//! Plan Amendment 43 (§47), rule `D-H20`, trial Z′, adds two scenes here (§47.8):
//! - test 11, `corridor` 788's corner pocket (§47.1) played as a world: a corridor 4 wide (faces
//!   `y = 6` and `y = 10`), an enemy pillar of radius 2 at (54, 8), three friends of radius 3/8
//!   holding by it, and a walker ordered to the north pocket's room point past the friend that
//!   holds 1.203 from the north face;
//! - test 12, an open field (no blocked cell): a walker beside a friend that holds 1.5 from the
//!   map's outer edge, which is not a passage (§47.2), so its walk is HB's.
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
use sim_types::{
    EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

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

/// One raw Q32.32 world unit.
const ONE_RAW: i64 = 1 << 32;

/// A world point of thousandths, raw Q32.32 (exact for the scenes' coordinates to the raw unit).
fn milli(x: i64, y: i64) -> SimVec2 {
    let raw = |v: i64| {
        SimScalar::from_raw(
            i64::try_from(i128::from(v) * i128::from(ONE_RAW) / 1_000)
                .expect("invariant: the scenes' coordinates fit"),
        )
    };
    SimVec2::new(raw(x), raw(y))
}

/// The lattice point (sixty-fourths) nearest `at`.
fn lattice_of(at: SimVec2) -> (i64, i64) {
    let per = ONE_RAW / LATTICE;
    ((at.x.raw() + per / 2) / per, (at.y.raw() + per / 2) / per)
}

/// A unit of radius `radius` sixty-fourths and speed `speed` (a catalog decimal), unarmed, push
/// priority 10.
const fn body_at_speed(radius: i64, speed: &'static str) -> ScratchArchetype {
    ScratchArchetype {
        radius,
        speed,
        range: None,
        priority: 10,
    }
}

/// A hand-built scene for tests 11 and 12: `units` are (archetype, owner, exact place, role);
/// each spawns at the lattice point nearest its place and is placed there exactly before the
/// first tick ([`World::new`]).
struct HandScene {
    scenario: Scenario,
    places: Vec<SimVec2>,
}

/// The world of a [`HandScene`] played tick by tick, its units at their exact places.
struct World<'a> {
    play: ScenePlay<'a>,
}

impl<'a> World<'a> {
    /// The scene under `Horizon`, every unit placed exactly.
    fn new(scene: &'a HandScene) -> Self {
        let options =
            RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules");
        let mut play =
            ScenePlay::new(&scene.scenario, &options).expect("invariant: the scene builds");
        for (id, &place) in play.ids.clone().iter().zip(&scene.places) {
            play.world
                .entities
                .get_mut(id)
                .expect("invariant: every unit was spawned")
                .teleport_to(place);
        }
        Self { play }
    }

    /// Plays one tick with the scene's own commands (its opening on the first tick).
    fn step(&mut self) {
        self.play.step();
        assert_eq!(
            self.play.world.diagnostics(),
            [],
            "tick {}",
            self.play.world.current_tick
        );
    }

    /// Plays one tick on which `unit` of player 0 is ordered to move to `goal`.
    fn step_with_move(&mut self, unit: EntityId, goal: SimVec2) {
        let world = &mut self.play.world;
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: vec![PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![unit],
                order: UnitOrder::Move { target: goal },
                queue: false,
            }],
            state_checksum: None,
        });
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
    }

    /// The position of `unit`.
    fn at(&self, unit: EntityId) -> SimVec2 {
        self.play.world.entities[&unit].position
    }

    /// Whether `unit` has no order left.
    fn idle(&self, unit: EntityId) -> bool {
        self.play.world.entities[&unit].order_queue.is_empty()
    }
}

/// A scenario of `size` cells with `blocked` cells, whose spawns are `units` (archetype, owner,
/// exact place, role) at the lattice points nearest their places.
fn hand_scene(
    size: (u32, u32),
    blocked: Vec<(u32, u32)>,
    archetypes: Vec<ScratchArchetype>,
    units: &[(usize, u8, SimVec2, Role)],
) -> HandScene {
    let spawns = units
        .iter()
        .map(|&(archetype, owner, place, role)| Spawn {
            archetype,
            owner,
            at: lattice_of(place),
            role,
        })
        .collect();
    HandScene {
        scenario: Scenario {
            family: Family::Corridor,
            seed: 0,
            relabel: false,
            params: "hand-built: trial Z′ (plan §47.8)".to_owned(),
            map: MapSpec {
                size,
                blocked,
                geysers: Vec::new(),
            },
            archetypes,
            spawns,
            ticks: 0,
            expected: 1,
            answer: Answer::Moves,
            script: Vec::new(),
            known: None,
        },
        places: units.iter().map(|&(_, _, place, _)| place).collect(),
    }
}

/// The corner pocket's walker speed, world units per tick (`corridor` 788's `v`).
const POCKET_SPEED: f64 = 0.1875;

/// The north pocket's room point of `corridor` 788 (§47.1), thousandths.
const POCKET_GOAL: (i64, i64) = (51_896, 9_536);

/// The walker's start in test 11, thousandths.
const POCKET_START: (i64, i64) = (49_300, 9_081);

/// The corner-pocket scene of §47.8 test 11 (§47.1's `corridor` 788): a 64 × 16 map whose rows
/// 6 to 9 are open (faces `y = 6` and `y = 10`); the enemy pillar, radius 2, at (54, 8); friends
/// of radius 3/8 holding at (51.520, 8.797), (51.438, 8.028) and (51.521, 7.198); the walker,
/// radius 3/8 and speed [`POCKET_SPEED`], standing at [`POCKET_START`] until it is ordered.
/// Spawn order: pillar, the three friends, the walker.
fn pocket_scene() -> HandScene {
    let blocked = (0..16_u32)
        .filter(|y| !(6..10).contains(y))
        .flat_map(|y| (0..64_u32).map(move |x| (x, y)))
        .collect();
    let mut units = vec![(1, 1, milli(54_000, 8_000), Role::Pillar)];
    for (x, y) in [(51_520, 8_797), (51_438, 8_028), (51_521, 7_198)] {
        units.push((0, 0, milli(x, y), Role::Hold));
    }
    units.push((0, 0, milli(POCKET_START.0, POCKET_START.1), Role::Stand));
    hand_scene(
        (64, 16),
        blocked,
        vec![body_at_speed(24, "0.1875"), body_at_speed(128, "0.0")],
        &units,
    )
}

/// §47.8 test 11 (`D-H20`; red before it): the walker of [`pocket_scene`], ordered on the second
/// tick (after the friends' Hold Position) to move to the pocket's room point, arrives (no order
/// left, within its radius of the point) within its straight walking time plus
/// `STALL_ABANDON_TICKS` ticks of the order, gives up no order, never comes nearer a friend than the radius sum less
/// one raw unit, and no friend and not the pillar moves.
#[test]
fn a_walker_enters_a_corner_pocket_past_a_friend_that_holds_by_a_wall() {
    let scene = pocket_scene();
    let mut world = World::new(&scene);
    let ids = world.play.ids.clone();
    let walker = ids[4];
    let goal = milli(POCKET_GOAL.0, POCKET_GOAL.1);
    let start = milli(POCKET_START.0, POCKET_START.1);
    let straight = f64::from(start.x.to_f32() - goal.x.to_f32())
        .hypot(f64::from(start.y.to_f32() - goal.y.to_f32()));
    let limit = (straight / POCKET_SPEED).ceil() as u32 + STALL_ABANDON_TICKS;
    let sum = i128::from(2 * 24 * (ONE_RAW / LATTICE)) - RAW_ONE;
    world.step();
    let (mut arrived, mut gave_up, mut nearest_sq, mut moved) = (None, None, i128::MAX, Vec::new());
    for tick in 1..=limit {
        if tick == 1 {
            world.step_with_move(walker, goal);
        } else {
            world.step();
        }
        let w = world.at(walker);
        for (k, &id) in ids[..4].iter().enumerate() {
            let at = world.at(id);
            if at != scene.places[k] && !moved.contains(&id) {
                moved.push(id);
            }
            if k > 0 {
                let (dx, dy) = (
                    i128::from(w.x.raw()) - i128::from(at.x.raw()),
                    i128::from(w.y.raw()) - i128::from(at.y.raw()),
                );
                nearest_sq = nearest_sq.min(dx * dx + dy * dy);
            }
        }
        if world.idle(walker) && arrived.is_none() && gave_up.is_none() {
            let off = f64::from(w.x.to_f32() - goal.x.to_f32())
                .hypot(f64::from(w.y.to_f32() - goal.y.to_f32()));
            if off <= 0.375 {
                arrived = Some(tick);
            } else {
                gave_up = Some(tick);
            }
        }
    }
    let last = world.at(walker);
    eprintln!(
        "corner pocket: arrived {arrived:?} (limit {limit}), gave up {gave_up:?}, nearest {:.6} \
         (sum 0.75), moved {moved:?}, last ({:.4}, {:.4})",
        (nearest_sq as f64).sqrt() / 4_294_967_296.0,
        last.x.to_f32(),
        last.y.to_f32()
    );
    assert!(arrived.is_some(), "the walker arrives");
    assert_eq!(gave_up, None, "no order is given up");
    assert!(nearest_sq >= sum * sum, "the radius sum from every friend");
    assert!(moved.is_empty(), "no holding friend and no enemy moves");
}

/// The ticks test 12 plays after the friend's Hold Position.
const EDGE_TICKS: u32 = 200;

/// HB's positions in test 12 (`origin/main` `52ed5f2a`, the base of trial Z′): FNV-1a over every
/// unit's raw position at the end of each of the [`EDGE_TICKS`] ticks from the order, in spawn
/// order.
const EDGE_TRACK_HB: u64 = 16_548_471_177_545_124_225;

/// The open-field scene of §47.8 test 12 (`enemy-press`'s shape: no blocked cell): a 32 × 12
/// map; a friend of radius 1/2 holding at (16, 10.5), its centre 1.5 from the map's north edge
/// `y = 12` (the fit 0.5 + 0.5 + 0.5, so a passage there would be single-file); an enemy of
/// radius 1/2 standing at (13, 10.3); the walker, radius 1/2 and speed 0.1, at (13, 11.5)
/// against the edge between the enemy and the edge, ordered on the second tick to (20, 11.5)
/// beyond the friend along the edge. Spawn order: friend, enemy, walker.
fn edge_scene() -> HandScene {
    hand_scene(
        (32, 12),
        Vec::new(),
        vec![body(32)],
        &[
            (0, 0, milli(16_000, 10_500), Role::Hold),
            (0, 1, milli(13_000, 10_300), Role::Stand),
            (0, 0, milli(13_000, 11_500), Role::Stand),
        ],
    )
}

/// §47.8 test 12 (guard): in [`edge_scene`] the map's outer edge is not passage terrain (§47.2),
/// so the walk is HB's, every unit's position tick for tick.
#[test]
fn an_open_field_walk_beside_the_map_edge_is_unchanged() {
    let scene = edge_scene();
    let mut world = World::new(&scene);
    let ids = world.play.ids.clone();
    let mut track = Vec::new();
    world.step();
    for tick in 1..=EDGE_TICKS {
        if tick == 1 {
            world.step_with_move(ids[2], milli(20_000, 11_500));
        } else {
            world.step();
        }
        track.extend(ids.iter().map(|&id| {
            let at = world.at(id);
            (at.x.raw(), at.y.raw())
        }));
    }
    let last = world.at(ids[2]);
    eprintln!(
        "open field: track {} walker last ({:.4}, {:.4})",
        fnv(&track),
        last.x.to_f32(),
        last.y.to_f32()
    );
    assert_eq!(fnv(&track), EDGE_TRACK_HB, "the walk equals HB's");
}
