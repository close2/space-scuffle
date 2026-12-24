//! # Integration Test: A Queue That Stands (B-103)
//!
//! What units do at the edge of their own crowd: a chaser queued behind friends that fire keeps its
//! target and stands (CE-7, the owner's answer to Q0089), walks up when the way opens (CE-8), a
//! plain `Move` into a blocked spot is still given up (CE-9), and by a whole group at once, which
//! then stands (the plugged gap), a unit in a pocket between firing
//! friends finds its way into range (CE-13), and two rows of shooters form their arc without a
//! reversal (CE-14; the cases of plan `2026-11-19-crowd-edge-steering` and its successor).
//!
//! The tests use scratch archetypes written in this file (C5), so a rebalance of the shipped
//! catalog cannot break them. Positions are converted to `f64` for measurement only.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::panic
)]

use sim_core::catalog::UnitCatalog;
use sim_core::movement::RouteOutcomeKind;
use sim_core::SimWorld;
use sim_fixtures::trace::blocking::{attackers_in_range, BlockingMeter, STANDING_DRIFT};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The scratch shooter: radius 0.375, speed 0.126, scan 5.5, period 15, push priority 10.
const SHOOTER: &str = "line_shooter";
/// The scratch shooter's short-ranged twin, for the corridor.
const SHORT: &str = "line_short";
/// The scratch immobile enemy: radius 2.5, life far beyond what the test can deal.
const PILLAR: &str = "line_pillar";

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// A scratch archetype in the catalog's RON form: radius, speed and the weapon's `max_range`
/// in world units; `None` for an unarmed one.
fn scratch_unit(slug: &str, id: u16, radius: f32, speed: f32, range: Option<f32>) -> String {
    let weapon = range.map_or_else(
        || "None".to_owned(),
        |range| {
            format!(
                r#"Some((
                name: "Scratch Rifle",
                visual_kind: Hitscan,
                target_flags: (bits: 255),
                min_range: 0.0,
                max_range: {range:.2},
                range_slop: 1.0,
                firing_arc_deg: 11.25,
                acquire_arc_deg: 0.0,
                has_turret: false,
                turret_turn_rate_deg_per_tick: 0.0,
                turret_idle: Hold,
                base_damage: 6.0,
                attribute_bonuses: [],
                attacks_count: 1,
                first_strike_delay_ticks: 0,
                strike_interval_ticks: 0,
                period_ticks: 15,
                damage_point_ticks: 1,
                backswing_ticks: 13,
                random_delay_ticks: (0.0, 0.0),
                splash: None,
                projectile_speed: None,
                weapon_class: None,
                upgrade_bonus_per_level: 0.0,
                bonus_upgrade_per_level: 0.0,
            ))"#
            )
        },
    );
    format!(
        r#"(
            slug: "{slug}",
            unit_type_id: {id},
            faction: "automaton_directorate",
            display_name: "{slug}",
            lore: "Scratch archetype of crowd_edge_tests.rs.",
            sc2_analogue: "None",
            showcase_hero: false,
            showcase_order: None,
            shape: UnitSphere,
            silhouette: LightProngs,
            mover_type: Ground,
            attributes: (bits: 1),
            max_hp: 100000.0,
            max_shields: 0.0,
            max_energy: 0.0,
            start_energy: 0.0,
            life_armor: 0.0,
            shield_armor: 0.0,
            hp_regen_per_tick: 0.0,
            shield_regen_per_tick: 0.0,
            energy_regen_per_tick: 0.0,
            max_speed: {speed:.3},
            acceleration: 3.136,
            deceleration: {speed:.3},
            turn_rate_deg_per_tick: 55.99,
            collision_radius: {radius:.3},
            separation_radius: {radius:.3},
            push_priority: 10,
            sight_radius: 9.0,
            scan_range: 5.5,
            attack_target_priority: 20,
            primary_weapon: Either,
            acquire_tie_break: Closest,
            mineral_cost: 50,
            gas_cost: 0,
            supply_cost: 1,
            supply_provided: 0,
            cargo_size: 1,
            build_time_ticks: 100,
            weapon: {weapon},
        )"#
    )
}

