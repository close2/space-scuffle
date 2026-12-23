//! Structure construction through `PlayerCommand`: admission, payment, raising and loss.
//!
//! # Responsibility
//! Checks the rules documented in `production::construction` on the public tick API, using
//! shipped catalog definitions on a flat map.
//!
//! # Invariants
//! Setup may place entities and set a bank directly. The behaviour under test is reached only
//! through commands.

use sim_core::economy::{GameCommandError, GameCommandReceipt, SiteKeeper, TaskEventKind};
use sim_core::production::construction::{BuildRejection, CONSTRUCTION_CANCEL_REFUND_PERCENT};
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell, ResourceKind, ResourceNode};
use sim_types::Supply;
use sim_types::{
    AbilityEffectSpec, AnimState, EntityId, ModeDirection, PlayerCommand, PlayerId, PlayerSlot,
    ResourceNodeId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);

type TestResult = Result<(), Box<dyn Error>>;

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

fn id_of(world: &SimWorld, slug: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world.catalog.id_by_slug(slug).ok_or(slug.to_owned())?)
}

/// The first harvester-capable builder archetype in the catalog.
fn builder_type(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.can_construct())
        .map(|a| a.unit_type_id)
        .ok_or("no builder in the catalog")?)
}

/// A flat world with one worker, its hall, and a gas node at cell (20, 20).
fn fixture() -> Result<(SimWorld, EntityId, UnitTypeId), Box<dyn Error>> {
    let map = GameMap::from_cells(
        40,
        40,
        vec![MapCell::default_ground(CliffLevel(0)); 1600],
        vec![ResourceNode {
            pos: at(20, 20),
            kind: ResourceKind::Gas,
            remaining: 500,
            cell: (20, 20),
            placed: None,
        }],
        Vec::new(),
    )?;
    let mut world = sim_fixtures::world(map, 7);
    let builder = builder_type(&world)?;
    let hall = id_of(&world, "foundry_core_dome")?;
    world.spawn_structure(hall, ME, 2, 2)?;
    let worker = world.spawn_unit(builder, ME, at(12, 12))?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = 1000;
    world.player_resources[PlayerSlot::ALL[0]].gas = 100;
    let dome = id_of(&world, "capacitor_dome")?;
    Ok((world, worker, dome))
}

fn order(world: &mut SimWorld, player: PlayerId, entities: Vec<EntityId>, order: UnitOrder) {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands: vec![PlayerCommand {
            player_id: player,
            entities,
            order,
            queue: false,
        }],
        state_checksum: None,
    });
}

fn idle(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        let tick = world.current_tick;
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        assert_eq!(world.diagnostics(), []);
    }
}

fn foundation_of(world: &SimWorld, unit_type: UnitTypeId) -> Option<EntityId> {
    world
        .entities
        .values()
        .find(|e| e.unit_type_id == unit_type)
        .map(|e| e.id)
}

fn build(unit_type: UnitTypeId, x: u32, y: u32) -> UnitOrder {
    UnitOrder::Build {
        structure_type: unit_type,
        cell_x: x,
        cell_y: y,
    }
}

fn walk_until_laid(
    world: &mut SimWorld,
    unit_type: UnitTypeId,
) -> Result<EntityId, Box<dyn Error>> {
    for _ in 0..600 {
        if let Some(id) = foundation_of(world, unit_type) {
            return Ok(id);
        }
        idle(world, 1);
    }
    Err("builder never laid the foundation".into())
}

fn cost(world: &SimWorld, unit_type: UnitTypeId) -> Result<UnitArchetype, Box<dyn Error>> {
    Ok(world.catalog.get(unit_type)?.clone())
}

#[test]
fn build_is_neither_free_nor_instant() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let price = cost(&world, dome)?;
    let (minerals, gas) = (
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        world.player_resources[PlayerSlot::ALL[0]].gas,
    );
    let (x, y) = (24, 12);

    order(&mut world, ME, vec![worker], build(dome, x, y));
    assert!(matches!(
        world.game_command_outcomes()[0].result,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    ));
    assert_eq!(
        foundation_of(&world, dome),
        None,
        "the builder must walk first"
    );
    assert_eq!(
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        minerals,
        "paid only on arrival"
    );

    let site = walk_until_laid(&mut world, dome)?;
    assert_eq!(
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        minerals - price.mineral_cost
    );
    assert_eq!(
        world.player_resources[PlayerSlot::ALL[0]].gas,
        gas - price.gas_cost
    );

    let entity = &world.entities[&site];
    assert!(!entity.is_completed);
    assert_eq!(entity.captured_supply_provided, Supply::ZERO);
    assert_eq!(entity.hp, entity.max_hp / SimScalar::from_num(10));
    assert_eq!(entity.current_anim, AnimState::Constructing);
    let supply = world.player_resources[PlayerSlot::ALL[0]].supply_max;
    world.validate_supply_ledger()?;

    let ticks = price.build_time_ticks;
    idle(&mut world, ticks + 5);
    let entity = &world.entities[&site];
    assert!(entity.is_completed);
    assert!(entity.construction.is_none());
    assert_eq!(entity.hp, entity.max_hp);
    assert_eq!(entity.current_anim, AnimState::Idle);
    assert_eq!(
        Some(world.player_resources[PlayerSlot::ALL[0]].supply_max),
        supply.checked_add(price.supply_provided)
    );
    assert!(world.entities[&worker].order_queue.is_empty());
    world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn progress_needs_exactly_the_catalog_build_time() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let total = world.catalog.get(dome)?.build_time_ticks;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let mut worked = 0;
    while !world.entities[&site].is_completed {
        let before = world.entities[&site]
            .construction
            .ok_or("record")?
            .remaining_ticks;
        idle(&mut world, 1);
        let after = world.entities[&site]
            .construction
            .map_or(0, |record| record.remaining_ticks);
        assert!(before - after <= 1, "one worked tick per tick");
        worked += before - after;
        assert!(world.current_tick < 5000);
    }
    assert_eq!(worked, total);
    Ok(())
}

