//! The clean-room pipeline skeleton (plan `2026-12-20-cleanroom-movement` WP-C2, §8).
//!
//! # Responsibility
//! Pins, through the public world API, what the skeleton promises (WP-C2, as built on by
//! WP-C5):
//! - a world that selects `Cleanroom` walks its ordered units to their goals through the
//!   clean-room layers and reports no clean-room diagnostic; an air mover, refused as
//!   `CleanroomError::Unsupported` until WP-C6b, now flies straight to its goal on its own layer
//!   (plan Amendment 18) and reports none either;
//! - the previous-tick snapshot holds every colliding unit, in ascending id, with the fields
//!   neighbours read;
//! - of two standing enemies set on one another, the one that came last backs out and the one that
//!   stood there is never moved, whichever has the higher id (owner answer Q0265);
//! - every unit is created with the default clean-room memory, and the memory is part of the
//!   world checksum (one changed field changes it);
//! - a world whose movement was prepared ahead of its first tick ticks like one that was not;
//! - a world under the shipped pipeline reports no clean-room diagnostic.
//!
//! # How it fits
//! The byte layout of the memory's encoding is pinned by the unit tests of
//! `checksum/encoding.rs`.
//!
//! # Invariants
//! - Orders go through `PlayerCommand` only; memory is set directly only to prove it is hashed.

use sim_core::catalog::{ContactRules, MovementPipeline};
use sim_core::movement::cleanroom::memory::{CleanroomMemory, CleanroomMode};
use sim_core::movement::cleanroom::snapshot::CleanroomSnapshot;
use sim_core::movement::cleanroom::CleanroomError;
use sim_core::movement::MovementInvariant;
use sim_core::scenario::ScenarioManifest;
use sim_core::{SimWorld, SimulationDiagnostic, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell, MapFile};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

/// The armed mobile ground archetype with the smallest terrain radius (lowest identity on a
/// tie), as the open-corner tests pick it.
fn walker(world: &SimWorld) -> TestResult<UnitArchetype> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.weapon_against(MoverType::Ground, None).is_some()
        })
        .min_by_key(|a| (a.default_locomotion.terrain_radius, a.unit_type_id))
        .cloned()
        .ok_or("a mobile ground archetype")?)
}

/// A flat 32 × 32 world under `pipeline`, with two walkers of player 0 and one of player 1.
fn world_under(pipeline: MovementPipeline) -> TestResult<(SimWorld, Vec<EntityId>)> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0xC1EA_2002);
    let rules = world.catalog.movement_rules();
    world
        .catalog
        .set_movement_rules(rules.with_contact(ContactRules {
            pipeline,
            ..rules.contact()
        })?);
    let kind = walker(&world)?.unit_type_id;
    let ids = vec![
        world.spawn_unit(kind, PlayerId(0), at(8, 8))?,
        world.spawn_unit(kind, PlayerId(0), at(10, 8))?,
        world.spawn_unit(kind, PlayerId(1), at(24, 24))?,
    ];
    Ok((world, ids))
}

fn tick(world: &mut SimWorld, tick: u32, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
}