/// A world on `map` with the scratch shooters and pillar.
fn scratch_world(map: GameMap) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let mut world = sim_fixtures::world(map, 0x5EC0_17D5);
    let units = format!(
        "(units: [{}, {}, {}])",
        scratch_unit(SHOOTER, 1, 0.375, 0.126, Some(5.0)),
        scratch_unit(SHORT, 2, 0.375, 0.126, Some(0.5)),
        scratch_unit(PILLAR, 3, 2.5, 0.0, None),
    );
    world.catalog = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &units)?;
    Ok(world)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn spawn(
    world: &mut SimWorld,
    slug: &str,
    owner: PlayerId,
    pos: SimVec2,
) -> Result<EntityId, Box<dyn std::error::Error>> {
    let kind = world.catalog.id_by_slug(slug).ok_or("scratch slug")?;
    Ok(world.spawn_unit(kind, owner, pos)?)
}

/// Steps `world` once with `commands`, then feeds the tick to `meter`.
fn step(world: &mut SimWorld, meter: &mut BlockingMeter, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
    meter.observe(world);
}

/// A 64 × 64 map whose only ground is a corridor two cells wide, rows 31 and 32, with the
/// pillar plugging it at (40, 32).
fn corridor() -> Result<SimWorld, Box<dyn std::error::Error>> {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..64 {
        for x in 0..64 {
            if !(31..33).contains(&y) {
                map.cell_mut(x, y)?.flags = CellFlags::empty();
            }
        }
    }
    let mut world = scratch_world(map)?;
    spawn(&mut world, PILLAR, RED, at(40.0, 32.0))?;
    Ok(world)
}

fn order(units: &[EntityId], order: UnitOrder) -> Vec<PlayerCommand> {
    vec![PlayerCommand {
        player_id: BLUE,
        entities: units.to_vec(),
        order,
        queue: false,
    }]
}

/// Whether `unit` stands this tick: an achieved step of at most `STANDING_DRIFT`.
fn standing(world: &SimWorld, unit: EntityId) -> bool {
    f64::from(world.entities[&unit].velocity.length().to_f32()) <= STANDING_DRIFT
}

/// CE-7 (D-4): in the corridor, two short-ranged shooters fire at the pillar side by side, filling
/// its face, and a chaser ordered onto the pillar queues behind them. Over 600 ticks, beyond the 250-tick stall rule and the
/// 50-tick abandoned-target wait, the chaser never gives its target up and stands on at least
/// 95 % of its ticks after it first stands. Under the timed retry it walked every 24 ticks
/// (standing on 386 of 580 ticks); with only the retry removed and no D-4 it would give up 250
/// ticks after its first stop.
#[test]
fn a_queued_chaser_keeps_its_target() -> TestResult {
    let mut world = corridor()?;
    let pillar = EntityId(1);
    let front = [
        spawn(&mut world, SHORT, BLUE, at(36.6, 31.45))?,
        spawn(&mut world, SHORT, BLUE, at(36.6, 32.55))?,
    ];
    let chaser = spawn(&mut world, SHORT, BLUE, at(34.5, 32.0))?;
    let mut meter = BlockingMeter::new();
    let mut commands = order(
        &front,
        UnitOrder::AttackMove {
            target: at(55.0, 32.0),
        },
    );
    commands.extend(order(
        &[chaser],
        UnitOrder::AttackTarget {
            target: pillar,
            origin: AttackOrigin::Explicit,
        },
    ));
    step(&mut world, &mut meter, commands);
    let mut since_stand: Option<(u32, u32)> = None;
    let mut abandoned: Vec<sim_core::movement::RouteOutcome> = Vec::new();
    while world.current_tick < 600 {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        abandoned.extend(world.route_outcomes().iter().copied().filter(|outcome| {
            outcome.entity == chaser
                && matches!(outcome.kind, RouteOutcomeKind::PursuitAbandoned { .. })
        }));
        let stands = standing(&world, chaser);
        match since_stand.as_mut() {
            Some((stood, of)) => {
                *stood += u32::from(stands);
                *of += 1;
            }
            None if stands && world.current_tick > 20 => since_stand = Some((1, 1)),
            None => {}
        }
    }
    let report = format!(
        "abandoned {abandoned:?}; (standing, of) since it first stood {since_stand:?}; {:?}; \
         order {:?}",
        meter.of_owner(BLUE),
        world.entities[&chaser].order_queue.front()
    );
    assert!(abandoned.is_empty(), "{report}");
    assert!(
        matches!(
            world.entities[&chaser].order_queue.front(),
            Some(UnitOrder::AttackTarget { .. })
        ),
        "{report}"
    );
    let (stood, of) = since_stand.ok_or_else(|| report.clone())?;
    assert!(stood * 100 >= of * 95, "{report}");
    Ok(())
}

