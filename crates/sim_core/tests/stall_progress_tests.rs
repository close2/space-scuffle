//! # Integration Test: the Stall Give-up Waits While a Unit Closes on Its Goal, and a Waiting
//! `Horizon` Attack-Mover Is Queued (rule `D-H26`, Q0204 (b), B-377)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 52 (§56), tests 17 to 19 of
//! §56.9. The stall count (`note_progress`) gives an order up after `STALL_ABANDON_TICKS` ticks
//! without a gain of `STALL_PROGRESS` below the best remaining route ever reached.
//!
//! - **B-377** (§56.2): a unit carried back from its best is given up while it walks home at
//!   full speed. Test 17 plays two scenes where this happens before `D-H26`: harness `cross`
//!   scene 63 under `Horizon` (walker #6, given up at tick 341) and harness `gap` scene 175 under
//!   `Solver` (walker #11).
//! - **A press is still a stall** (§56.3 item 3): test 18 walks one unit on a plain `Move` into a
//!   fixed wall of bodies it may not pass, and expects it given up within
//!   `STALL_ABANDON_TICKS` + `STALL_REPATH_TICKS` of its last gain.
//! - **Q0204 (b)** (§56.1): under `Horizon`, D-4's queue never fires for a walk (`intent` is
//!   `Some` there), so an attack-mover waiting behind its own firing rank is given up. Test 19
//!   stands two attack-movers behind three friends on Hold Position that fire at a dummy, then
//!   removes the dummy and releases the friends.
//!
//! # Invariants
//! - The scratch archetypes are written here (C5); no shipped archetype is named. Scenes from
//!   the harness corpus are named by family and seed, as test 14 of trial R named `cross` 63.
//! - Positions are sixty-fourths of a cell (`LATTICE`) in the scene description and world units
//!   (cells) in the world; ticks are simulation ticks (25 per second).
//! - Floats appear only to measure and print.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use sim_core::catalog::MovementPipeline;
use sim_core::movement::RouteOutcomeKind;
use sim_fixtures::harness::corpus::{
    self, Answer, MapSpec, Role, Scenario, ScratchArchetype, Spawn, LATTICE,
};
use sim_fixtures::harness::metrics::{ScenarioMeter, ScenarioRow};
use sim_fixtures::harness::{Family, RunOptions, ScenePlay};
use sim_types::{EntityId, PlayerCommand, PlayerId, SimVec2, Tick, TickBundle, UnitOrder};

/// The stall rule's give-up count (`movement::tuning::STALL_ABANDON_TICKS`, 10 s at 25 ticks
/// per second), restated here because the constant is crate-private.
const STALL_ABANDON_TICKS: u32 = 250;

/// The stall rule's repath period (`movement::tuning::STALL_REPATH_TICKS`, 1 s), restated here.
const STALL_REPATH_TICKS: u32 = 25;

/// The gain below the best remaining route that resets the count (`STALL_PROGRESS`, 0.1 world
/// units), restated here to find a walker's last gain from its positions.
const STALL_PROGRESS: f64 = 0.1;

/// The harness's push priority of its scratch archetypes (`corpus.rs`'s `PRIORITY`).
const SCRATCH_PRIORITY: u8 = 10;

/// A walker of radius half a cell and speed 0.125 world units per tick, unarmed (it acquires
/// nothing, so an attack-move stays a walk).
const WALKER: ScratchArchetype = ScratchArchetype {
    radius: LATTICE / 2,
    speed: "0.125",
    range: None,
    priority: SCRATCH_PRIORITY,
};

/// A friend of the walker's size that fires 4 world units: it holds its ground on Hold
/// Position and anchors while a target is in its band.
const RIFLE: ScratchArchetype = ScratchArchetype {
    radius: LATTICE / 2,
    speed: "0.125",
    range: Some("4.0"),
    priority: SCRATCH_PRIORITY,
};

/// An immobile, unarmed body of the walker's size: the press wall's bricks and the dummy.
const BRICK: ScratchArchetype = ScratchArchetype {
    radius: LATTICE / 2,
    speed: "0",
    range: None,
    priority: SCRATCH_PRIORITY,
};

/// `x`, `y` in cells as sixty-fourths.
fn cells(x: f64, y: f64) -> (i64, i64) {
    let lattice = LATTICE as f64;
    ((x * lattice).round() as i64, (y * lattice).round() as i64)
}

