//! The clean-room intent layer through the public world API (plan
//! `2026-12-20-cleanroom-movement` WP-C7, §8.3 `cleanroom_orders_tests`, Amendment 15).
//!
//! # Responsibility
//! Pins what layer 2 promises on the prototype's unit types (the harness's type fixture, so no
//! test names a shipped unit):
//! - melee attackers on an attack-move take distinct places round their targets: every anchored
//!   attacker is within reach of the target its attack order names, that target is the one its
//!   assigned place belongs to, and no two anchored attackers stand inside each other;
//! - an acquired chase ends at the leash (`pursuit.acquire_leash_radius` from where it began) and
//!   leaves the target alone for a while;
//! - a melee chaser never takes back a target its leash abandoned while the abandonment lasts
//!   (B-435, Amendment 25);
//! - an explicit attack is never retargeted, even with an enemy much nearer;
//! - the engagement fields do work (their cost counter moves) and raise no clean-room
//!   diagnostic.
//!
//! # How it fits
//! Scenes come from `sim_fixtures::harness::cleanroom` (`scenes::build`, `world::build_world`);
//! orders go through `PlayerCommand` only.
//!
//! # Invariants
//! - No test seed (9,700,001 and up) and no forbidden held-out seed is played.

use sim_core::catalog::MovementPipeline;
use sim_core::movement::cleanroom::memory::CleanroomMode;
use sim_core::movement::MovementInvariant;
use sim_core::{SimWorld, SimulationDiagnostic};
use sim_fixtures::harness::cleanroom::scenes::{build, Params, Scene, SceneOrder, SceneUnit};
use sim_fixtures::harness::cleanroom::types::TypeTable;
use sim_fixtures::harness::cleanroom::world::build_world;
use sim_fixtures::harness::RunOptions;
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// A position of the scene lattice (1/4096 world units).
fn lattice(x: f64, y: f64) -> (i64, i64) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test coordinates are small"
    )]
    let q = |v: f64| (v * 4096.0).round() as i64;
    (q(x), q(y))
}

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::from_i32(x, y)
}

fn step(world: &mut SimWorld, tick: u32, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
}

fn cleanroom_errors(world: &SimWorld) -> usize {
    world
        .diagnostics()
        .iter()
        .filter(|d| {
            matches!(
                d,
                SimulationDiagnostic::MovementInvariant {
                    source: MovementInvariant::Cleanroom(_),
                    ..
                }
            )
        })
        .count()
}

fn order(player: u8, entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(player),
        entities,
        order,
        queue: false,
    }
}

/// A scene with the surround builder's map and watch, its units replaced by `units`.
fn custom(units: Vec<SceneUnit>) -> TestResult<Scene> {
    let mut scene = build("firing", &Params::none().num("n", 1.0), &TypeTable::load()?)?;
    scene.units = units;
    scene.orders = Vec::<SceneOrder>::new();
    Ok(scene)
}

fn unit(kind: &str, player: u8, x: f64, y: f64) -> SceneUnit {
    SceneUnit {
        kind: kind.to_owned(),
        player,
        at: lattice(x, y),
        life: None,
    }
}

fn attack_target(world: &SimWorld, id: EntityId) -> Option<(EntityId, AttackOrigin)> {
    match world.entities.get(&id)?.order_queue.front()? {
        UnitOrder::AttackTarget { target, origin } => Some((*target, *origin)),
        _ => None,
    }
}