/// The distance from `unit`'s edge to the pillar's, world units.
fn edge_to_pillar(world: &SimWorld, unit: EntityId) -> f64 {
    f64::from(
        (world.entities[&unit].position - at(40.0, 32.0))
            .length()
            .to_f32(),
    ) - 2.875
}

/// CE-8: in the corridor two short-ranged shooters fire at the pillar side by side and a third
/// queues behind them. One of the pair is killed at tick 150; the queued unit reaches range within
/// 200 ticks.
#[test]
fn a_queued_attacker_walks_up_when_the_way_opens() -> TestResult {
    let mut world = corridor()?;
    let front = spawn(&mut world, SHORT, BLUE, at(36.6, 31.45))?;
    let beside = spawn(&mut world, SHORT, BLUE, at(36.6, 32.55))?;
    let queued = spawn(&mut world, SHORT, BLUE, at(34.5, 32.0))?;
    let mut meter = BlockingMeter::new();
    let attack = UnitOrder::AttackMove {
        target: at(55.0, 32.0),
    };
    step(
        &mut world,
        &mut meter,
        order(&[front, beside, queued], attack),
    );
    while world.current_tick < 150 {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
    }
    assert!(
        edge_to_pillar(&world, queued) > 0.5 + 1e-4,
        "premise: the queued unit is out of range"
    );
    world.entities.get_mut(&front).ok_or("front")?.hp = SimScalar::ZERO;
    let mut reached = false;
    while world.current_tick < 350 && !reached {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        reached = edge_to_pillar(&world, queued) <= 0.5 + 1e-4;
    }
    assert!(
        reached,
        "still {} from the pillar",
        edge_to_pillar(&world, queued)
    );
    Ok(())
}

/// CE-9 (D-4 keeps `StarCraft` II's give-up for moves, S8, a guard): a plain `Move` along the
/// corridor into a spot two holding friends plug is given up with `NoProgress`, after the 250-tick
/// stall rule and not before.
#[test]
fn a_blocked_move_is_still_given_up() -> TestResult {
    let mut world = corridor()?;
    let holders = [
        spawn(&mut world, SHORT, BLUE, at(30.0, 31.45))?,
        spawn(&mut world, SHORT, BLUE, at(30.0, 32.55))?,
    ];
    let mover = spawn(&mut world, SHORT, BLUE, at(26.0, 32.0))?;
    let mut meter = BlockingMeter::new();
    let mut commands = order(&holders, UnitOrder::HoldPosition);
    commands.extend(order(
        &[mover],
        UnitOrder::Move {
            target: at(36.0, 32.0),
        },
    ));
    step(&mut world, &mut meter, commands);
    let mut given_up = None;
    while world.current_tick < 600 && given_up.is_none() {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        if world
            .route_outcomes()
            .iter()
            .any(|o| o.entity == mover && o.kind == RouteOutcomeKind::NoProgress)
        {
            given_up = Some(world.current_tick);
        }
    }
    let tick = given_up.ok_or_else(|| {
        format!(
            "the blocked move was never given up: mover at {:?}, memory {:?}, order {:?}, ",
            world.entities[&mover].position,
            world.entities[&mover].movement,
            world.entities[&mover].order_queue.front()
        )
    })?;
    assert!(tick > 250, "given up at tick {tick}, before the stall rule");
    assert!(
        world.entities[&mover].order_queue.is_empty()
            || matches!(
                world.entities[&mover].order_queue.front(),
                None | Some(UnitOrder::Idle)
            )
    );
    Ok(())
}

