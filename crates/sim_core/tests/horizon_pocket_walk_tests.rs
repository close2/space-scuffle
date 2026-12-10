//! # Integration Test: a Fifth Attacker Enters a Corner Slot Past a Friend That Holds (B-318)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 33 (§37), rule `D-H17`, trial
//! Y: under `Horizon`, a pursuer whose chosen ring point lies in a pocket that rule `D-H7h` keeps
//! open only by its clause 3 (a walk round the pocket's settled friend at the passing distance
//! `ρ`) is aimed at the tangent point round that friend, the walk's first point, instead of at the
//! ring point, which no straight step reaches. §37.9 tests 5 and 7 live here, because they play a
//! whole scene through the harness's scene player; test 1 is a unit test of
//! `movement/frontier/pocket.rs`.
//!
//! The scene is B-318's geometry (harness `corridor` development seed 314, §37.2), written out by
//! hand rather than generated, with the friend by the wall told to hold position:
//! - a corridor four cells wide (open for 6 ≤ y < 10) along a 64 × 16 map, plugged by an
//!   immobile enemy pillar of radius 2 at (49, 8);
//! - attackers of radius 0.375, speed 0.1 and a melee weapon of reach 0.25, so a ring member
//!   stands within 2.625 of the pillar's centre (the ring's capacity is four by the harness's
//!   count);
//! - four ring members 2.545 to 2.55 from the pillar's centre on its west side. The south one
//!   holds position 1.219 from the south wall, against the 1.125 a walker needs to pass between it
//!   and the wall (slack 0.094), so the corner place south of it is open only past it. Hold
//!   Position never moves (owner, 2026-11-29), so no push opens the passage;
//! - a fifth attacker told to attack the pillar from 7 units down the corridor.
//!
//! Before `D-H17` the fifth attacker is offered the corner place and aimed straight at it: it
//! rocks beside the friend in a 40-tick cycle of horizon edges until the pursuit gives up (§37.2).
//! A `StarCraft` II 5.0.14 unit fits through the gap and takes the slot (§37.7).
//!
//! # Invariants
//! - The scratch archetypes are written here (C5); no shipped archetype is named.
//! - Positions are converted to `f64` for measurement only.

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::corpus::{
    Answer, MapSpec, Role, Scenario, ScratchArchetype, Spawn, LATTICE,
};
use sim_fixtures::harness::{Family, RunOptions, ScenePlay};
use sim_types::{EntityId, SimVec2, UnitOrder};

/// Ticks the scene is played: the fifth attacker reaches the ring's back by about tick 40, and
/// the bar gives it `STALL_ABANDON_TICKS` (250) after that.
const SCENE_TICKS: u32 = 500;

/// The pursuit's stall abandon, ticks: `movement::tuning::STALL_ABANDON_TICKS` (10 seconds at 25
/// ticks per second). The fifth attacker must reach its band within this many ticks of first
/// standing at the ring's back.
const STALL_ABANDON_TICKS: u32 = 250;

/// Within this of a ring member's place the fifth attacker stands at the ring's back: two
/// diameters (1.5), world units.
const RING_BACK: f64 = 1.5;

/// A ring member's band: the pillar's radius (2), the attacker's radius (0.375) and its reach
/// (0.25), world units from the pillar's centre.
const BAND: f64 = 2.625;

/// Within this of the band's distance the attacker is in its band (a sixty-fourth: the
/// contact pass may leave a band member that far out).
const BAND_TOLERANCE: f64 = 1.0 / 64.0;

/// The `rock2.py` window of §37.9 test 5 (plan §37.11's tool): a run of this many ticks in which
/// the unit walks at least [`ROCK_WALKED`] and ends at most [`ROCK_NET`] from where it began.
const ROCK_WINDOW: usize = 30;

/// See [`ROCK_WINDOW`], world units.
const ROCK_WALKED: f64 = 0.8;

/// See [`ROCK_WINDOW`], world units.
const ROCK_NET: f64 = 0.3;

/// The attackers: radius 0.375, speed 0.1, a melee weapon of reach 0.25, push priority 10.
const ATTACKER: ScratchArchetype = ScratchArchetype {
    radius: 24,
    speed: "0.1",
    range: Some("0.25"),
    priority: 10,
};

/// The immobile pillar: radius 2, unarmed.
const PILLAR: ScratchArchetype = ScratchArchetype {
    radius: 128,
    speed: "0.0",
    range: None,
    priority: 10,
};

/// The pillar's centre, sixty-fourths.
const PILLAR_AT: (i64, i64) = (49 * LATTICE, 8 * LATTICE);

/// The ring members' places, sixty-fourths, south to north: (46.578, 7.219), 2.545 from the
/// pillar's centre and 1.219 from the south wall; (46.453, 8.0); (46.578, 8.781);
/// (46.969, 9.547).
const RING: [(i64, i64); 4] = [(2_981, 462), (2_973, 512), (2_981, 562), (3_006, 611)];

/// Where the fifth attacker starts, sixty-fourths: (42, 8).
const FIFTH_AT: (i64, i64) = (42 * LATTICE, 8 * LATTICE);