#[test]
fn rejections_change_nothing() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let price = cost(&world, dome)?;
    let locked = world
        .catalog
        .archetypes()
        .find(|a| a.slug == "fusion_reactor_dome")
        .map(|a| a.unit_type_id)
        .ok_or("shipped structure")?;
    let unit = builder_type(&world)?;
    let enemy = world.spawn_unit(unit, THEM, at(30, 30))?;
    let mute = world.spawn_unit(id_of(&world, "pulse_bot")?, ME, at(30, 12))?;
    let cases: [(Vec<EntityId>, UnitOrder, PlayerId, u32); 7] = [
        (vec![], build(dome, 14, 14), ME, 1000),
        (vec![enemy], build(dome, 14, 14), ME, 1000),
        (vec![mute], build(dome, 14, 14), ME, 1000),
        (vec![worker], build(dome, 39, 39), ME, 1000),
        (vec![worker], build(dome, u32::MAX, 0), ME, 1000),
        (vec![worker], build(locked, 14, 14), ME, 100_000),
        (
            vec![worker],
            build(dome, 14, 14),
            ME,
            price.mineral_cost - 1,
        ),
    ];
    for (selection, command, player, bank) in cases {
        world.player_resources[PlayerSlot::ALL[0]].minerals = bank;
        let entities = world.entities.clone();
        let economy = world.player_resources;
        order(&mut world, player, selection, command);
        assert!(world.game_command_outcomes()[0].result.is_err());
        assert_eq!(world.player_resources, economy);
        assert_eq!(
            world.entities.keys().collect::<Vec<_>>(),
            entities.keys().collect::<Vec<_>>()
        );
        assert!(world.entities[&worker].order_queue.is_empty());
    }
    Ok(())
}

#[test]
fn typed_rejections_name_the_cause() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    order(&mut world, ME, vec![worker], build(dome, 14, 14));
    assert!(matches!(
        &world.game_command_outcomes()[0].result,
        Err(GameCommandError::Build(BuildRejection::Minerals {
            available: 0,
            ..
        }))
    ));

    world.player_resources[PlayerSlot::ALL[0]].minerals = 1000;
    let unit = world.spawn_unit(id_of(&world, "pulse_bot")?, ME, at(30, 12))?;
    order(&mut world, ME, vec![unit], build(dome, 14, 14));
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::NoCapableBuilder)
    );

    let bay = id_of(&world, "machining_plant_dome")?;
    let prerequisite = id_of(&world, "assembly_bay_dome")?;
    order(&mut world, ME, vec![worker], build(bay, 14, 14));
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::Build(
            BuildRejection::MissingPrerequisite(prerequisite)
        ))
    );
    Ok(())
}

#[test]
fn the_money_is_checked_again_on_arrival() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 30, 30));
    world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    for _ in 0..600 {
        idle(&mut world, 1);
        if let Some(event) = world.task_events().first() {
            assert!(matches!(
                event.kind,
                TaskEventKind::BuildAbandoned(BuildRejection::Minerals { .. })
            ));
            assert_eq!(foundation_of(&world, dome), None);
            assert_eq!(world.player_resources[PlayerSlot::ALL[0]].minerals, 0);
            return Ok(());
        }
    }
    Err("order never ended".into())
}

#[test]
fn a_site_is_refused_if_it_buries_a_node_and_an_extractor_needs_gas() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let extractor = id_of(&world, "plasma_siphon_dome")?;
    order(&mut world, ME, vec![worker], build(dome, 20, 20));
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::Build(BuildRejection::CoversResource))
    );
    order(&mut world, ME, vec![worker], build(extractor, 25, 25));
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::Build(BuildRejection::ExtractorNeedsGas))
    );
    order(&mut world, ME, vec![worker], build(extractor, 19, 19));
    assert!(world.game_command_outcomes()[0].result.is_ok());
    Ok(())
}

#[test]
fn the_builder_steps_off_a_site_it_stands_on() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 12, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let (cx, cy) = world.map.world_to_cell(world.entities[&worker].position)?;
    let cell = world.map.cell(cx, cy)?;
    assert_ne!(
        cell.occupying_structure,
        Some(site),
        "worker must not be buried"
    );
    Ok(())
}

