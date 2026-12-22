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
//! - melee places go to every enemy the units may acquire and to no other: harvesting workers and
//!   a second far front get them, undetected units do not, and a flyer blocks none;
//! - a trapped unit obeys a new order, and goes on when its way opens;
//! - the engagement fields do work (their cost counter moves) and raise no clean-room
//!   diagnostic.
//!
//! # How it fits
//! Scenes come from `sim_fixtures::harness::cleanroom` (`scenes::build`, `world::build_world`);
//! orders go through `PlayerCommand` only.
//!
//! # Invariants
//! - No test seed (9,700,001 and up) and no forbidden held-out seed is played.

use sim_core::catalog::{MovementPipeline, UnitArchetype};
use sim_core::movement::cleanroom::memory::CleanroomMode;
use sim_core::movement::MovementInvariant;
use sim_core::{SimWorld, SimulationDiagnostic};
use sim_fixtures::harness::cleanroom::scenes::{build, Params, Scene, SceneOrder, SceneUnit};
use sim_fixtures::harness::cleanroom::types::TypeTable;
use sim_fixtures::harness::cleanroom::world::build_world;
use sim_fixtures::harness::RunOptions;
use sim_map::{CliffLevel, GameMap, MapCell, ResourceNode};
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, ResourceKind, ResourceNodeId, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder,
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

/// The world of `scene`'s units on the clean-room pipeline, and their ids in order.
fn play(units: Vec<SceneUnit>, size: (u32, u32)) -> TestResult<(SimWorld, Vec<EntityId>)> {
    let mut scene = custom(units)?;
    scene.size = size;
    scene.sight = 15.0;
    let options = RunOptions::with_pipeline(MovementPipeline::Cleanroom)?;
    let built = build_world(&scene, &options)?;
    Ok((built.world, built.ids))
}

/// Six runners in a loose block on player 0's side, `x` and `y` their near corner.
fn runners(x: f64, y: f64) -> Vec<SceneUnit> {
    (0..6)
        .map(|i| unit("runner", 0, x + f64::from(i % 3), y + f64::from(i / 3)))
        .collect()
}

/// The damage `id` has taken, world hit points; all of it once it is gone.
fn damage(world: &SimWorld, id: EntityId, life: SimScalar) -> SimScalar {
    life - world.entities.get(&id).map_or(SimScalar::ZERO, |e| e.hp)
}

fn life(world: &SimWorld, id: EntityId) -> TestResult<SimScalar> {
    Ok(world.entities.get(&id).ok_or("alive")?.hp)
}

/// Six runners attack-move at a small standing enemy, with or without an unarmed enemy flyer of radius
/// 0.75 right above it; the runners' positions on every tick and the damage dealt.
fn fight_below_a_flyer(flyer: bool) -> TestResult<(Vec<SimVec2>, SimScalar)> {
    let mut units = runners(10.0, 19.0);
    units.push(unit("post", 1, 20.0, 20.0));
    if flyer {
        units.push(unit("wing", 1, 20.0, 20.0));
    }
    let (mut world, ids) = play(units, (64, 40))?;
    if let Some(&wing) = ids.get(7) {
        let kind = world.entities.get(&wing).ok_or("wing")?.unit_type_id;
        let archetype = world.catalog.get_mut(kind)?;
        archetype.collision_radius = SimScalar::from_raw(3 << 30);
        (
            archetype.weapon,
            archetype.ground_weapon,
            archetype.air_weapon,
        ) = (None, None, None);
        // The runners strike the ground only, so the flyer is no target either.
        let kind = world.entities.get(&ids[0]).ok_or("runner")?.unit_type_id;
        world.catalog.get_mut(kind)?.air_weapon = None;
    }
    let full = life(&world, ids[6])?;
    let attack = UnitOrder::AttackMove { target: at(50, 20) };
    step(&mut world, 1, vec![order(0, ids[..6].to_vec(), attack)]);
    let mut track = Vec::new();
    for t in 2..=150 {
        step(&mut world, t, Vec::new());
        for id in &ids[..6] {
            track.push(world.entities.get(id).ok_or("runner alive")?.position);
        }
    }
    Ok((track, damage(&world, ids[6], full)))
}

