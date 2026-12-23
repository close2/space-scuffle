//! # Integration Test: Friendly Push Priority vs. Hold Position & Enemy Hard-Blocking
//!
//! Verifies:
//! 1. A rear mover never shoves an engaged friend of its own priority, and a heavier unit of a
//!    higher one gets past an attacking line.
//! 2. Friendly unit on `HoldPosition` acts as an immovable obstacle.
//! 3. Enemy unit hard-blocks with reciprocal rigid collision.
//! 4. A unit turning in place before it moves (`turn_before_move`, plan
//!    `2026-11-05-turn-before-move`) is pushed like a standing unit, and the push neither waits
//!    for its facing nor changes its heading.
//! 5. A push is not gated by facing: an idle `turn_before_move` unit is displaced sideways.
//! 6. A wind-up whose target was killed does not anchor its unit on the next tick (plan `2026-11-25-wind-up-and-hold-facing` A-6, B-207): the swing has
//!    ended before the movement phase, so a moving friend pushes the unit like an idle one.
//!
//! Tests 4 and 5 use scratch archetypes written in this file, so a rebalance of the shipped
//! catalog cannot break them; the others read the shipped catalog.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown,
    clippy::too_many_lines
)]

use sim_core::catalog::UnitCatalog;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, SimAngle, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
    UnitTypeId,
};

/// The scratch unit that turns before it moves: push priority 10, 20.16° per tick.
const PIVOT: &str = "push_pivot";
/// The scratch unit that pushes it: push priority 50, turns at 180° per tick.
const PUSHER: &str = "push_pusher";

/// One unarmed scratch unit, radius 0.5 and speed 0.15, in the catalog's RON form.
fn scratch_unit(
    slug: &str,
    id: u16,
    turn_rate: f32,
    priority: u8,
    turn_before_move: bool,
) -> String {
    format!(
        r#"(
            slug: "{slug}",
            unit_type_id: {id},
            faction: "automaton_directorate",
            display_name: "{slug}",
            lore: "Scratch archetype of push_priority_tests.rs.",
            sc2_analogue: "None",
            showcase_hero: false,
            showcase_order: None,
            shape: UnitSphere,
            silhouette: LightProngs,
            mover_type: Ground,
            attributes: (bits: 1),
            max_hp: 100.0,
            max_shields: 0.0,
            max_energy: 0.0,
            start_energy: 0.0,
            life_armor: 0.0,
            shield_armor: 0.0,
            hp_regen_per_tick: 0.0,
            shield_regen_per_tick: 0.0,
            energy_regen_per_tick: 0.0,
            max_speed: 0.15,
            acceleration: 0.15,
            deceleration: 0.15,
            turn_rate_deg_per_tick: {turn_rate:.2},
            turn_before_move: {turn_before_move},
            collision_radius: 0.5,
            separation_radius: 0.5,
            push_priority: {priority},
            sight_radius: 8.0,
            scan_range: 8.0,
            attack_target_priority: 20,
            primary_weapon: Either,
            acquire_tie_break: Closest,
            mineral_cost: 50,
            gas_cost: 0,
            supply_cost: 1,
            supply_provided: 0,
            cargo_size: 1,
            build_time_ticks: 100,
            weapon: None,
        )"#
    )
}

/// A flat world with the two scratch archetypes, a pivot and a pusher of player 0 at the given
/// points (world units). The pivot spawns facing +x.
fn pivot_and_pusher(
    pivot_at: (f32, f32),
    pusher_at: (f32, f32),
) -> Result<(SimWorld, EntityId, EntityId), Box<dyn std::error::Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0x7777_8888);
    let units = format!(
        "(units: [{}, {}])",
        scratch_unit(PIVOT, 1, 20.16, 10, true),
        scratch_unit(PUSHER, 2, 180.0, 50, false),
    );
    world.catalog = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &units)?;
    let at = |(x, y): (f32, f32)| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    let pivot_type = world.catalog.id_by_slug(PIVOT).ok_or("pivot")?;
    let pusher_type = world.catalog.id_by_slug(PUSHER).ok_or("pusher")?;
    let pivot = world.spawn_unit(pivot_type, PlayerId(0), at(pivot_at))?;
    let pusher = world.spawn_unit(pusher_type, PlayerId(0), at(pusher_at))?;
    Ok((world, pivot, pusher))
}

/// A move order for `unit` of player 0 to (`x`, `y`), world units.
fn move_command(unit: EntityId, x: i32, y: i32) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y)),
        },
        queue: false,
    }
}