#[test]
fn a_dead_builder_reports_its_building_orders_once() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let kind = builder_type(&world)?;
    let idle_worker = world.spawn_unit(kind, ME, at(4, 30))?;
    order(&mut world, ME, vec![worker], build(dome, 25, 12));
    for site in [(30, 12), (25, 18)] {
        let tick = Tick(world.current_tick);
        world.step(&TickBundle {
            tick,
            commands: vec![PlayerCommand {
                player_id: ME,
                entities: vec![worker],
                order: build(dome, site.0, site.1),
                queue: true,
            }],
            state_checksum: None,
        });
    }
    assert_eq!(world.entities[&worker].order_queue.len(), 3);
    for dying in [worker, idle_worker] {
        world.entities.get_mut(&dying).ok_or("no worker")?.hp = SimScalar::ZERO;
    }
    idle(&mut world, 1);
    let events: Vec<_> = world.drain_task_events().collect();
    assert_eq!(
        events.len(),
        1,
        "one for the builder, none for the idle one"
    );
    assert_eq!((events[0].entity, events[0].owner), (worker, ME));
    assert_eq!(events[0].kind, TaskEventKind::BuilderLost { further: 2 });
    let first = events[0].build.ok_or("it names a site")?;
    assert_eq!(
        (first.structure, first.cell_x, first.cell_y),
        (dome, 25, 12)
    );
    idle(&mut world, 1);
    assert!(world.task_events().is_empty(), "reported once");
    Ok(())
}

/// Whether `id`'s centre lies inside the cells of the structure `site`.
fn is_inside(world: &SimWorld, id: EntityId, site: EntityId) -> Result<bool, Box<dyn Error>> {
    let (x, y) = world.map.world_to_cell(world.entities[&id].position)?;
    Ok(world.map.cell(x, y)?.occupying_structure == Some(site))
}

/// Asserts that every unit of `units` stands idle again, off the structure `site` and at most
/// `farthest` world units from where it stood when `units` was written.
fn stepped_aside(
    world: &SimWorld,
    units: &[(EntityId, SimVec2)],
    site: EntityId,
    farthest: SimScalar,
) -> TestResult {
    for &(id, from) in units {
        let unit = &world.entities[&id];
        assert!(unit.is_idle(), "{id:?} has nothing to do again");
        assert!(!is_inside(world, id, site)?, "{id:?} is not buried");
        let way = (unit.position - from).length_sq();
        assert!(
            way <= farthest * farthest,
            "{id:?} went from {from:?} to {:?}",
            unit.position
        );
    }
    Ok(())
}

/// An idle worker on the site walks off it, just as far as it must, and the building is laid.
#[test]
fn an_idle_worker_leaves_the_site() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let place = at(26, 13);
    let other = world.spawn_unit(builder_type(&world)?, ME, place)?;
    order(&mut world, ME, vec![worker], build(dome, 25, 12));
    let site = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 50);
    stepped_aside(&world, &[(other, place)], site, SimScalar::from_num(2))
}

/// A block of soldiers at a rally point opens for the building and stays together beside it.
#[test]
fn a_block_of_idle_soldiers_leaves_the_site() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let soldier = id_of(&world, "pulse_bot")?;
    let mut block = Vec::new();
    for y in 0..3 {
        for x in 0..3 {
            let place = at(25 + x, 12 + y);
            block.push((world.spawn_unit(soldier, ME, place)?, place));
        }
    }
    order(&mut world, ME, vec![worker], build(dome, 25, 12));
    let site = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 50);
    stepped_aside(&world, &block, site, SimScalar::from_num(3))
}

/// A builder refused for lack of money stands idle beside its site: a second try whose site covers
/// it is laid, and it steps aside.
#[test]
fn a_site_can_be_tried_again_after_a_refusal_for_money() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 25, 12));
    world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    let mut refused = false;
    for _ in 0..600 {
        idle(&mut world, 1);
        refused |= world
            .task_events()
            .iter()
            .any(|event| matches!(event.kind, TaskEventKind::BuildAbandoned(_)));
    }
    assert!(refused);
    world.player_resources[PlayerSlot::ALL[0]].minerals = 1000;
    // The second try, by another worker, covers the place where the first one was refused.
    let stands = world.entities[&worker].position;
    let (x, y) = world.map.world_to_cell(stands)?;
    let second = world.spawn_unit(builder_type(&world)?, ME, at(12, 14))?;
    order(&mut world, ME, vec![second], build(dome, x, y));
    let site = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 50);
    stepped_aside(&world, &[(worker, stands)], site, SimScalar::from_num(2))
}

/// Another player's idle unit is not sent off the site: the builder waits, and gives up.
#[test]
fn an_idle_unit_of_another_player_is_not_sent_away() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let place = at(26, 13);
    let other = world.spawn_unit(builder_type(&world)?, THEM, place)?;
    order(&mut world, ME, vec![worker], build(dome, 25, 12));
    let mut gave_up = false;
    for _ in 0..400 {
        idle(&mut world, 1);
        gave_up |= world
            .task_events()
            .iter()
            .any(|event| event.kind == TaskEventKind::SiteObstructed);
        assert!(world.entities[&other].order_queue.is_empty());
    }
    assert!(gave_up);
    assert_eq!(foundation_of(&world, dome), None);
    Ok(())
}