/// The walkers layout of `second_line_tests.rs` (its test 4): a line of five long-ranged shooters
/// fires at the pillar, and three rows of four short-ranged walkers behind it attack-move past.
/// Returns the world after the order's tick, the meter and the twelve walkers in row order.
fn walkers() -> Result<(SimWorld, BlockingMeter, Vec<EntityId>), Box<dyn std::error::Error>> {
    const GAP: f32 = 0.85;
    let mut world = scratch_world(GameMap::new(
        64,
        64,
        MapCell::default_ground(CliffLevel(0)),
    )?)?;
    spawn(&mut world, PILLAR, RED, at(40.0, 32.0))?;
    let mut army = Vec::new();
    for file in 0..5 {
        army.push(spawn(
            &mut world,
            SHOOTER,
            BLUE,
            at(27.5, 30.4 + 0.8 * file as f32),
        )?);
    }
    let mut walkers = Vec::new();
    for row in 0..3 {
        for file in 0..4 {
            let x = 25.0 - GAP * row as f32;
            let y = 30.8 + 0.8 * file as f32 + 0.4 * row as f32;
            walkers.push(spawn(&mut world, SHORT, BLUE, at(x, y))?);
        }
    }
    army.extend(&walkers);
    let mut meter = BlockingMeter::new();
    let attack = UnitOrder::AttackMove {
        target: at(60.0, 32.0),
    };
    step(&mut world, &mut meter, order(&army, attack));
    Ok((world, meter, walkers))
}

/// CE-13: walker 6 of the walkers layout (entity 12) starts in a pocket between two firing
/// friends; it finds its way out and reaches range by tick 300.
#[test]
fn a_unit_in_a_pocket_still_reaches_range() -> TestResult {
    let (mut world, mut meter, walkers) = walkers()?;
    let mut in_range_at = None;
    while world.current_tick < 300 && in_range_at.is_none() {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        if edge_to_pillar(&world, walkers[5]) <= 0.5 + 1e-4 {
            in_range_at = Some(world.current_tick);
        }
    }
    assert!(in_range_at.is_some());
    Ok(())
}

/// CE-14: ten long-ranged shooters in two rows attack-move past the pillar (the arc reproduction of
/// `second_line_tests.rs`); all of them are in range by tick 96, and over 300 ticks none reverses
/// or gives up.
#[test]
fn two_rows_of_shooters_form_their_arc() -> TestResult {
    let mut world = scratch_world(GameMap::new(
        64,
        64,
        MapCell::default_ground(CliffLevel(0)),
    )?)?;
    spawn(&mut world, PILLAR, RED, at(40.0, 32.0))?;
    let mut line = Vec::new();
    for row in 0..2 {
        for file in 0..5 {
            let x = 25.5 - 0.8 * row as f32;
            let y = 30.4 + 0.8 * file as f32 + 0.4 * row as f32;
            line.push(spawn(&mut world, SHOOTER, BLUE, at(x, y))?);
        }
    }
    let mut meter = BlockingMeter::new();
    let attack = UnitOrder::AttackMove {
        target: at(60.0, 32.0),
    };
    step(&mut world, &mut meter, order(&line, attack));
    let mut formed_at = None;
    while world.current_tick < 300 {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        if formed_at.is_none() && attackers_in_range(&world, BLUE) == (10, 10) {
            formed_at = Some(world.current_tick);
        }
    }
    let blue = meter.of_owner(BLUE);
    let report = format!("arc formed at {formed_at:?}; {blue:?}");
    assert!(formed_at.is_some_and(|tick| tick <= 96), "{report}");
    assert_eq!((blue.reversals, blue.stall_giveups), (0, 0), "{report}");
    Ok(())
}

/// Whether `unit` gave a move up (`NoProgress`) in the last tick.
fn gave_up(world: &SimWorld, unit: EntityId) -> bool {
    world
        .route_outcomes()
        .iter()
        .any(|o| o.entity == unit && o.kind == RouteOutcomeKind::NoProgress)
}

/// The same behind friends that shut the corridor because they fire at the pillar, which no route
/// knows of: the mover is idle in the end and can help them, where an attack-mover keeps its order
/// (Q0089).
#[test]
fn a_move_behind_firing_friends_is_given_up_and_an_attack_move_is_kept() -> TestResult {
    let target = at(50.0, 32.0);
    for (travel, ends) in [
        (UnitOrder::Move { target }, true),
        (UnitOrder::AttackMove { target }, false),
    ] {
        let mut world = corridor()?;
        for y in [31.45, 32.55] {
            spawn(&mut world, SHOOTER, BLUE, at(33.0, y))?;
        }
        let mover = spawn(&mut world, SHOOTER, BLUE, at(26.0, 32.0))?;
        let mut meter = BlockingMeter::new();
        step(&mut world, &mut meter, order(&[mover], travel));
        let mut given_up = false;
        while world.current_tick < 600 && !given_up {
            step(&mut world, &mut meter, Vec::new());
            given_up = gave_up(&world, mover);
        }
        assert_eq!(given_up, ends, "at tick {}", world.current_tick);
        assert_eq!(world.entities[&mover].order_queue.is_empty(), ends);
        assert!(world.current_tick > 250);
        // Idle units walk back to a place they were sent off; one that gave up has none to go to.
        let stood = world.entities[&mover].position;
        for _ in 0..200 {
            step(&mut world, &mut meter, Vec::new());
        }
        let moved = (world.entities[&mover].position - stood).length().to_f32();
        assert!(!ends || moved < 0.1, "walked {moved} after it gave up");
    }
    Ok(())
}