#[test]
fn melee_attackers_take_distinct_places_round_their_targets() -> TestResult {
    let params = Params::none().num("n", 30.0).num("m", 2.0);
    let scene = build("surround", &params, &TypeTable::load()?)?;
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let built = build_world(&scene, &options)?;
    let (mut world, ids) = (built.world, built.ids);
    let foes: Vec<EntityId> = ids.iter().take(2).copied().collect();
    let attackers: Vec<EntityId> = ids.iter().skip(2).copied().collect();
    step(
        &mut world,
        1,
        vec![order(
            0,
            attackers.clone(),
            UnitOrder::AttackMove { target: at(42, 20) },
        )],
    );
    for t in 2..=450 {
        step(&mut world, t, Vec::new());
    }
    assert_eq!(cleanroom_errors(&world), 0);
    assert!(world.cleanroom_engagement_work() > 0, "the fields did work");
    let mut anchored = Vec::new();
    for &id in &attackers {
        let entity = world.entities.get(&id).ok_or("attacker alive")?;
        if entity.cleanroom.mode != CleanroomMode::Attack {
            continue;
        }
        let (target, _) = attack_target(&world, id).ok_or("an anchored unit attacks")?;
        assert!(foes.contains(&target), "{id:?} attacks {target:?}");
        if let Some(place) = entity.cleanroom.place {
            assert_eq!(
                place.target, target,
                "{id:?}: the order names its place's target"
            );
        }
        let foe = world.entities.get(&target).ok_or("target alive")?;
        let reach = SimScalar::ONE + SimScalar::from_raw(3 << 30) + SimScalar::HALF;
        assert!(
            (foe.position - entity.position).length() <= reach,
            "{id:?} in reach"
        );
        anchored.push(entity.position);
    }
    assert!(anchored.len() >= 12, "only {} anchored", anchored.len());
    for (i, a) in anchored.iter().enumerate() {
        for b in &anchored[i + 1..] {
            // Two runners (radius 0.375) anchored on places never stand inside each other.
            assert!(
                (*a - *b).length() >= SimScalar::from_raw(5 << 29),
                "{a:?} {b:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_acquired_chase_ends_at_the_leash_and_leaves_the_target_alone() -> TestResult {
    // A rifle (speed 3.15) acquires a runner (4.13) that walks away and never comes back; the
    // sight is wide, so fog (which ends a chase on its own, B-195) does not end this one first.
    let mut scene = custom(vec![
        unit("rifle", 0, 10.0, 20.0),
        unit("runner", 1, 15.0, 20.0),
    ])?;
    scene.sight = 15.0;
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let built = build_world(&scene, &options)?;
    let (mut world, ids) = (built.world, built.ids);
    let (rifle, runner) = (ids[0], ids[1]);
    step(
        &mut world,
        1,
        vec![order(
            1,
            vec![runner],
            UnitOrder::Move { target: at(60, 20) },
        )],
    );
    let mut chased = false;
    let mut abandoned = false;
    for t in 2..=400 {
        step(&mut world, t, Vec::new());
        let entity = world.entities.get(&rifle).ok_or("rifle alive")?;
        chased |= attack_target(&world, rifle) == Some((runner, AttackOrigin::Acquired));
        if chased && attack_target(&world, rifle).is_none() {
            assert_eq!(entity.movement.abandoned_target, Some(runner));
            let walked = (entity.position - at(10, 20)).length();
            assert!(
                walked > SimScalar::from_i32(15),
                "chased {walked:?} before the leash"
            );
            abandoned = true;
            break;
        }
    }
    assert!(chased, "the rifle acquired the runner");
    assert!(abandoned, "the chase ended at the leash");
    assert_eq!(cleanroom_errors(&world), 0);
    Ok(())
}

/// B-435 (plan Amendment 25, A25-3): in `t_chase` the leash abandons targets while the melee
/// chasers' acquired field still offers places round them. While a unit's abandonment lasts,
/// its order never names the abandoned target (before the fix the field's place wrote it back
/// and the acquisition pulled the unit away again, every tick).
#[test]
fn a_melee_chaser_never_takes_back_the_target_its_leash_abandoned() -> TestResult {
    let scene = build("t_chase", &Params::none(), &TypeTable::load()?)?;
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let built = build_world(&scene, &options)?;
    let (mut world, ids) = (built.world, built.ids);
    let foes: Vec<EntityId> = ids.iter().take(3).copied().collect();
    let chasers: Vec<EntityId> = ids.iter().skip(3).copied().collect();
    step(
        &mut world,
        1,
        vec![
            order(1, foes, UnitOrder::Move { target: at(80, 20) }),
            order(
                0,
                chasers.clone(),
                UnitOrder::AttackMove { target: at(80, 20) },
            ),
        ],
    );
    let mut abandoning_ticks = 0;
    for t in 2..=700 {
        step(&mut world, t, Vec::new());
        for &id in &chasers {
            let Some(entity) = world.entities.get(&id) else {
                continue;
            };
            let Some(abandoned) = entity.movement.abandoned_target else {
                continue;
            };
            abandoning_ticks += 1;
            if let Some((target, _)) = attack_target(&world, id) {
                assert_ne!(
                    target, abandoned,
                    "tick {t}: {id:?} took back {abandoned:?}"
                );
            }
        }
    }
    assert!(abandoning_ticks > 0, "the leash abandoned a target");
    assert_eq!(cleanroom_errors(&world), 0);
    Ok(())
}

#[test]
fn an_explicit_attack_is_never_retargeted() -> TestResult {
    // A rifle ordered on the far dummy (14 units) walks past a near one (8 units).
    let scene = custom(vec![
        unit("rifle", 0, 10.0, 20.0),
        unit("dummy", 1, 16.0, 20.0),
        unit("dummy", 1, 24.0, 20.0),
    ])?;
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let built = build_world(&scene, &options)?;
    let (mut world, ids) = (built.world, built.ids);
    let explicit = UnitOrder::AttackTarget {
        target: ids[2],
        origin: AttackOrigin::Explicit,
    };
    step(&mut world, 1, vec![order(0, vec![ids[0]], explicit)]);
    for t in 2..=200 {
        step(&mut world, t, Vec::new());
        assert_eq!(
            attack_target(&world, ids[0]),
            Some((ids[2], AttackOrigin::Explicit)),
            "tick {t}"
        );
    }
    assert_eq!(cleanroom_errors(&world), 0);
    Ok(())
}