/// Units that walk over the site one after another do not use up the builder's patience.
#[test]
fn passers_by_do_not_use_up_the_patience() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let soldier = id_of(&world, "pulse_bot")?;
    order(&mut world, ME, vec![worker], build(dome, 22, 12));
    // A column reaches the site with the builder and takes longer than the patience to pass.
    let mut column = Vec::new();
    for y in 0..14 {
        column.push(world.spawn_unit(soldier, ME, at(23, 14 + y))?);
    }
    for &id in &column {
        order(
            &mut world,
            ME,
            vec![id],
            UnitOrder::Move { target: at(23, 2) },
        );
    }
    let mut waited = 0;
    while foundation_of(&world, dome).is_none() {
        idle(&mut world, 1);
        waited += u32::from(world.entities[&worker].task.wait_ticks > 0);
        assert!(!world.entities[&worker].order_queue.is_empty(), "gave up");
    }
    assert!(waited > 50, "the column held the site for {waited} ticks");
    Ok(())
}

#[test]
fn losing_the_builder_pauses_and_another_can_resume() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let total = world.catalog.get(dome)?.build_time_ticks;
    let second = world.spawn_unit(builder_type(&world)?, ME, at(10, 20))?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 30);

    // Called away: the builder leaves, and progress stops where it stood.
    let moved = UnitOrder::Move { target: at(30, 30) };
    order(&mut world, ME, vec![worker], moved);
    idle(&mut world, 10);
    let paused = world.entities[&site]
        .construction
        .ok_or("record")?
        .remaining_ticks;
    idle(&mut world, 100);
    assert_eq!(
        world.entities[&site]
            .construction
            .ok_or("record")?
            .remaining_ticks,
        paused
    );
    assert!(paused < total);
    assert!(world.entities[&site].is_alive());

    order(
        &mut world,
        ME,
        vec![second],
        UnitOrder::Construct { foundation: site },
    );
    assert!(world.game_command_outcomes()[0].result.is_ok());
    idle(&mut world, paused + 300);
    assert!(world.entities[&site].is_completed);
    Ok(())
}

/// Steps until `site` completes, at most `ticks`.
fn completes_within(world: &mut SimWorld, site: EntityId, ticks: u32) -> bool {
    for _ in 0..ticks {
        if world.entities[&site].is_completed {
            return true;
        }
        idle(world, 1);
    }
    false
}

/// The owner's report of 2026-12-22, "all my buildings get stuck at 11 %": a right click with the
/// builder on its own unfinished extractor is a `Harvest` (the client's rule for one that is
/// worked on), which took the builder off to wait beside it for ever.
#[test]
fn a_builder_told_to_gather_from_its_own_extractor_finishes_it_first() -> TestResult {
    let (mut world, worker, _) = fixture()?;
    let extractor = id_of(&world, "plasma_siphon_dome")?;
    let total = world.catalog.get(extractor)?.build_time_ticks;
    order(&mut world, ME, vec![worker], build(extractor, 19, 19));
    let site = walk_until_laid(&mut world, extractor)?;
    idle(&mut world, 30);
    let harvest = UnitOrder::Harvest {
        target: ResourceNodeId(0),
    };
    // An impatient player clicks more than once; the last order alone waits.
    for _ in 0..3 {
        order(&mut world, ME, vec![worker], harvest.clone());
        assert!(world.game_command_outcomes()[0].result.is_ok());
    }
    assert_eq!(
        world.entities[&worker].order_queue,
        [UnitOrder::Construct { foundation: site }, harvest.clone()]
    );
    assert!(completes_within(&mut world, site, total));
    idle(&mut world, 2);
    assert_eq!(world.entities[&worker].order_queue.front(), Some(&harvest));
    Ok(())
}

/// The other half of that report: the next building ordered with the same workers selected goes
/// to one with no building in hand, however near the builder stands, and with none left it waits
/// until the builder is done. `Stop` still calls the builder away.
#[test]
fn the_next_building_does_not_take_the_builder_off_the_last() -> TestResult {
    let (mut world, builder, dome) = fixture()?;
    let total = world.catalog.get(dome)?.build_time_ticks;
    let other = world.spawn_unit(builder_type(&world)?, ME, at(6, 30))?;
    let both = vec![builder, other];
    order(&mut world, ME, both.clone(), build(dome, 14, 12));
    let first = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 30);
    order(&mut world, ME, both.clone(), build(dome, 14, 16));
    let working = [UnitOrder::Construct { foundation: first }];
    assert_eq!(world.entities[&builder].order_queue, working);
    assert_eq!(world.entities[&other].order_queue, [build(dome, 14, 16)]);

    // Both have a building now: the nearer takes the third behind its own.
    order(&mut world, ME, both, build(dome, 10, 12));
    assert_eq!(world.entities[&builder].order_queue.len(), 2);
    assert_eq!(world.entities[&other].order_queue, [build(dome, 14, 16)]);
    assert!(completes_within(&mut world, first, total + 5));
    idle(&mut world, 2 * total + 600);
    let domes = world.entities.values().filter(|e| e.unit_type_id == dome);
    let done: Vec<bool> = domes.map(|e| e.is_completed).collect();
    assert_eq!(done, [true; 3]);

    order(&mut world, ME, vec![builder], build(dome, 24, 24));
    let mut laid = None;
    for _ in 0..600 {
        idle(&mut world, 1);
        laid = world.entities[&builder].foundation_in_hand();
        if laid.is_some() {
            break;
        }
    }
    let last = laid.ok_or("the fourth was never laid")?;
    order(&mut world, ME, vec![builder], UnitOrder::Stop);
    assert!(!completes_within(&mut world, last, total + 200));
    Ok(())
}