fn cleanroom_errors(world: &SimWorld) -> Vec<CleanroomError> {
    world
        .diagnostics()
        .iter()
        .filter_map(|diagnostic| match diagnostic {
            SimulationDiagnostic::MovementInvariant {
                source: MovementInvariant::Cleanroom(error),
                ..
            } => Some(error.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_cleanroom_tick_walks_ordered_units_to_their_goal_without_diagnostics() -> TestResult {
    let (mut world, ids) = world_under(MovementPipeline::Cleanroom)?;
    let order = PlayerCommand {
        player_id: PlayerId(0),
        entities: ids[..2].to_vec(),
        order: UnitOrder::Move { target: at(20, 20) },
        queue: false,
    };
    for t in 0..300 {
        let commands = if t == 0 {
            vec![order.clone()]
        } else {
            Vec::new()
        };
        tick(&mut world, t, commands);
        assert_eq!(
            cleanroom_errors(&world),
            Vec::<CleanroomError>::new(),
            "tick {t}"
        );
    }
    for id in &ids[..2] {
        let entity = world.entities.get(id).ok_or("alive")?;
        assert!(
            entity.order_queue.is_empty(),
            "{id:?} arrived and ended its order"
        );
        let left = (entity.position - at(20, 20)).length();
        assert!(
            left < SimScalar::from_i32(3),
            "{id:?} stands near the goal: {left:?}"
        );
        assert!(entity.cleanroom.arrived);
    }
    Ok(())
}

#[test]
fn a_standing_unit_is_not_moved_by_an_enemy_put_on_top_of_it_later() -> TestResult {
    for later in [0, 1] {
        // One unit per player, standing apart since the first tick; at tick 5 one of them is put
        // half a radius from the other, as an unloading or a teleport would.
        let (mut world, ids) = world_under(MovementPipeline::Cleanroom)?;
        let pair = [ids[0], ids[2]];
        world.entities.remove(&ids[1]);
        for t in 0..5 {
            tick(&mut world, t, Vec::new());
        }
        let (stood, came) = (pair[1 - later], pair[later]);
        let before = world.entities.get(&stood).ok_or("alive")?.position;
        let radius = walker(&world)?.collision_radius;
        let half = radius.saturating_mul(SimScalar::HALF);
        let beside = before + SimVec2::new(half, SimScalar::ZERO);
        world.entities.get_mut(&came).ok_or("alive")?.position = beside;
        for t in 5..8 {
            tick(&mut world, t, Vec::new());
            let position = world.entities.get(&stood).ok_or("alive")?.position;
            assert_eq!(position, before, "tick {t}: {stood:?} stood there first");
        }
        let gap = (world.entities.get(&came).ok_or("alive")?.position - before).length();
        let clear = radius + radius - SimScalar::from_raw(1 << 24);
        assert!(gap >= clear, "{came:?} backed out fully: {gap:?}");
        assert_eq!(cleanroom_errors(&world), Vec::<CleanroomError>::new());
    }
    Ok(())
}

#[test]
fn an_air_mover_flies_straight_to_its_goal_and_reports_nothing() -> TestResult {
    let (mut world, _) = world_under(MovementPipeline::Cleanroom)?;
    // An air mover: refused until WP-C6b, built on its own layer by plan Amendment 18.
    let flyer = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Air
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .min_by_key(|a| a.unit_type_id)
        .map(|a| a.unit_type_id)
        .ok_or("a mobile air archetype")?;
    let id = world.spawn_unit(flyer, PlayerId(0), at(16, 16))?;
    let order = PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![id],
        order: UnitOrder::Move { target: at(4, 4) },
        queue: false,
    };
    for t in 0..400 {
        let commands = if t == 0 {
            vec![order.clone()]
        } else {
            Vec::new()
        };
        tick(&mut world, t, commands);
        assert_eq!(
            cleanroom_errors(&world),
            Vec::<CleanroomError>::new(),
            "tick {t}"
        );
    }
    let entity = world.entities.get(&id).ok_or("alive")?;
    assert!(entity.order_queue.is_empty(), "the flyer arrived");
    assert!((entity.position - at(4, 4)).length() < SimScalar::ONE);
    Ok(())
}

#[test]
fn the_shipped_pipeline_reports_no_cleanroom_error_and_still_moves() -> TestResult {
    let (mut world, ids) = world_under(MovementPipeline::Horizon)?;
    let start = world.entities.get(&ids[0]).ok_or("spawned")?.position;
    let order = PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![ids[0]],
        order: UnitOrder::Move { target: at(20, 8) },
        queue: false,
    };
    tick(&mut world, 0, vec![order]);
    for t in 1..40 {
        tick(&mut world, t, Vec::new());
        assert_eq!(
            cleanroom_errors(&world),
            Vec::<CleanroomError>::new(),
            "tick {t}"
        );
    }
    let entity = world.entities.get(&ids[0]).ok_or("alive")?;
    assert_ne!(entity.position, start, "Horizon walks as before");
    assert_eq!(entity.cleanroom, CleanroomMemory::default(), "untouched");
    Ok(())
}

#[test]
fn the_snapshot_holds_every_colliding_unit_in_id_order() -> TestResult {
    let (mut world, ids) = world_under(MovementPipeline::Cleanroom)?;
    let archetype = walker(&world)?;
    let marked = world.entities.get_mut(&ids[1]).ok_or("spawned")?;
    marked.cleanroom.mode = CleanroomMode::Attack;
    marked.cleanroom.want_speed = SimScalar::HALF;
    let mut snapshot = CleanroomSnapshot::default();
    let mut faults = Vec::new();
    snapshot.rebuild(&world, &mut faults);
    let seen: Vec<EntityId> = snapshot.bodies().iter().map(|b| b.id).collect();
    assert_eq!(seen, ids);
    let body = snapshot.body(ids[1]).ok_or("in the snapshot")?;
    assert_eq!(body.owner, PlayerId(0));
    assert_eq!(body.position, at(10, 8));
    assert_eq!(body.radius, archetype.collision_radius);
    assert_eq!(body.push_priority, archetype.push_priority);
    assert_eq!(body.mode, CleanroomMode::Attack);
    assert_eq!(body.want_speed, SimScalar::HALF);
    assert!(!body.immovable);
    assert_eq!(snapshot.body(ids[2]).map(|b| b.owner), Some(PlayerId(1)));
    // Every body of one movement layer shares the class the movement layer resolves.
    for body in snapshot.bodies() {
        assert_eq!(
            Some(body.class),
            world.collision_class(body.id),
            "{:?}",
            body.id
        );
    }
    // A rebuild replaces, never appends.
    snapshot.rebuild(&world, &mut faults);
    assert_eq!(snapshot.bodies().len(), ids.len());
    assert_eq!(faults, []);
    Ok(())
}

#[test]
fn units_start_with_the_default_memory_and_the_checksum_covers_it() -> TestResult {
    let (mut world, ids) = world_under(MovementPipeline::Horizon)?;
    for id in &ids {
        let entity = world.entities.get(id).ok_or("spawned")?;
        assert_eq!(entity.cleanroom, CleanroomMemory::default());
    }
    let plain = world.compute_checksum();
    let entity = world.entities.get_mut(&ids[0]).ok_or("spawned")?;
    entity.cleanroom.retarget_ticks = 1;
    let changed = world.compute_checksum();
    assert_ne!(plain, changed, "the clean-room memory is hashed");
    let entity = world.entities.get_mut(&ids[0]).ok_or("spawned")?;
    entity.cleanroom.retarget_ticks = 0;
    assert_eq!(world.compute_checksum(), plain);
    Ok(())
}

/// `SimWorld::prepare_movement` only moves the work of the first tick: with every unit walking to
/// the other side of the shipped map, each tick's checksum is that of a world not prepared.
#[test]
fn preparing_the_movement_ahead_changes_no_tick() -> TestResult {
    let doc = MapFile::from_ron_str(include_str!("../../../assets/maps/sunken_quarry.scmap.ron"))?
        .decode()?;
    let players =
        ScenarioManifest::from_ron_str(include_str!("../../../assets/scenarios/skirmish.ron"))?
            .players;
    let loadouts = sim_fixtures::shipped_loadouts();
    let build = || sim_fixtures::scenario_world(&doc, &loadouts, &players, 7);
    let (mut plain, mut prepared) = (build()?, build()?);
    prepared.prepare_movement()?;
    assert_eq!(prepared.compute_checksum(), plain.compute_checksum());
    let far = |unit: &sim_core::Entity| {
        let mirrored = |size: u32, at: SimScalar| SimScalar::from_num(size) - at;
        SimVec2::new(
            mirrored(doc.width, unit.position.x),
            mirrored(doc.height, unit.position.y),
        )
    };
    let commands: Vec<_> = plain
        .entities
        .values()
        .filter(|unit| !unit.is_immobile)
        .map(|unit| PlayerCommand {
            player_id: unit.owner,
            entities: vec![unit.id],
            order: UnitOrder::AttackMove { target: far(unit) },
            queue: false,
        })
        .collect();
    for number in 1..=200 {
        let orders = if number == 1 {
            commands.clone()
        } else {
            Vec::new()
        };
        for world in [&mut plain, &mut prepared] {
            tick(world, number, orders.clone());
            assert_eq!(cleanroom_errors(world), []);
        }
        assert_eq!(
            prepared.last_checksum(),
            plain.last_checksum(),
            "tick {number}"
        );
    }
    Ok(())
}