/// A unit in a queue that moves up now and then keeps its move, however long it stands between: two
/// friends that shut the corridor go on half a world unit every 200 ticks, for 2,000 ticks.
#[test]
fn a_move_in_a_queue_that_advances_is_kept() -> TestResult {
    let mut world = corridor()?;
    let mut front = 20.0;
    let rows = [31.45, 32.55];
    let holders = [
        spawn(&mut world, SHORT, BLUE, at(front, rows[0]))?,
        spawn(&mut world, SHORT, BLUE, at(front, rows[1]))?,
    ];
    let mover = spawn(&mut world, SHORT, BLUE, at(18.0, 32.0))?;
    let target = at(36.0, 32.0);
    let mut meter = BlockingMeter::new();
    let mut commands = order(&holders, UnitOrder::HoldPosition);
    commands.extend(order(&[mover], UnitOrder::Move { target }));
    step(&mut world, &mut meter, commands);
    let mut stood = 0;
    while world.current_tick < 2_000 {
        let mut commands = Vec::new();
        if world.current_tick % 200 == 0 {
            front += 0.5;
            for (&holder, row) in holders.iter().zip(rows) {
                let target = at(front, row);
                commands.extend(order(&[holder], UnitOrder::Move { target }));
            }
            commands.extend(
                order(&holders, UnitOrder::HoldPosition)
                    .into_iter()
                    .map(|command| PlayerCommand {
                        queue: true,
                        ..command
                    }),
            );
        }
        step(&mut world, &mut meter, commands);
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        assert!(!gave_up(&world, mover), "tick {}", world.current_tick);
        stood += u32::from(standing(&world, mover));
    }
    assert!(stood > 1_000, "premise: it mostly stands ({stood} ticks)");
    assert_eq!(
        world.entities[&mover].order_queue.front(),
        Some(&UnitOrder::Move { target })
    );
    Ok(())
}

/// A move whose way first leads away from the goal is kept and arrives: a wall 40 cells long
/// stands before a slow unit, which walks round its end for far longer than the patience.
/// Then the same with friends that fire in a line instead of the wall: no route knows them.
#[test]
fn a_move_that_must_go_round_is_kept() -> TestResult {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    for y in 12..64 {
        map.cell_mut(32, y)?.flags = CellFlags::empty();
    }
    let mut walled = scratch_world(map)?;
    let mover = spawn(&mut walled, SHORT, BLUE, at(30.0, 40.0))?;
    arrives(&mut walled, mover, at(35.0, 40.0), 250);

    let open = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut fight = scratch_world(open)?;
    for y in [23.0, 29.0, 35.0, 41.0] {
        spawn(&mut fight, PILLAR, RED, at(40.0, y))?;
    }
    for file in 0..24_u8 {
        let y = 23.0 + 0.76 * f32::from(file);
        spawn(&mut fight, SHOOTER, BLUE, at(33.0, y))?;
    }
    let mut meter = BlockingMeter::new();
    while fight.current_tick < 50 {
        step(&mut fight, &mut meter, Vec::new());
    }
    let mover = spawn(&mut fight, SHORT, BLUE, at(31.0, 32.0))?;
    arrives(&mut fight, mover, at(35.5, 32.0), 100);
    Ok(())
}