#[test]
fn a_unit_turning_in_place_is_pushed_like_a_standing_unit() -> Result<(), Box<dyn std::error::Error>>
{
    // The pivot faces +x and is ordered west, so it turns in place; the pusher walks east into it.
    let (mut world, pivot, pusher) = pivot_and_pusher((10.9, 10.2), (10.0, 10.0))?;
    let rate = world
        .catalog
        .get(world.catalog.id_by_slug(PIVOT).ok_or("pivot")?)?
        .default_locomotion
        .turn_rate
        .raw();
    let start = world.entities.get(&pivot).ok_or("pivot")?.position;
    world.step(&TickBundle {
        tick: Tick(0),
        commands: vec![move_command(pivot, 2, 10), move_command(pusher, 30, 10)],
        state_checksum: None,
    });
    let after = world.entities.get(&pivot).ok_or("pivot")?;
    assert_ne!(after.position, start, "the turning pivot is pushed");
    assert_eq!(
        SimAngle::ZERO.diff(after.heading).unsigned_abs(),
        rate,
        "a push does not change the turn in place"
    );
    assert_eq!(
        after.order_queue.front(),
        Some(&UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(2), SimScalar::from_num(10)),
        })
    );
    Ok(())
}

#[test]
fn a_push_is_not_gated_by_facing() -> Result<(), Box<dyn std::error::Error>> {
    // The idle pivot faces +x; the pusher walks north into it.
    let (mut world, pivot, pusher) = pivot_and_pusher((10.2, 10.9), (10.0, 10.0))?;
    let start = world.entities.get(&pivot).ok_or("pivot")?.position;
    world.step(&TickBundle {
        tick: Tick(0),
        commands: vec![move_command(pusher, 10, 30)],
        state_checksum: None,
    });
    let after = world.entities.get(&pivot).ok_or("pivot")?;
    assert_ne!(after.position, start, "the idle pivot is pushed");
    assert_eq!(after.heading, SimAngle::ZERO, "a push never turns the hull");
    Ok(())
}

#[test]
fn test_hold_position_friendly_hard_blocks() {
    let default_cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, default_cell).expect("valid map");
    let mut world = sim_fixtures::world(map, 0x3333_4444);

    let player = PlayerId(0);
    let pulse_bot_id = world
        .catalog
        .id_by_slug("pulse_bot")
        .expect("pulse_bot in catalog");
    let marine_a = world
        .spawn_unit(
            pulse_bot_id,
            player,
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10)),
        )
        .expect("spawn marine a");
    let marine_b = world
        .spawn_unit(
            pulse_bot_id,
            player,
            SimVec2::new(SimScalar::from_num(10.5), SimScalar::from_num(10)),
        )
        .expect("spawn marine b (holding)");

    // Anchor Marine B on Hold Position
    {
        let ent_b = world.entities.get_mut(&marine_b).expect("marine b exists");
        ent_b
            .issue_order(UnitOrder::HoldPosition, false)
            .expect("valid authored fixture order or buff");
    }

    let initial_pos_b = world.entities.get(&marine_b).expect("b exists").position;

    // Marine A attempts to move through Marine B towards East
    let move_cmd = PlayerCommand {
        player_id: player,
        entities: vec![marine_a],
        order: UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(20), SimScalar::from_num(10)),
        },
        queue: false,
    };
    let bundle = TickBundle {
        tick: Tick(0),
        commands: vec![move_cmd],
        state_checksum: None,
    };

    world.step(&bundle);

    let ent_b = world.entities.get(&marine_b).expect("marine b exists");
    // HoldPosition Marine B must NOT have moved at all
    assert_eq!(
        ent_b.position, initial_pos_b,
        "Friendly unit on HoldPosition must never be displaced by moving allies"
    );
}