/// A builder inside a ring of friends that hold their position cannot step off its own site: it
/// gives the order up with a message, as it does when others stand on the site, instead of
/// shuffling there for ever.
#[test]
fn a_builder_hemmed_in_on_its_own_site_gives_up() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let kind = builder_type(&world)?;
    let mut ring = Vec::new();
    for (x, y) in [
        (11, 11),
        (12, 11),
        (13, 11),
        (11, 12),
        (13, 12),
        (11, 13),
        (12, 13),
        (13, 13),
    ] {
        ring.push(world.spawn_unit(kind, ME, at(x, y))?);
    }
    order(&mut world, ME, ring, UnitOrder::HoldPosition);
    order(&mut world, ME, vec![worker], build(dome, 12, 12));
    let mut events = Vec::new();
    for _ in 0..400 {
        idle(&mut world, 1);
        events.extend(world.drain_task_events().map(|event| event.kind));
    }
    assert_eq!(foundation_of(&world, dome), None);
    assert_eq!(events, [TaskEventKind::SiteObstructed]);
    assert!(world.entities[&worker].order_queue.is_empty());
    Ok(())
}

#[test]
fn a_task_event_names_its_owner_and_drains_once() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 5);
    order(&mut world, ME, vec![site], UnitOrder::CancelConstruction);
    let mut events: Vec<_> = world.drain_task_events().collect();
    for _ in 0..5 {
        idle(&mut world, 1);
        events.extend(world.drain_task_events());
    }
    assert_eq!(world.task_events(), []);
    let [event] = events.as_slice() else {
        return Err(format!("expected the builder's one event, got {events:?}").into());
    };
    assert_eq!(
        (event.entity, event.owner, &event.kind),
        (worker, ME, &TaskEventKind::FoundationLost)
    );
    Ok(())
}

#[test]
fn a_dead_builder_leaves_the_foundation_standing() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    idle(&mut world, 5);
    world.entities.get_mut(&worker).ok_or("worker")?.hp = SimScalar::ZERO;
    idle(&mut world, 2);
    let left = world.entities[&site]
        .construction
        .ok_or("record")?
        .remaining_ticks;
    idle(&mut world, 50);
    assert_eq!(
        world.entities[&site]
            .construction
            .ok_or("record")?
            .remaining_ticks,
        left
    );
    Ok(())
}

#[test]
fn cancelling_refunds_the_documented_share_and_clears_the_site() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let price = cost(&world, dome)?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let bank = world.player_resources[PlayerSlot::ALL[0]].minerals;
    order(&mut world, ME, vec![site], UnitOrder::CancelConstruction);
    let refund = price.mineral_cost * CONSTRUCTION_CANCEL_REFUND_PERCENT / 100;
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Ok(GameCommandReceipt::Refunded {
            minerals: refund,
            gas: price.gas_cost * CONSTRUCTION_CANCEL_REFUND_PERCENT / 100,
        })
    );
    assert_eq!(
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        bank + refund
    );
    assert!(!world.entities.contains_key(&site));
    assert!(!world.map.structures().contains_key(&site));
    assert!(world.map.can_place_building(14, 12, 2, 2).is_ok());
    idle(&mut world, 2);
    assert!(world.entities[&worker].order_queue.is_empty());
    world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn cancel_is_all_or_nothing_and_only_for_foundations() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let hall = world
        .entities
        .values()
        .find(|e| {
            matches!(
                world.catalog.get(e.unit_type_id).map(|a| a.shape),
                Ok(ShapeKind::BuildingDome { .. })
            )
        })
        .map(|e| e.id)
        .ok_or("hall")?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let bank = world.player_resources[PlayerSlot::ALL[0]];
    order(
        &mut world,
        ME,
        vec![site, hall],
        UnitOrder::CancelConstruction,
    );
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::NotAFoundation(hall))
    );
    assert_eq!(world.player_resources[PlayerSlot::ALL[0]], bank);
    assert!(world.entities.contains_key(&site));
    Ok(())
}