/// A map `width` cells wide whose open ground is the corridor of rows `rows.0 .. rows.1`
/// (every other row blocked): a body of the walker's size can leave it only at its ends.
fn corridor(width: u32, height: u32, rows: (u32, u32)) -> MapSpec {
    let blocked = (0..height)
        .filter(|y| !(rows.0..rows.1).contains(y))
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .collect();
    MapSpec {
        size: (width, height),
        blocked,
        geysers: Vec::new(),
    }
}

/// A hand-built scene of the `cross` family's shape (moves judged by `Answer::Moves`).
fn scene(
    map: MapSpec,
    archetypes: Vec<ScratchArchetype>,
    spawns: Vec<Spawn>,
    ticks: u32,
) -> Scenario {
    Scenario {
        family: Family::Cross,
        seed: 0,
        relabel: false,
        params: String::new(),
        map,
        archetypes,
        spawns,
        ticks,
        expected: 0,
        answer: Answer::Moves,
        script: Vec::new(),
        known: None,
    }
}

/// The `NoProgress` give-ups of one tick of `play`, as (entity, tick).
fn give_ups(play: &ScenePlay<'_>) -> Vec<(u32, u32)> {
    play.world
        .route_outcomes()
        .iter()
        .filter(|o| o.kind == RouteOutcomeKind::NoProgress)
        .map(|o| (o.entity.0, play.world.current_tick))
        .collect()
}

/// Plays harness scene `family` `seed` under `pipeline` for its bound: the give-ups (entity,
/// tick), the scene's row, and whether `unit` ends idle east of the scene's wall (if walled).
fn play_corpus(
    family: Family,
    seed: u64,
    pipeline: MovementPipeline,
    unit: u32,
) -> (Vec<(u32, u32)>, ScenarioRow, bool) {
    let scenario = corpus::generate(family, seed, false);
    let options = RunOptions::with_pipeline(pipeline).expect("invariant: the shipped rules load");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let mut meter = ScenarioMeter::new(&play.world, &scenario, &play.ids);
    let mut given_up = Vec::new();
    for _ in 0..scenario.ticks {
        play.step();
        meter.observe(&play.world);
        given_up.extend(give_ups(&play));
    }
    let entity = &play.world.entities[&EntityId(unit)];
    let past_wall = match scenario.answer {
        Answer::Wall { wall, .. } => entity.position.x.to_f32() > wall as f32 + 1.0,
        Answer::Moves | Answer::Ring => true,
    };
    let done = entity.order_queue.is_empty() && past_wall;
    (given_up, meter.finish(), done)
}

/// §56.9 test 17 (`Horizon`): no walker of harness `cross` scene 63 is given up, and every unit
/// is done by the scene's bound. Before `D-H26`, #6 was carried back from its best (13.35 at
/// tick 91) to 24.83 and given up at tick 341 while it walked home at 0.125 per tick (§56.2).
#[test]
fn a_walker_walking_home_is_not_given_up() {
    let (given_up, row, _) = play_corpus(Family::Cross, 63, MovementPipeline::Horizon, 6);
    assert!(
        !given_up.iter().any(|&(entity, _)| entity == 6),
        "#6 given up: {given_up:?}"
    );
    assert_eq!(
        (row.done, row.giveups, row.deadlocked),
        (row.units, 0, 0),
        "every unit done by the bound (give-ups {given_up:?})"
    );
}

/// §56.9 test 17 (`Solver`): walker #11 of harness `gap` scene 175, class W on HB (walking home
/// at its give-up, §10.68), is not given up and is done by the scene's bound.
#[test]
fn a_walker_walking_home_is_not_given_up_under_the_solver() {
    let (given_up, _, done) = play_corpus(Family::Gap, 175, MovementPipeline::Solver, 11);
    assert!(
        !given_up.iter().any(|&(entity, _)| entity == 11),
        "#11 given up: {given_up:?}"
    );
    assert!(done, "#11 is not done by the bound (give-ups {given_up:?})");
}

/// The last tick on which `track` (distance to the goal per tick, from tick 1) gained
/// `STALL_PROGRESS` below its best, as the stall count's reset finds it on a straight route.
fn last_gain(track: &[f64]) -> u32 {
    let mut best = f64::INFINITY;
    let mut at = 0;
    for (tick, &d) in (1_u32..).zip(track) {
        if d + STALL_PROGRESS <= best {
            best = d;
            at = tick;
        }
    }
    at
}