/// B-318's geometry with the friend by the wall holding position (see the module documentation).
fn corner_slot_scene() -> Scenario {
    let (low, rows) = (6_u32, 4_u32);
    let blocked = (0..16_u32)
        .filter(|y| !(low..low + rows).contains(y))
        .flat_map(|y| (0..64_u32).map(move |x| (x, y)))
        .collect();
    let mut spawns = vec![Spawn {
        archetype: 1,
        owner: 1,
        at: PILLAR_AT,
        role: Role::Pillar,
    }];
    for (index, &at) in RING.iter().enumerate() {
        spawns.push(Spawn {
            archetype: 0,
            owner: 0,
            at,
            role: if index == 0 { Role::Hold } else { Role::Attack },
        });
    }
    spawns.push(Spawn {
        archetype: 0,
        owner: 0,
        at: FIFTH_AT,
        role: Role::Attack,
    });
    Scenario {
        family: Family::Corridor,
        seed: 0,
        relabel: false,
        params: "hand-built: corridor seed 314's geometry, the wall friend holding".to_owned(),
        map: MapSpec {
            size: (64, 16),
            blocked,
            geysers: Vec::new(),
        },
        archetypes: vec![ATTACKER, PILLAR],
        spawns,
        ticks: SCENE_TICKS,
        expected: 5,
        answer: Answer::Ring,
        script: Vec::new(),
        known: None,
    }
}

fn xy(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The windows of `track` (one position a tick) in which the unit rocks in place: the start
/// ticks of every [`ROCK_WINDOW`]-tick run with at least [`ROCK_WALKED`] walked and at most
/// [`ROCK_NET`] net.
fn rocking_windows(track: &[(f64, f64)]) -> Vec<usize> {
    (0..track.len().saturating_sub(ROCK_WINDOW))
        .filter(|&start| {
            let walked: f64 = (start..start + ROCK_WINDOW)
                .map(|t| dist(track[t], track[t + 1]))
                .sum();
            walked >= ROCK_WALKED && dist(track[start], track[start + ROCK_WINDOW]) <= ROCK_NET
        })
        .collect()
}

/// What one play of the scene showed of the fifth attacker.
struct FifthWalk {
    /// Its position at the start of every tick played, then at the end.
    track: Vec<(f64, f64)>,
    /// The first tick (1-based, ticks played) it stood in its band.
    in_band_at: Option<u32>,
    /// The first tick it stood within [`RING_BACK`] of a ring member's place: the ring's back.
    at_ring_back: Option<u32>,
    /// Whether its attack order on the pillar was still held when the play ended.
    order_held: bool,
    /// The world's checksum after the last tick.
    checksum: u64,
}

/// Plays the scene under `Horizon` with the processing order rotated by `rotation`.
fn play(rotation: u32) -> FifthWalk {
    let scenario = corner_slot_scene();
    let options = RunOptions {
        order_rotation: rotation,
        ..RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules")
    };
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let pillar: EntityId = play.ids[0];
    let fifth: EntityId = play.ids[RING.len() + 1];
    let ring_places: Vec<(f64, f64)> = play.ids[1..=RING.len()]
        .iter()
        .map(|id| xy(play.world.entities[id].position))
        .collect();
    let centre = xy(play.world.entities[&pillar].position);
    let mut walk = FifthWalk {
        track: vec![xy(play.world.entities[&fifth].position)],
        in_band_at: None,
        at_ring_back: None,
        order_held: true,
        checksum: 0,
    };
    for tick in 1..=scenario.ticks {
        play.step();
        let world = &play.world;
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        let at = xy(world.entities[&fifth].position);
        walk.track.push(at);
        if walk.at_ring_back.is_none() && ring_places.iter().any(|&p| dist(p, at) <= RING_BACK) {
            walk.at_ring_back = Some(tick);
        }
        if walk.in_band_at.is_none() && dist(at, centre) <= BAND + BAND_TOLERANCE {
            walk.in_band_at = Some(tick);
        }
    }
    walk.order_held = matches!(
        play.world.entities[&fifth].order_queue.front(),
        Some(UnitOrder::AttackTarget { target, .. }) if *target == pillar
    );
    walk.checksum = play.world.compute_checksum();
    walk
}

/// §37.9 test 5: the fifth attacker walks round the friend that holds by the wall into the corner
/// slot. It stands in its band within `STALL_ABANDON_TICKS` of reaching the ring's back, keeps
/// its attack order, and never rocks in place (no `rock2.py`-class window). Red before `D-H17`
/// (B-318's cycle).
#[test]
fn a_fifth_attacker_enters_a_corner_slot_past_a_friend_that_holds() {
    let walk = play(0);
    let back = walk
        .at_ring_back
        .expect("premise: the fifth attacker reaches the ring's back");
    let windows = rocking_windows(&walk.track);
    assert!(
        walk.in_band_at
            .is_some_and(|t| t <= back + STALL_ABANDON_TICKS),
        "in band at {:?}, ring's back at {back}; last position {:?}; rocking windows from {:?}",
        walk.in_band_at,
        walk.track.last(),
        windows.first()
    );
    assert!(walk.order_held, "the attack order was given up");
    assert!(
        windows.is_empty(),
        "{} rocking windows, the first from tick {}",
        windows.len(),
        windows[0]
    );
}

/// §37.9 test 7: test 5's scene played under rotated processing orders (`--permute`'s offsets
/// 1 to 7) ends with the same checksum as the plain order: the walk the rule gives does not
/// depend on the order pursuers are processed in.
#[test]
fn the_corner_slot_walk_does_not_depend_on_the_processing_order() {
    let plain = play(0).checksum;
    for rotation in 1..=7 {
        assert_eq!(play(rotation).checksum, plain, "rotation {rotation}");
    }
}