#[test]
fn test_enemy_unit_hard_collision_reciprocal() {
    let default_cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, default_cell).expect("valid map");
    let mut world = sim_fixtures::world(map, 0x5555_6666);

    let blue = PlayerId(0);
    let red = PlayerId(1);

    let pulse_bot_id = world
        .catalog
        .id_by_slug("pulse_bot")
        .expect("pulse_bot in catalog");
    let psi_grey_id = world
        .catalog
        .id_by_slug("psi_grey")
        .expect("psi_grey in catalog");

    let marine_a = world
        .spawn_unit(
            pulse_bot_id,
            blue,
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10)),
        )
        .expect("spawn marine a");
    let zealot_b = world
        .spawn_unit(
            psi_grey_id,
            red,
            SimVec2::new(SimScalar::from_num(10.5), SimScalar::from_num(10)),
        )
        .expect("spawn enemy zealot b");

    let move_cmd = PlayerCommand {
        player_id: blue,
        entities: vec![marine_a],
        order: UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(20), SimScalar::from_num(10)),
        },
        queue: false,
    };
    let bundle = TickBundle {
        tick: Tick(0),
        commands: vec![move_cmd],
        state_checksum: None,
    };

    world.step(&bundle);

    let ent_a = world.entities.get(&marine_a).expect("marine a exists");
    let ent_b = world.entities.get(&zealot_b).expect("zealot b exists");

    // Distance between marine and enemy zealot must maintain at least combined radius
    let dist = ent_a.position.distance(ent_b.position);
    let combined = SimScalar::from_num(0.375) + SimScalar::from_num(0.5); // 0.875

    assert!(
        dist >= combined - SimScalar::from_num(0.01),
        "Enemy units must hard-block and maintain collision boundary, dist={}, combined={}",
        dist,
        combined
    );
}

/// The position, after one tick, of an idle friend overlapped by a unit walking east; with `stale_swing` the friend is in a wind-up against an enemy killed and
/// reaped on the tick before (plan `2026-11-25-wind-up-and-hold-facing` A-6).
fn pushed_friend_at(stale_swing: bool) -> SimVec2 {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0))).expect("valid map");
    let mut world = sim_fixtures::world(map, 0x1111_2222);
    let kind = world
        .catalog
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.max_speed > SimScalar::ZERO
                && archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && archetype
                    .weapon_against(sim_types::MoverType::Ground, None)
                    .is_some()
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .expect("the shipped catalog has a mobile armed ground unit")
        .unit_type_id;
    let at = |x: f32, y: f32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    let walker = world
        .spawn_unit(kind, PlayerId(0), at(10.0, 10.0))
        .expect("walker");
    let friend = world
        .spawn_unit(kind, PlayerId(0), at(10.5, 10.0))
        .expect("friend");
    world
        .spawn_unit(kind, PlayerId(1), at(60.0, 60.0))
        .expect("anchor");
    let victim = world
        .spawn_unit(kind, PlayerId(1), at(40.0, 50.0))
        .expect("victim");
    world.entities.get_mut(&victim).expect("victim").hp = SimScalar::ZERO;
    world.reap_dead_and_emit_shatter();
    if stale_swing {
        world
            .entities
            .get_mut(&friend)
            .expect("friend")
            .weapon_phase = sim_core::WeaponPhase::Windup {
            target_id: victim,
            remaining_ticks: 6,
        };
    }
    world.step(&TickBundle {
        tick: Tick(0),
        commands: vec![move_command(walker, 20, 10)],
        state_checksum: None,
    });
    world.entities[&friend].position
}

/// A-6 of plan `2026-11-25-wind-up-and-hold-facing` (D-1, B-207): a
/// unit whose wind-up target was killed on the tick before is not anchored by its swing: a
/// moving friend displaces it exactly as it displaces a unit that never started the swing.
#[test]
fn a_lost_swing_does_not_anchor_its_unit() {
    let control = pushed_friend_at(false);
    assert_ne!(
        control,
        SimVec2::new(SimScalar::from_num(10.5), SimScalar::from_num(10)),
        "premise: an idle friend is pushed aside"
    );
    assert_eq!(pushed_friend_at(true), control);
}

/// A flat world, the smallest-id ranged ground shooter and a large ground unit of its catalog, both
/// with life enough to outlast the scene.
fn firing_line_world(
    seed: u64,
) -> Result<(SimWorld, UnitTypeId, UnitTypeId), Box<dyn std::error::Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, seed);
    let shooter_type = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Ground
                && a.collision_class.is_none()
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.weapon_against(sim_types::MoverType::Ground, None)
                    .is_some_and(|w| !w.melee && w.max_range >= SimScalar::from_num(4))
        })
        .expect("ranged ground shooter in catalog")
        .unit_type_id;
    let heavy_type = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Ground
                && a.collision_class.is_none()
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.collision_radius >= SimScalar::from_num(0.75)
        })
        .expect("large ground unit in catalog")
        .unit_type_id;
    for ty in [shooter_type, heavy_type] {
        world.catalog.get_mut(ty)?.max_hp = SimScalar::from_num(5000);
    }
    Ok((world, shooter_type, heavy_type))
}