#[test]
fn a_foundation_can_be_destroyed_for_no_refund_and_does_not_fight() -> TestResult {
    let (mut world, worker, _) = fixture()?;
    let turret = world
        .catalog
        .archetypes()
        .find(|a| {
            matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.ground_weapon.is_some()
                && a.requires_structures.is_empty()
                // A morph-only row is never raised (plan `2026-12-02-morphs-larva-warpin-power`
                // D-3): the Planetary Fortress analogue is armed but reached only by morph.
                && !a.morph_only
                && Some(a.faction) == world_faction(&world)
        })
        .map(|a| a.unit_type_id);
    let dome = turret.unwrap_or(id_of(&world, "capacitor_dome")?);
    world.catalog.get_mut(dome)?.requires_structures.clear();
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let enemy = world.spawn_unit(id_of(&world, "pulse_bot")?, THEM, at(17, 12))?;
    let target = world.entities[&enemy].hp;
    idle(&mut world, 40);
    assert_eq!(
        world.entities[&enemy].hp, target,
        "a foundation has no weapons yet"
    );
    assert!(world.entities[&site].hp < world.entities[&site].max_hp);
    let bank = world.player_resources[PlayerSlot::ALL[0]];
    world.entities.get_mut(&site).ok_or("site")?.hp = SimScalar::ZERO;
    idle(&mut world, 2);
    assert!(!world.entities.contains_key(&site));
    assert_eq!(
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        bank.minerals
    );
    assert!(!matches!(
        world.entities[&worker].order_queue.front(),
        Some(UnitOrder::Construct { .. })
    ));
    Ok(())
}

/// The faction of the catalog's first builder, if it has one.
fn world_faction(world: &SimWorld) -> Option<sim_types::FactionId> {
    world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.can_construct())
        .map(|a| a.faction)
}

#[test]
fn snapshots_publish_construction_progress() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let total = world.catalog.get(dome)?.build_time_ticks;
    idle(&mut world, total / 2);
    let snapshot = world.build_render_snapshot();
    let bubble = snapshot
        .bubbles
        .iter()
        .find(|bubble| bubble.entity_id == site)
        .ok_or("foundation is published")?;
    let progress = bubble
        .build_or_queue_progress
        .ok_or("progress is published")?;
    assert!((0.4..=0.6).contains(&progress), "{progress}");
    assert_eq!(bubble.anim_state, AnimState::Constructing);
    idle(&mut world, total);
    let snapshot = world.build_render_snapshot();
    let bubble = snapshot
        .bubbles
        .iter()
        .find(|bubble| bubble.entity_id == site)
        .ok_or("building is published")?;
    assert_eq!(bubble.build_or_queue_progress, None);
    assert_eq!(bubble.anim_state, AnimState::Idle);
    Ok(())
}

/// The published record of `id` in a fresh snapshot of `world`.
fn published(
    world: &mut SimWorld,
    id: EntityId,
) -> Result<sim_types::BubbleRenderInstance, Box<dyn Error>> {
    Ok(world
        .build_render_snapshot()
        .bubbles
        .into_iter()
        .find(|bubble| bubble.entity_id == id)
        .ok_or("the structure is published")?)
}

/// B-210: the dome's damage look reads damage, not missing build progress. A foundation at a
/// tenth of its build and unhurt presents no damage; hurt, it presents its health over the health
/// built so far; once complete, its look reads its health over its maximum again. The health bar's
/// `hp_ratio` keeps reporting real health throughout.
#[test]
fn the_damage_look_of_a_foundation_reads_damage_not_build_progress() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    order(&mut world, ME, vec![worker], build(dome, 14, 12));
    let site = walk_until_laid(&mut world, dome)?;
    let total = world.catalog.get(dome)?.build_time_ticks;
    idle(&mut world, total / 10);

    let unhurt = published(&mut world, site)?;
    let progress = unhurt
        .build_or_queue_progress
        .ok_or("progress is published")?;
    assert!((0.05..=0.15).contains(&progress), "{progress}");
    assert!(
        unhurt.hp_ratio < 0.35,
        "the health bar shows real health, well below the critical share: {}",
        unhurt.hp_ratio
    );
    assert_eq!(unhurt.construction_hp_ratio, Some(1.0));
    assert_eq!(
        unhurt.damage_look_ratio(),
        1.0,
        "building and unhurt: no damage look"
    );

    let built = world.entities[&site].hp;
    world.entities.get_mut(&site).ok_or("site")?.hp = built / SimScalar::from_i32(4);
    let hurt = published(&mut world, site)?;
    assert!(
        (hurt.damage_look_ratio() - 0.25).abs() < 1e-3,
        "a quarter of the health built so far: {}",
        hurt.damage_look_ratio()
    );
    assert!(
        (hurt.hp_ratio - unhurt.hp_ratio / 4.0).abs() < 1e-3,
        "the health bar still reads health over maximum: {}",
        hurt.hp_ratio
    );

    world.entities.get_mut(&site).ok_or("site")?.hp = built;
    idle(&mut world, total);
    assert!(world.entities[&site].is_completed);
    let max_hp = world.entities[&site].max_hp;
    world.entities.get_mut(&site).ok_or("site")?.hp = max_hp / SimScalar::from_i32(2);
    let complete = published(&mut world, site)?;
    assert_eq!(complete.construction_hp_ratio, None);
    assert_eq!(complete.damage_look_ratio(), complete.hp_ratio);
    assert!(
        (complete.hp_ratio - 0.5).abs() < 1e-3,
        "{}",
        complete.hp_ratio
    );
    Ok(())
}

/// How P-9's builder stands when its extractor completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GasBuilder {
    /// A harvester with nothing queued behind its build.
    Free,
    /// A harvester with a `Move` queued behind its build.
    Queued,
    /// A builder that cannot gather (its harvester capability removed on a scratch catalog).
    NoHarvester,
}