/// Plays test 18's press under `pipeline`: one walker on a plain `Move` along the corridor into
/// a wall of two bodies that fill it (`wall_role` for each brick, owned by `wall_owner`).
/// Returns the walker's give-up ticks and its last gain.
fn press(pipeline: MovementPipeline, wall_owner: u8, wall_role: Role) -> (Vec<u32>, u32) {
    let goal = cells(26.0, 4.0);
    let spawns = vec![
        Spawn {
            archetype: 0,
            owner: 0,
            at: cells(6.5, 4.0),
            role: Role::OwnMove { goal },
        },
        Spawn {
            archetype: 1,
            owner: wall_owner,
            at: cells(16.5, 3.5),
            role: wall_role,
        },
        Spawn {
            archetype: 1,
            owner: wall_owner,
            at: cells(16.5, 4.5),
            role: wall_role,
        },
    ];
    let brick = if wall_owner == 0 { RIFLE } else { BRICK };
    let ticks = 600;
    let scenario = scene(corridor(32, 8, (3, 5)), vec![WALKER, brick], spawns, ticks);
    let options = RunOptions::with_pipeline(pipeline).expect("invariant: the shipped rules load");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let walker = play.ids[0];
    let target = SimVec2::new(
        sim_types::SimScalar::from_num(26.0),
        sim_types::SimScalar::from_num(4.0),
    );
    let mut track = Vec::new();
    let mut given_up = Vec::new();
    for _ in 0..ticks {
        play.step();
        let at = play.world.entities[&walker].position;
        let (dx, dy) = ((at.x - target.x).to_f32(), (at.y - target.y).to_f32());
        track.push(f64::from(dx.hypot(dy)));
        given_up.extend(
            give_ups(&play)
                .into_iter()
                .filter(|&(entity, _)| entity == walker.0)
                .map(|(_, tick)| tick),
        );
    }
    let gain = last_gain(&track[..given_up.first().map_or(track.len(), |&t| t as usize)]);
    (given_up, gain)
}

/// Asserts test 18's outcome: a give-up, within the count and one repath of the last gain.
fn assert_pressed(given_up: &[u32], gain: u32, case: &str) {
    let first = *given_up.first().unwrap_or_else(|| {
        panic!("{case}: the pressed walker was never given up (last gain t{gain})")
    });
    assert!(
        first <= gain + STALL_ABANDON_TICKS + STALL_REPATH_TICKS,
        "{case}: given up at t{first}, more than {} ticks after its last gain t{gain}",
        STALL_ABANDON_TICKS + STALL_REPATH_TICKS
    );
}

/// §56.9 test 18 (`Horizon`): a walker on a plain `Move` into a fixed wall of idle enemy bodies
/// that fill its corridor is still given up (§56.3 item 3).
#[test]
fn a_press_into_idle_enemies_is_still_given_up() {
    let (given_up, gain) = press(MovementPipeline::Horizon, 1, Role::Stand);
    assert_pressed(&given_up, gain, "Horizon, idle enemies");
}

/// §56.9 test 18 (`Legacy`): a walker on a plain `Move` into Hold Position friends that fill its
/// corridor is still given up (friendly-blocking D-3, S8).
#[test]
fn a_press_into_holding_friends_is_still_given_up_under_legacy() {
    let (given_up, gain) = press(MovementPipeline::Legacy, 0, Role::Hold);
    assert_pressed(&given_up, gain, "Legacy, Hold Position friends");
}

/// Ticks test 19 waits behind the firing rank before the dummy is removed (§56.9: 400).
const WAIT_TICKS: u32 = 400;

/// Ticks test 19 then gives the attack-movers to reach their point: their walk of about 10
/// world units at 0.125 per tick, three times over.
const ARRIVE_TICKS: u32 = 240;

