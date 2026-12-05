//! # Integration Test: 2,000-Tick Multi-Instance Determinism Checksum
//!
//! Verifies bit-for-bit lockstep determinism across two completely independent
//! [`SimWorld`] instances running a 2,000-tick battle simulation with identical commands.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown,
    clippy::too_many_lines
)]

use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder};

#[test]
fn test_2000_tick_multi_instance_lockstep_determinism() {
    let seed = 0xDEAD_BEEF_CAFE_BABE;

    let create_world = || {
        let default_cell = MapCell::default_ground(CliffLevel(0));
        let map = GameMap::new(64, 64, default_cell).expect("valid map");
        let mut world = sim_fixtures::world(map, seed);
        world
            .research_upgrade(PlayerId(0), "overclock_stim")
            .expect("invariant: overclock_stim is a shipped upgrade");

        let pulse_bot_id = world
            .catalog
            .id_by_slug("pulse_bot")
            .expect("pulse_bot in catalog");
        let rhino_beetle_id = world
            .catalog
            .id_by_slug("rhino_beetle")
            .expect("rhino_beetle in catalog");
        let psi_grey_id = world
            .catalog
            .id_by_slug("psi_grey")
            .expect("psi_grey in catalog");
        let railgun_crawler_id = world
            .catalog
            .id_by_slug("railgun_crawler")
            .expect("railgun_crawler in catalog");
        let foundry_core_id = world
            .catalog
            .id_by_slug("foundry_core_dome")
            .expect("foundry_core_dome in catalog");

        // Spawn 20 Blue units (Player 0)
        let blue = PlayerId(0);
        for i in 0..16i32 {
            let y_off = SimScalar::from_num(i * 2 - 15);
            let pos = SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(32) + y_off);
            let _ = world.spawn_unit(pulse_bot_id, blue, pos);
        }
        for i in 0..4i32 {
            let y_off = SimScalar::from_num(i * 4 - 6);
            let pos = SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(32) + y_off);
            let _ = world.spawn_unit(rhino_beetle_id, blue, pos);
        }

        // Spawn 20 Red units (Player 1)
        let red = PlayerId(1);
        for i in 0..16i32 {
            let y_off = SimScalar::from_num(i * 2 - 15);
            let pos = SimVec2::new(SimScalar::from_num(45), SimScalar::from_num(32) + y_off);
            let _ = world.spawn_unit(psi_grey_id, red, pos);
        }
        for i in 0..4i32 {
            let y_off = SimScalar::from_num(i * 4 - 6);
            let pos = SimVec2::new(SimScalar::from_num(48), SimScalar::from_num(32) + y_off);
            let _ = world.spawn_unit(railgun_crawler_id, red, pos);
        }

        // Spawn Bases
        let _ = world.spawn_structure(foundry_core_id, blue, 5, 5);
        let _ = world.spawn_structure(foundry_core_id, red, 54, 54);

        world
    };

    let mut world_a = create_world();
    let mut world_b = create_world();

    assert_eq!(
        world_a.last_checksum(),
        world_b.last_checksum(),
        "Initial state checksums must match identically"
    );

    // Pre-scripted player commands at specific ticks
    let build_scripted_bundle = |tick: u32| -> TickBundle {
        let mut commands = Vec::new();

        if tick == 10 {
            // Player 0 orders all mobile units to AttackMove East towards (45.0, 32.0)
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: (1..=20).map(sim_types::EntityId).collect(),
                order: UnitOrder::AttackMove {
                    target: SimVec2::new(SimScalar::from_num(45), SimScalar::from_num(32)),
                },
                queue: false,
            });
        } else if tick == 15 {
            // Player 1 orders all mobile units to AttackMove West towards (15.0, 32.0)
            commands.push(PlayerCommand {
                player_id: PlayerId(1),
                entities: (21..=40).map(sim_types::EntityId).collect(),
                order: UnitOrder::AttackMove {
                    target: SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(32)),
                },
                queue: false,
            });
        } else if tick == 75 {
            // Player 0 activates Stimpack on Marines
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: (1..=16).map(sim_types::EntityId).collect(),
                order: UnitOrder::UseStim,
                queue: false,
            });
        } else if tick == 250 {
            // Tactical retreat micro
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: (1..=20).map(sim_types::EntityId).collect(),
                order: UnitOrder::Move {
                    target: SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(32)),
                },
                queue: false,
            });
        } else if tick == 350 {
            // Counter-attack
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: (1..=20).map(sim_types::EntityId).collect(),
                order: UnitOrder::AttackMove {
                    target: SimVec2::new(SimScalar::from_num(50), SimScalar::from_num(32)),
                },
                queue: false,
            });
        }

        TickBundle {
            tick: Tick(tick),
            commands,
            state_checksum: None,
        }
    };

    // Execute 2,000 continuous simulation ticks
    for tick in 1..=2000 {
        let bundle = build_scripted_bundle(tick);

        let snap_a = world_a.step(&bundle);
        let snap_b = world_b.step(&bundle);

        assert_eq!(
            snap_a.checksum, snap_b.checksum,
            "Checksum desync detected at tick {tick}: world_a={:#X}, world_b={:#X}",
            snap_a.checksum, snap_b.checksum
        );

        if tick % 100 == 0 {
            assert_eq!(
                world_a.entities.len(),
                world_b.entities.len(),
                "Entity count mismatch at tick {tick}"
            );
        }
    }

    // Final comprehensive state verification at tick 2,000
    assert_eq!(world_a.entities.len(), world_b.entities.len());
    for (id, ent_a) in &world_a.entities {
        let ent_b = world_b
            .entities
            .get(id)
            .expect("entity must exist in both worlds");
        assert_eq!(
            ent_a.position, ent_b.position,
            "Position mismatch for entity {:?}",
            id
        );
        assert_eq!(
            ent_a.velocity, ent_b.velocity,
            "Velocity mismatch for entity {:?}",
            id
        );
        assert_eq!(
            ent_a.heading, ent_b.heading,
            "Heading mismatch for entity {:?}",
            id
        );
        assert_eq!(
            ent_a.turret_angle, ent_b.turret_angle,
            "Turret angle mismatch for entity {:?}",
            id
        );
        assert_eq!(ent_a.hp, ent_b.hp, "HP mismatch for entity {:?}", id);
        assert_eq!(
            ent_a.shields, ent_b.shields,
            "Shields mismatch for entity {:?}",
            id
        );
        assert_eq!(
            ent_a.weapon_phase, ent_b.weapon_phase,
            "Weapon phase mismatch for entity {:?}",
            id
        );
    }
}