/// Raises an extractor over the fixture's geyser with `kind` of builder; returns the builder's
/// front order at the end of the completion tick, whether `StructureCompleted` was raised on
/// that tick, and whether the builder has started a gather 200 ticks later.
fn raise_extractor(kind: GasBuilder) -> Result<(Option<UnitOrder>, bool, bool), Box<dyn Error>> {
    let (mut world, worker, _) = fixture()?;
    let builder_kind = world.entities[&worker].unit_type_id;
    let extractor = {
        let builder_arch = world.catalog.get(builder_kind)?;
        world
            .catalog
            .archetypes()
            .find(|a| a.capabilities.is_gas_extractor && builder_arch.can_raise(a))
            .map(|a| a.unit_type_id)
            .ok_or("an extractor the builder raises")?
    };
    world.catalog.get_mut(extractor)?.build_time_ticks = 50;
    if kind == GasBuilder::NoHarvester {
        world.catalog.get_mut(builder_kind)?.capabilities.harvester = None;
    }
    idle(&mut world, 1);
    order(&mut world, ME, vec![worker], build(extractor, 19, 19));
    if kind == GasBuilder::Queued {
        let tick = world.current_tick;
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: vec![PlayerCommand {
                player_id: ME,
                entities: vec![worker],
                order: UnitOrder::Move { target: at(12, 30) },
                queue: true,
            }],
            state_checksum: None,
        });
    }
    let site = walk_until_laid(&mut world, extractor)?;
    for _ in 0..200 {
        idle(&mut world, 1);
        if world.entities[&site].is_completed {
            break;
        }
    }
    assert!(world.entities[&site].is_completed, "{kind:?}: completed");
    let front = world.entities[&worker].order_queue.front().cloned();
    let event = world.task_events().iter().any(|event| {
        event.entity == worker
            && event.kind == TaskEventKind::StructureCompleted { foundation: site }
    });
    let mut gathered = false;
    for _ in 0..200 {
        idle(&mut world, 1);
        gathered |= world.entities[&worker].task.gather_ticks > 0;
    }
    Ok((front, event, gathered))
}

/// Plan `2026-12-03-worker-to-unfinished-extractor` P-9 (D-5): the builder of an extractor, able
/// to gather and with nothing queued, gathers from it once it completes; one with a queued order
/// follows its queue; a builder that cannot gather stands, its order ended, as before. Each
/// raises `StructureCompleted`.
#[test]
fn the_builder_gathers_from_its_extractor() -> TestResult {
    let (front, event, gathered) = raise_extractor(GasBuilder::Free)?;
    assert_eq!(
        front,
        Some(UnitOrder::Harvest {
            target: ResourceNodeId(0)
        })
    );
    assert!(
        event && gathered,
        "free: completed {event}, gathered {gathered}"
    );
    let (front, event, gathered) = raise_extractor(GasBuilder::Queued)?;
    assert_eq!(front, Some(UnitOrder::Move { target: at(12, 30) }));
    assert!(
        event && !gathered,
        "queued: completed {event}, gathered {gathered}"
    );
    let (front, event, gathered) = raise_extractor(GasBuilder::NoHarvester)?;
    assert_eq!(front, None);
    assert!(
        event && !gathered,
        "no harvester: completed {event}, gathered {gathered}"
    );
    Ok(())
}

/// Plan `2026-12-09-nydus-network` S-N10 (evidence §1.4): the default `build_vital_start` 0.1,
/// held as 100 thousandths, starts every shipped row's life and shields bit for bit where
/// today's foundation divides by 10, and the full factor starts them at their maximum.
#[test]
fn the_default_vital_start_is_todays_tenth_on_every_shipped_row() {
    use sim_core::catalog::VitalStartFactor;
    use sim_types::SimScalar;
    let catalogs = sim_fixtures::shipped_catalogs();
    let tenth = SimScalar::from_i32(10);
    let mut rows = 0;
    for archetype in catalogs.units.archetypes() {
        for max in [archetype.max_hp, archetype.max_shields] {
            assert_eq!(
                VitalStartFactor::DEFAULT.of(max),
                max / tenth,
                "{}: {max}",
                archetype.slug
            );
            assert_eq!(VitalStartFactor::FULL.of(max), max, "{}", archetype.slug);
        }
        rows += 1;
    }
    assert!(rows > 100, "the shipped catalog has its rows: {rows}");
}

/// What became of a building order.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// The foundation was laid.
    Laid,
    /// It ended without one, for this reason.
    Dropped(TaskEventKind),
}

/// Runs until `worker` has laid `structure` or its order has ended without it, calling `each`
/// before every tick. Returns the end and for how many ticks the builder counted a wait.
fn run_order(
    world: &mut SimWorld,
    worker: EntityId,
    structure: UnitTypeId,
    mut each: impl FnMut(&mut SimWorld) -> TestResult,
) -> Result<(Ended, u16), Box<dyn Error>> {
    let mut waited = 0;
    for _ in 0..1000 {
        each(world)?;
        idle(world, 1);
        waited = waited.max(world.entities[&worker].task.wait_ticks);
        if foundation_of(world, structure).is_some() {
            return Ok((Ended::Laid, waited));
        }
        let mut events = world.task_events().iter();
        if let Some(event) = events.find(|event| event.entity == worker) {
            return Ok((Ended::Dropped(event.kind.clone()), waited));
        }
    }
    Err("the order never ended".into())
}