/// Test 19's scene: the corridor of rows 3 to 5, three friends on Hold Position across it at
/// x = 17.5 (spawns 0 to 2), the dummy at x = 20.5 (spawn 3), and the two attack-movers at
/// x = 15.5 and 14.5 (spawns 4 and 5), ordered to (24.5, 4.5).
fn rank_scene() -> Scenario {
    let point = cells(24.5, 4.5);
    let mut spawns: Vec<Spawn> = [3.5, 4.5, 5.5]
        .iter()
        .map(|&y| Spawn {
            archetype: 1,
            owner: 0,
            at: cells(17.5, y),
            role: Role::Hold,
        })
        .collect();
    spawns.push(Spawn {
        archetype: 2,
        owner: 1,
        at: cells(20.5, 4.5),
        role: Role::Stand,
    });
    for x in [15.5, 14.5] {
        spawns.push(Spawn {
            archetype: 0,
            owner: 0,
            at: cells(x, 4.5),
            role: Role::AttackMove { goal: point },
        });
    }
    scene(
        corridor(32, 9, (3, 6)),
        vec![WALKER, RIFLE, BRICK],
        spawns,
        WAIT_TICKS + ARRIVE_TICKS,
    )
}

/// §56.9 test 19: under `Horizon`, two attack-movers in a row behind their own firing rank keep
/// their order while they wait, and reach their point once the rank moves.
///
/// The corridor is three cells high; three friends on Hold Position fill it and fire at a dummy
/// in their band (anchored). The attack-movers are unarmed, so they never acquire the dummy and
/// stay walks. The second-rank walker's friend ahead is the first walker, which is not anchored
/// (it tests clause 1's predicate (b), `friend_unyielding_ahead`). After `WAIT_TICKS`, the dummy
/// is removed and the friends are ordered on to the corridor's far end, past the point.
#[test]
fn an_attack_mover_behind_its_firing_rank_keeps_its_order() {
    let scenario = rank_scene();
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon)
        .expect("invariant: the shipped rules load");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let (friends, dummy, movers) = (play.ids[..3].to_vec(), play.ids[3], play.ids[4..].to_vec());
    let mut given_up = Vec::new();
    let mut moving_while_waiting = [0_u32; 2];
    for _ in 0..WAIT_TICKS {
        play.step();
        given_up.extend(give_ups(&play));
        for (count, mover) in moving_while_waiting.iter_mut().zip(&movers) {
            let own = play.world.entities[mover].own_velocity;
            // `STANDING_DRIFT` (1/64 world unit per tick): the measure clause 1 (a) reads.
            if f64::from(own.x.to_f32()).hypot(f64::from(own.y.to_f32())) > 1.0 / 64.0 {
                *count += 1;
            }
        }
    }
    let firing = friends
        .iter()
        .filter(|f| play.world.entities[f].order_queue.front() == Some(&UnitOrder::HoldPosition))
        .count();
    assert!(
        given_up.is_empty(),
        "given up while waiting behind the rank (entity, tick): {given_up:?}; ticks each \
         attack-mover's own step exceeded STANDING_DRIFT: {moving_while_waiting:?}; friends still \
         on Hold Position: {firing}"
    );
    play.world.entities.remove(&dummy);
    let release: Vec<PlayerCommand> = friends
        .iter()
        .map(|&friend| {
            let y = play.world.entities[&friend].position.y;
            PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![friend],
                order: UnitOrder::Move {
                    target: SimVec2::new(sim_types::SimScalar::from_num(30.5), y),
                },
                queue: false,
            }
        })
        .collect();
    play.world.step(&TickBundle {
        tick: Tick(play.world.current_tick),
        commands: release,
        state_checksum: None,
    });
    given_up.extend(give_ups(&play));
    for _ in 1..ARRIVE_TICKS {
        play.step();
        given_up.extend(give_ups(&play));
    }
    assert!(given_up.is_empty(), "given up (entity, tick): {given_up:?}");
    let goal = SimVec2::new(
        sim_types::SimScalar::from_num(24.5),
        sim_types::SimScalar::from_num(4.5),
    );
    for mover in &movers {
        let entity = &play.world.entities[mover];
        let (dx, dy) = (
            (entity.position.x - goal.x).to_f32(),
            (entity.position.y - goal.y).to_f32(),
        );
        // Two bodies of radius 0.5 share the point: each ends within two diameters of it.
        assert!(
            entity.order_queue.is_empty() && dx.hypot(dy) <= 2.0,
            "attack-mover {} did not reach its point: at ({:.3}, {:.3}), orders {:?}",
            mover.0,
            entity.position.x.to_f32(),
            entity.position.y.to_f32(),
            entity.order_queue
        );
    }
}