/// Orders `mover` to `target` and steps until its order ends: it must arrive within 1,500 ticks,
/// after at least `least`, and never give up.
fn arrives(world: &mut SimWorld, mover: EntityId, target: SimVec2, least: u64) {
    let mut meter = BlockingMeter::new();
    let start = world.current_tick;
    step(
        world,
        &mut meter,
        order(&[mover], UnitOrder::Move { target }),
    );
    while !world.entities[&mover].order_queue.is_empty() {
        let ticks = u64::from(world.current_tick - start);
        assert!(!gave_up(world, mover), "given up after {ticks} ticks");
        assert!(ticks < 1_500, "at {:?}", world.entities[&mover].position);
        step(world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
    }
    let ticks = u64::from(world.current_tick - start);
    assert!(!gave_up(world, mover), "given up after {ticks} ticks");
    assert!(ticks > least, "premise: a long way round ({ticks} ticks)");
    let left = (world.entities[&mover].position - target).length().to_f32();
    assert!(left < 0.5, "ended {left} from its goal");
}

/// A wall across the map at x 30..36 whose only gap, four cells wide, five friends on Hold Position
/// plug; 24 walkers in three rows, the columns 3 apart so that they reach the plug one after
/// another, sent through it by one command. Returns the world after that tick and the walkers.
fn plugged_gap() -> Result<(SimWorld, BlockingMeter, Vec<EntityId>), Box<dyn std::error::Error>> {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..64 {
        for x in 30..36 {
            if !(30..34).contains(&y) {
                map.cell_mut(x, y)?.flags = CellFlags::empty();
            }
        }
    }
    let mut world = scratch_world(map)?;
    let mut holders = Vec::new();
    for i in 0..5_u8 {
        let y = 30.375 + 0.8125 * f32::from(i);
        holders.push(spawn(&mut world, SHORT, BLUE, at(32.0, y))?);
    }
    let mut walkers = Vec::new();
    for column in 0..8_u8 {
        for row in 0..3_u8 {
            let spot = at(27.0 - 3.0 * f32::from(column), 31.0 + f32::from(row));
            walkers.push(spawn(&mut world, SHORT, BLUE, spot)?);
        }
    }
    let mut meter = BlockingMeter::new();
    let mut commands = order(&holders, UnitOrder::HoldPosition);
    commands.extend(order(
        &walkers,
        UnitOrder::Move {
            target: at(50.0, 32.0),
        },
    ));
    step(&mut world, &mut meter, commands);
    Ok((world, meter, walkers))
}

/// A group held up at a plugged gap ends its move together and then stands: the first to give up
/// counts as arrived, so the rest, held up like it, stop behind it and do not ask it for room.
/// (Measured at schema 108: the last order ends at tick 368 and no unit walks more than 1.41 world
/// units after its own ended. Without "gave up = arrived" the units give up one by one until tick
/// 1288, each stepping aside for those still pressing and walking back, up to 13.9 units, and the
/// press puts one walker through the plug.)
#[test]
fn a_group_at_a_plugged_gap_gives_up_together_and_stands() -> TestResult {
    let (mut world, mut meter, walkers) = plugged_gap()?;
    let place = |world: &SimWorld, unit: EntityId| {
        let p = world.entities[&unit].position;
        (f64::from(p.x.to_f32()), f64::from(p.y.to_f32()))
    };
    let mut last: Vec<(f64, f64)> = walkers.iter().map(|&u| place(&world, u)).collect();
    // Per walker: the tick its order ended and the path it has walked since, world units.
    let mut ended: Vec<Option<(u32, f64)>> = vec![None; walkers.len()];
    while world.current_tick < 700 {
        step(&mut world, &mut meter, Vec::new());
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        for (i, &unit) in walkers.iter().enumerate() {
            let now = place(&world, unit);
            let walked = (now.0 - last[i].0).hypot(now.1 - last[i].1);
            last[i] = now;
            assert!(now.0 < 32.0, "walker {i} passed the plug: {now:?}");
            let idle = matches!(
                world.entities[&unit].order_queue.front(),
                None | Some(UnitOrder::Idle)
            );
            match &mut ended[i] {
                Some((_, path)) => *path += walked,
                None if idle => ended[i] = Some((world.current_tick, 0.0)),
                None => {}
            }
        }
    }
    for (i, end) in ended.iter().enumerate() {
        let (tick, path) = end.ok_or_else(|| format!("walker {i} still has its order"))?;
        assert!(tick <= 450, "walker {i} kept its order until tick {tick}");
        assert!(
            path <= 3.0,
            "walker {i} walked {path:.2} after its order ended"
        );
    }
    Ok(())
}