/// Sends a new soldier every 10 ticks from the edge of the map to a rally point at cell (26, 13),
/// by attack-move if `attack`.
fn rally_one(world: &mut SimWorld, attack: bool) -> TestResult {
    if !world.current_tick.is_multiple_of(10) {
        return Ok(());
    }
    let soldier = world.spawn_unit(id_of(world, "pulse_bot")?, ME, at(26, 36))?;
    let target = at(26, 13);
    let walk = if attack {
        UnitOrder::AttackMove { target }
    } else {
        UnitOrder::Move { target }
    };
    order(world, ME, vec![soldier], walk);
    Ok(())
}

/// A building ordered on the rally point is laid while soldiers go on gathering there: neither
/// the crowd nor the new arrivals hold the site, also where walls leave little room beside it.
#[test]
fn a_rally_point_that_soldiers_stream_to_gets_its_building() -> TestResult {
    for (attack, walled) in [(false, false), (true, false), (false, true)] {
        let (mut world, worker, _) = fixture()?;
        if walled {
            // A pocket 8 cells wide and 10 high, open by 2 cells to the side the soldiers come from.
            let wall = id_of(&world, "capacitor_dome")?;
            for i in 0..6 {
                world.spawn_structure(wall, ME, 32, 7 + 2 * i)?;
                if i > 0 {
                    world.spawn_structure(wall, ME, 22, 7 + 2 * i)?;
                }
                if i < 5 {
                    world.spawn_structure(wall, ME, 22 + 2 * i, 7)?;
                }
                if i < 5 && i != 2 {
                    world.spawn_structure(wall, ME, 22 + 2 * i, 19)?;
                }
            }
        }
        let bunker = id_of(&world, "fortress_bunker_dome")?;
        world.catalog.get_mut(bunker)?.requires_structures.clear();
        for _ in 0..400 {
            rally_one(&mut world, attack)?;
            idle(&mut world, 1);
        }
        order(&mut world, ME, vec![worker], build(bunker, 25, 12));
        let (end, _) = run_order(&mut world, worker, bunker, |world| rally_one(world, attack))?;
        assert_eq!(end, Ended::Laid, "attack {attack}, walled {walled}");
    }
    Ok(())
}

/// A unit that stands on the site by the player's will is not moved, and the order ends as soon
/// as the builder comes, with the reason. Of another player's units nothing is told.
#[test]
fn a_unit_that_keeps_its_place_ends_the_order_at_once() -> TestResult {
    for (owner, sieged, reason) in [
        (ME, false, TaskEventKind::SiteKept(SiteKeeper::OnHold)),
        (ME, true, TaskEventKind::SiteKept(SiteKeeper::Sieged)),
        (THEM, false, TaskEventKind::SiteObstructed),
    ] {
        let (mut world, worker, dome) = fixture()?;
        let crawler = id_of(&world, "railgun_crawler")?;
        // Another player's is a worker, which does not shoot the builder.
        let kind = if owner == ME {
            crawler
        } else {
            builder_type(&world)?
        };
        let keeper = world.spawn_unit(kind, owner, at(26, 13))?;
        let ability = world.catalog.get(crawler)?.abilities.iter();
        let index = ability
            .map(|ability| &ability.effect)
            .position(|effect| matches!(effect, AbilityEffectSpec::SwitchMode { .. }))
            .ok_or("it sieges")?;
        let stay = if sieged {
            UnitOrder::SwitchMode {
                ability_index: u8::try_from(index)?,
                direction: ModeDirection::Enter,
                target: None,
            }
        } else {
            UnitOrder::HoldPosition
        };
        order(&mut world, owner, vec![keeper], stay);
        idle(&mut world, 150);
        let place = world.entities[&keeper].position;
        order(&mut world, ME, vec![worker], build(dome, 25, 12));
        let (end, waited) = run_order(&mut world, worker, dome, |_| Ok(()))?;
        assert_eq!(end, Ended::Dropped(reason), "{owner:?}, sieged {sieged}");
        assert_eq!(waited > 0, owner == THEM, "it waited {waited} ticks");
        assert_eq!(world.entities[&keeper].position, place);
    }
    Ok(())
}

/// A unit that gave way from a place the building has taken since stays where it is.
#[test]
fn a_unit_does_not_go_back_to_a_place_under_a_building() -> TestResult {
    let (mut world, worker, dome) = fixture()?;
    let soldier = world.spawn_unit(id_of(&world, "pulse_bot")?, ME, at(30, 13))?;
    order(&mut world, ME, vec![worker], build(dome, 25, 12));
    let (end, _) = run_order(&mut world, worker, dome, |world| {
        // It has just made way.
        let soldier = world.entities.get_mut(&soldier).ok_or("no soldier")?;
        soldier.cleanroom.give_way.post = Some(at(26, 13));
        soldier.cleanroom.give_way.quiet = 0;
        Ok(())
    })?;
    assert_eq!(end, Ended::Laid);
    idle(&mut world, 100);
    assert_eq!(world.entities[&soldier].position, at(30, 13));
    Ok(())
}