/// A flyer is no obstacle on the ground: it takes no melee place from the units below it.
#[test]
fn a_flyer_above_a_target_changes_nothing_for_its_melee_attackers() -> TestResult {
    let (alone, struck) = fight_below_a_flyer(false)?;
    let (below, struck_below) = fight_below_a_flyer(true)?;
    assert!(struck > SimScalar::ZERO, "the scene is a fight");
    assert_eq!(struck_below, struck);
    assert_eq!(below, alone);
    Ok(())
}

/// Harvesting workers pass through units, so they are no bodies; an attack-mover that acquired
/// one gets a place round it all the same.
#[test]
fn melee_attack_movers_kill_harvesting_workers() -> TestResult {
    let field = |cell: (u32, u32)| ResourceNode {
        pos: SimVec2::new(
            SimScalar::from_num(cell.0) + SimScalar::HALF,
            SimScalar::from_num(cell.1) + SimScalar::HALF,
        ),
        kind: ResourceKind::Mineral,
        remaining: 20_000,
        cell,
        placed: None,
    };
    let nodes = (0..4).map(|i| field((22, 14 + 2 * i))).collect();
    let cells = vec![MapCell::default_ground(CliffLevel(0)); 48 * 40];
    let map = GameMap::from_cells(48, 40, cells, nodes, Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 7)?;
    let find = |world: &SimWorld, test: &dyn Fn(&UnitArchetype) -> bool| {
        world
            .catalog
            .archetypes()
            .find(|a| test(a))
            .map(|a| a.unit_type_id)
            .ok_or("an archetype")
    };
    let hall = find(&world, &|a| {
        a.is_resource_dropoff && a.requires_structures.is_empty()
    })?;
    let worker = find(&world, &|a| a.capabilities.harvester.is_some())?;
    let melee = find(&world, &|a| {
        a.capabilities.harvester.is_none()
            && a.default_locomotion.max_speed > SimScalar::ZERO
            && a.ground_weapon.as_ref().is_some_and(|w| w.melee)
    })?;
    world.spawn_structure(hall, PlayerId(1), 12, 15)?;
    let mut workers = Vec::new();
    for i in 0..4 {
        workers.push(world.spawn_unit(worker, PlayerId(1), at(19, 14 + 2 * i))?);
    }
    let mut raiders = Vec::new();
    for i in 0..6 {
        raiders.push(world.spawn_unit(melee, PlayerId(0), at(30 + i % 3, 16 + i / 3))?);
    }
    let mut commands = vec![order(
        0,
        raiders.clone(),
        UnitOrder::AttackMove { target: at(19, 17) },
    )];
    for (i, &id) in (0_u32..).zip(&workers) {
        let target = ResourceNodeId(i);
        commands.push(order(1, vec![id], UnitOrder::Harvest { target }));
    }
    step(&mut world, 1, commands);
    let mut idle_beside_a_worker = 0;
    for t in 2..=750 {
        step(&mut world, t, Vec::new());
        let waiting = raiders
            .iter()
            .filter_map(|id| world.entities.get(id))
            .any(|raider| {
                raider.cleanroom.mode == CleanroomMode::Wait
                    && workers
                        .iter()
                        .filter_map(|id| world.entities.get(id))
                        .any(|w| (w.position - raider.position).length() < SimScalar::from_i32(3))
            });
        idle_beside_a_worker = if waiting { idle_beside_a_worker + 1 } else { 0 };
        assert!(idle_beside_a_worker <= 25, "tick {t}: a raider stands idle");
    }
    let left = workers
        .iter()
        .filter(|id| world.entities.contains_key(id))
        .count();
    assert_eq!(left, 0, "{left} of 4 workers survived 30 s of the raid");
    Ok(())
}