/// Plan `2026-12-02-morphs-larva-warpin-power` WP7: a larva world (two Hatchery analogues
/// filled with larva, a Queen analogue injecting each, eggs ordered and hatching, larva
/// wandering on the world's generator) runs in lockstep in two independent worlds, under each of
/// two command orders within the first tick's bundle: eggs first then injects, and injects first
/// then eggs. Within an order the two worlds agree on every tick's checksum and every entity's
/// larva state; and the two orders end in the same state, as an egg and an inject given in one
/// tick touch different entities and commute.
#[test]
fn a_larva_world_runs_in_lockstep_under_two_command_orders() {
    let analogue = |world: &sim_core::SimWorld, name: &str| {
        world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.sc2_analogue()
                    .and_then(|a| a.split(" (").next())
                    .is_some_and(|a| a == name)
            })
            .map(|arch| arch.unit_type_id)
            .expect("invariant: the shipped catalog has the analogue")
    };
    let create_world = || {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0))).expect("valid map");
        let mut world = sim_fixtures::world(map, 0x1A2B_3C4D);
        world.player_resources[sim_types::PlayerSlot::ALL[0]].minerals = 5_000;
        let hatchery = analogue(&world, "Hatchery");
        let queen = analogue(&world, "Queen");
        let overlord = analogue(&world, "Overlord");
        let mut spawners = Vec::new();
        let mut queens = Vec::new();
        for x in [10_u32, 40] {
            let id = world
                .spawn_structure(hatchery, PlayerId(0), x, 30)
                .expect("a spawner");
            for _ in 0..8 {
                world.spawn_larva(id).expect("no corruption");
            }
            let at = SimVec2::new(SimScalar::from_num(x + 2), SimScalar::from_num(37));
            let q = world.spawn_unit(queen, PlayerId(0), at).expect("a queen");
            world.entities.get_mut(&q).expect("the queen").energy = SimScalar::from_num(50);
            world
                .spawn_unit(overlord, PlayerId(0), at + SimVec2::from_i32(0, 3))
                .expect("supply");
            spawners.push(id);
            queens.push(q);
        }
        (world, spawners, queens)
    };
    let run = |eggs_first: bool| {
        let (mut a, spawners, queens) = create_world();
        let (mut b, _, _) = create_world();
        let drone = analogue(&a, "Drone");
        let inject = a
            .catalog
            .get(analogue(&a, "Queen"))
            .expect("the queen row")
            .abilities
            .iter()
            .position(|ability| ability.name == "Inject Larva")
            .and_then(|i| u8::try_from(i).ok())
            .expect("the inject");
        let mut eggs = Vec::new();
        let mut injects = Vec::new();
        for (index, (&spawner, &queen)) in spawners.iter().zip(&queens).enumerate() {
            for _ in 0..=index {
                eggs.push(PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![spawner],
                    order: UnitOrder::Produce { unit_type: drone },
                    queue: false,
                });
            }
            injects.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![queen],
                order: UnitOrder::CastAbility {
                    ability_index: inject,
                    target_pos: None,
                    target_entity: Some(spawner),
                },
                queue: false,
            });
        }
        let mut commands = if eggs_first {
            [eggs, injects].concat()
        } else {
            [injects, eggs].concat()
        };
        for tick in 1..=1_200_u32 {
            let bundle = TickBundle {
                tick: Tick(tick),
                commands: std::mem::take(&mut commands),
                state_checksum: None,
            };
            a.step(&bundle);
            b.step(&bundle);
            assert_eq!(a.compute_checksum(), b.compute_checksum(), "tick {tick}");
        }
        assert_eq!(a.diagnostics(), []);
        for (id, entity) in &a.entities {
            let other = &b.entities[id];
            assert_eq!(entity.larva(), other.larva(), "{id:?}");
            assert_eq!(entity.larva_of(), other.larva_of(), "{id:?}");
            assert_eq!(entity.position, other.position, "{id:?}");
        }
        a.compute_checksum()
    };
    assert_eq!(run(true), run(false), "the two orders commute");
}