/// A point, world units.
fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A rear attacker of the shipped, equal priority wraps round an engaged friend without shoving it.
#[test]
fn a_rear_attacker_never_shoves_an_engaged_friend() -> Result<(), Box<dyn std::error::Error>> {
    let (mut world, shooter_type, heavy_type) = firing_line_world(0x2026_1128)?;
    let target = world
        .spawn_unit(heavy_type, PlayerId(1), at(18.0, 20.0))
        .expect("target");
    world.entities.get_mut(&target).expect("target").hp = SimScalar::from_num(5000);
    world
        .entities
        .get_mut(&target)
        .expect("target")
        .is_holding_position = true;

    let front_shooter = world
        .spawn_unit(shooter_type, PlayerId(0), at(13.5, 20.0))
        .expect("front");
    world.entities.get_mut(&front_shooter).expect("front").hp = SimScalar::from_num(5000);
    let rear_mover = world
        .spawn_unit(shooter_type, PlayerId(0), at(11.0, 20.0))
        .expect("rear");
    world.entities.get_mut(&rear_mover).expect("rear").hp = SimScalar::from_num(5000);
    world.step(&TickBundle {
        tick: Tick(0),
        commands: vec![
            PlayerCommand {
                player_id: PlayerId(1),
                entities: vec![target],
                order: UnitOrder::HoldPosition,
                queue: false,
            },
            PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![front_shooter, rear_mover],
                order: UnitOrder::AttackMove {
                    target: at(18.0, 20.0),
                },
                queue: false,
            },
        ],
        state_checksum: None,
    });
    let engaged_pos = world.entities[&front_shooter].position;
    for t in 1..45 {
        world.step(&TickBundle {
            tick: Tick(t),
            commands: vec![],
            state_checksum: None,
        });
        assert!(
            world.diagnostics().is_empty(),
            "unexpected diagnostics: {:?}",
            world.diagnostics()
        );
    }
    assert_eq!(
        world.entities[&front_shooter].position, engaged_pos,
        "equal-priority rear mover never shoves engaged front shooter"
    );
    Ok(())
}

/// A heavy unit of push priority 20 gets past a line of attacking friends of priority 10.
#[test]
fn a_higher_push_priority_gets_past_an_attacking_line() -> Result<(), Box<dyn std::error::Error>> {
    let (mut world, shooter_type, heavy_type) = firing_line_world(0x2026_1129)?;
    world
        .catalog
        .get_mut(heavy_type)
        .expect("heavy ground unit")
        .push_priority = 20;
    let enemy2 = world
        .spawn_unit(heavy_type, PlayerId(1), at(22.0, 20.0))
        .expect("enemy");
    world.entities.get_mut(&enemy2).expect("enemy").hp = SimScalar::from_num(9000);
    let mut line = Vec::new();
    for k in -2_i16..=2 {
        let s_id = world
            .spawn_unit(
                shooter_type,
                PlayerId(0),
                at(16.5, 20.0 + f32::from(k) * 0.8),
            )
            .expect("line shooter");
        world.entities.get_mut(&s_id).expect("line shooter").hp = SimScalar::from_num(5000);
        line.push(s_id);
    }
    let heavy = world
        .spawn_unit(heavy_type, PlayerId(0), at(13.5, 20.0))
        .expect("heavy");
    world.entities.get_mut(&heavy).expect("heavy").hp = SimScalar::from_num(5000);
    let mut cmds = vec![
        PlayerCommand {
            player_id: PlayerId(1),
            entities: vec![enemy2],
            order: UnitOrder::HoldPosition,
            queue: false,
        },
        PlayerCommand {
            player_id: PlayerId(0),
            entities: line,
            order: UnitOrder::AttackMove {
                target: at(22.0, 20.0),
            },
            queue: false,
        },
        move_command(heavy, 19, 20),
    ];
    for t in 0..55 {
        world.step(&TickBundle {
            tick: Tick(t),
            commands: std::mem::take(&mut cmds),
            state_checksum: None,
        });
        assert!(
            world.diagnostics().is_empty(),
            "unexpected diagnostics: {:?}",
            world.diagnostics()
        );
    }
    assert!(
        world.entities[&heavy].position.x > SimScalar::from_num(17.8),
        "push_priority 20 heavy plowed past attacking push_priority 10 line: {:?}",
        world.entities[&heavy].position
    );
    Ok(())
}