/// A melee unit is given no place round an enemy its player does not see, so it neither walks to
/// a cloaked unit nor names it.
#[test]
fn no_place_is_given_round_an_undetected_cloaked_enemy() -> TestResult {
    let (mut world, ids) = play(
        vec![
            unit("runner", 0, 10.0, 19.0),
            unit("runner", 0, 10.0, 21.0),
            unit("dummy", 1, 20.0, 20.0),
            unit("post", 1, 16.0, 20.0),
        ],
        (64, 40),
    )?;
    let (visible, cloaked) = (ids[2], ids[3]);
    world.entities.get_mut(&cloaked).ok_or("post")?.is_cloaked = true;
    let full = life(&world, visible)?;
    let attack = UnitOrder::AttackMove { target: at(50, 20) };
    step(&mut world, 1, vec![order(0, ids[..2].to_vec(), attack)]);
    for t in 2..=150 {
        step(&mut world, t, Vec::new());
        for &id in &ids[..2] {
            assert_ne!(
                attack_target(&world, id).map(|(target, _)| target),
                Some(cloaked),
                "tick {t}: {id:?} attacks a unit its player cannot see"
            );
        }
    }
    assert!(damage(&world, visible, full) > SimScalar::ZERO);
    Ok(())
}

/// Two fights at the ends of a long map, one key of seekers: both get places.
#[test]
fn two_melee_fronts_far_apart_both_strike() -> TestResult {
    let mut units = runners(6.0, 31.0);
    units.extend(runners(150.0, 31.0));
    units.push(unit("dummy", 1, 15.0, 32.0));
    units.push(unit("dummy", 1, 145.0, 32.0));
    let (mut world, ids) = play(units, (160, 64))?;
    let full = life(&world, ids[12])?;
    let attack = UnitOrder::AttackMove { target: at(80, 32) };
    step(&mut world, 1, vec![order(0, ids[..12].to_vec(), attack)]);
    for t in 2..=200 {
        step(&mut world, t, Vec::new());
    }
    let west = damage(&world, ids[12], full);
    let east = damage(&world, ids[13], full);
    assert!(west > SimScalar::ZERO, "the west front strikes");
    assert!(east > SimScalar::ZERO, "the east front strikes");
    Ok(())
}

/// A unit boxed in by enemies until its back-off runs, then released: a new order moves it at
/// once, and so does the way alone when it opens.
#[test]
fn a_trapped_unit_obeys_a_new_order_and_an_open_way() -> TestResult {
    for new_order in [true, false] {
        let mut units = vec![unit("runner", 0, 20.0, 20.0)];
        for (dx, dy) in [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
        ] {
            let (dx, dy) = (f64::from(dx), f64::from(dy));
            units.push(unit("post", 1, 20.0 + 0.8 * dx, 20.0 + 0.8 * dy));
        }
        let (mut world, ids) = play(units, (64, 40))?;
        let runner = ids[0];
        let go = |x| {
            vec![order(
                0,
                vec![ids[0]],
                UnitOrder::Move { target: at(x, 20) },
            )]
        };
        step(&mut world, 1, go(40));
        let mut t = 2;
        while world
            .entities
            .get(&runner)
            .ok_or("runner")?
            .cleanroom
            .trap
            .ticks_left
            == 0
        {
            step(&mut world, t, Vec::new());
            t += 1;
            assert!(t < 400, "the runner is trapped");
        }
        for post in &ids[1..] {
            world.entities.get_mut(post).ok_or("post")?.hp = SimScalar::ZERO;
        }
        step(&mut world, t, Vec::new());
        let from = world.entities.get(&runner).ok_or("runner")?.position;
        let commands = if new_order { go(5) } else { Vec::new() };
        step(&mut world, t + 1, commands);
        step(&mut world, t + 2, Vec::new());
        let to = world.entities.get(&runner).ok_or("runner")?.position;
        let stepped = if new_order {
            from.x - to.x
        } else {
            to.x - from.x
        };
        assert!(
            stepped > SimScalar::from_raw(1 << 29),
            "new order {new_order}: the runner went from {from:?} to {to:?}"
        );
    }
    Ok(())
}