/// Plan `2026-12-05-half-unit-supply` WP2: eggs of the Zergling pair, ordered from two spawners
/// in either order, hatch their pairs identically in two worlds at every tick, and the two
/// orders end equal.
#[test]
fn zergling_pairs_hatch_in_lockstep_under_two_command_orders() {
    let analogue = |world: &sim_core::SimWorld, name: &str| {
        world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.sc2_analogue()
                    .and_then(|a| a.split(" (").next())
                    .is_some_and(|a| a == name)
            })
            .map(|arch| arch.unit_type_id)
            .expect("invariant: the shipped catalog has the analogue")
    };
    let create_world = || {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0))).expect("valid map");
        let mut world = sim_fixtures::world(map, 0x0B5E_55ED);
        world.player_resources[sim_types::PlayerSlot::ALL[0]].minerals = 5_000;
        let hatchery = analogue(&world, "Hatchery");
        let pool = analogue(&world, "Spawning Pool");
        let overlord = analogue(&world, "Overlord");
        world
            .spawn_structure(pool, PlayerId(0), 28, 50)
            .expect("a pool");
        let mut spawners = Vec::new();
        for x in [10_u32, 40] {
            let id = world
                .spawn_structure(hatchery, PlayerId(0), x, 30)
                .expect("a spawner");
            for _ in 0..3 {
                world.spawn_larva(id).expect("no corruption");
            }
            let at = SimVec2::new(SimScalar::from_num(x + 2), SimScalar::from_num(40));
            world.spawn_unit(overlord, PlayerId(0), at).expect("supply");
            spawners.push(id);
        }
        (world, spawners)
    };
    let run = |forward: bool| {
        let (mut a, spawners) = create_world();
        let (mut b, _) = create_world();
        let zergling = analogue(&a, "Zergling");
        let mut eggs: Vec<PlayerCommand> = spawners
            .iter()
            .flat_map(|&spawner| {
                std::iter::repeat_n(
                    PlayerCommand {
                        player_id: PlayerId(0),
                        entities: vec![spawner],
                        order: UnitOrder::Produce {
                            unit_type: zergling,
                        },
                        queue: false,
                    },
                    3,
                )
            })
            .collect();
        if !forward {
            eggs.reverse();
        }
        let mut commands = eggs;
        for tick in 1..=500_u32 {
            let bundle = TickBundle {
                tick: Tick(tick),
                commands: std::mem::take(&mut commands),
                state_checksum: None,
            };
            a.step(&bundle);
            b.step(&bundle);
            assert_eq!(a.compute_checksum(), b.compute_checksum(), "tick {tick}");
        }
        assert_eq!(a.diagnostics(), []);
        let pairs = a
            .entities
            .values()
            .filter(|e| e.unit_type_id == zergling)
            .count();
        assert_eq!(pairs, 12, "six eggs, two each");
        a.compute_checksum()
    };
    assert_eq!(run(true), run(false), "the two orders commute");
}
