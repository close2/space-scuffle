//! Public production transactions using actual external catalog identities.
//!
//! Fixtures alter authored numeric/capability fields, never branch on unit names.
//! Tests prove atomic rejection, captured supply lifetime and connected retry exits.

use sim_core::production::{ProductionAdmissionError as Rejection, ProductionInvariant};
use sim_core::{SimWorld, UnitCatalog, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::Supply;
use sim_types::{
    AbilitySource, EffectContext, EffectTarget, EntityId, PlayerId, PlayerSlot, ShapeKind,
    SimScalar, SimVec2, Tick, TickBundle, UnitTypeId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
struct Fixture {
    world: SimWorld,
    producer: EntityId,
    producer_type: UnitTypeId,
    product: UnitTypeId,
}
impl Fixture {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        let mut catalog = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?.units;
        let (producer_type, product) = catalog
            .archetypes()
            .filter(|a| !a.supply_provided.is_zero())
            .find_map(|a| {
                a.trains_units.iter().find_map(|slug| {
                    catalog
                        .get_by_slug(slug)
                        .filter(|p| !matches!(p.shape, ShapeKind::BuildingDome { .. }))
                        .map(|p| (a.unit_type_id, p.unit_type_id))
                })
            })
            .ok_or("no authored producer pair")?;
        let a = catalog.get_mut(product)?;
        a.mineral_cost = 7;
        a.gas_cost = 3;
        a.supply_cost = Supply::whole(2);
        a.supply_provided = Supply::ZERO;
        a.build_time_ticks = 1;
        a.collision_radius = SimScalar::from_num(0.375);
        a.default_locomotion.terrain_radius = SimScalar::from_num(0.375);
        a.weapon = None;
        a.ground_weapon = None;
        a.air_weapon = None;
        let a = catalog.get_mut(producer_type)?;
        a.supply_provided = Supply::whole(20);
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 4321, catalog, UpgradeCatalog::default())?;
        let producer = world.spawn_structure(producer_type, PlayerId(0), 10, 10)?;
        Ok(Self {
            world,
            producer,
            producer_type,
            product,
        })
    }
    fn admit(&mut self) -> Result<(), Rejection> {
        self.world
            .try_queue_production(PlayerId(0), &[self.producer], self.product)?;
        Ok(())
    }
    fn tick(&mut self) {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands: vec![],
            state_checksum: None,
        });
    }
}
fn point(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

#[test]
fn rejected_admissions_preserve_authoritative_state() -> TestResult {
    let mut f = Fixture::new()?;
    for (owner, ids, product) in [
        (PlayerId(9), vec![f.producer], f.product),
        (PlayerId(0), vec![], f.product),
        (PlayerId(0), vec![EntityId(999)], f.product),
        (PlayerId(1), vec![f.producer], f.product),
        (PlayerId(0), vec![f.producer], UnitTypeId(u16::MAX)),
        (PlayerId(0), vec![f.producer], f.producer_type),
    ] {
        let before = f.world.compute_checksum();
        assert!(f.world.try_queue_production(owner, &ids, product).is_err());
        assert_eq!(before, f.world.compute_checksum());
        assert_eq!(f.world.diagnostics(), []);
    }
    for field in 0..3 {
        let mut f = Fixture::new()?;
        match field {
            0 => f.world.player_resources[PlayerSlot::ALL[0]].minerals = 0,
            1 => f.world.player_resources[PlayerSlot::ALL[0]].gas = 0,
            _ => f.world.catalog.get_mut(f.product)?.supply_cost = Supply::whole(21),
        }
        let before = f.world.compute_checksum();
        assert!(f.admit().is_err());
        assert_eq!(before, f.world.compute_checksum());
    }
    let mut f = Fixture::new()?;
    let second = f.world.spawn_unit(f.product, PlayerId(1), point(25, 25))?;
    let before = f.world.compute_checksum();
    assert_eq!(
        f.world
            .try_queue_production(PlayerId(0), &[f.producer, second], f.product),
        Err(Rejection::ForeignRecipient(second))
    );
    assert_eq!(before, f.world.compute_checksum());
    f.world
        .catalog
        .get_mut(f.producer_type)?
        .trains_units
        .clear();
    let before = f.world.compute_checksum();
    assert_eq!(f.admit(), Err(Rejection::NoEligibleProducer));
    assert_eq!(before, f.world.compute_checksum());
    Ok(())
}

#[test]
fn selection_order_and_reservations_are_exact() -> TestResult {
    let mut f = Fixture::new()?;
    let second = f
        .world
        .spawn_structure(f.producer_type, PlayerId(0), 20, 20)?;
    let receipt =
        f.world
            .try_queue_production(PlayerId(0), &[second, second, f.producer], f.product)?;
    assert_eq!(receipt.producer, second);
    assert_eq!(f.world.entities[&second].production_queue.len(), 1);
    assert!(f.world.entities[&f.producer].production_queue.is_empty());
    assert_eq!(f.world.player_resources[PlayerSlot::ALL[0]].minerals, 993);
    assert_eq!(f.world.player_resources[PlayerSlot::ALL[0]].gas, 497);
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
        Supply::whole(2)
    );
    // Plan `2026-11-23-production-queue` D-2: the first job admitted to the idle `f.producer`
    // starts and holds its supply; the 19 behind it hold none and are not checked against
    // supply, so the queue is bounded by money alone.
    for _ in 0..20 {
        f.admit()?;
    }
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
        Supply::whole(4)
    );
    assert_eq!(f.world.entities[&f.producer].production_queue.len(), 20);
    // A job admitted to an idle producer starts at once, so it is refused at the cap: fill the
    // cap with placed units and add an idle producer that provides nothing (captured supply
    // follows the entity, so the catalog edit changes no other).
    let capacity = f.world.player_resources[PlayerSlot::ALL[0]].supply_max;
    let mut x = 1;
    while f.world.player_resources[PlayerSlot::ALL[0]].supply_used < capacity {
        f.world.spawn_unit(f.product, PlayerId(0), point(x, 30))?;
        x += 1;
    }
    f.world.catalog.get_mut(f.producer_type)?.supply_provided = Supply::ZERO;
    let idle = f
        .world
        .spawn_structure(f.producer_type, PlayerId(0), 20, 2)?;
    let before = f.world.compute_checksum();
    assert!(matches!(
        f.world
            .try_queue_production(PlayerId(0), &[idle], f.product),
        Err(Rejection::Supply { .. })
    ));
    assert_eq!(before, f.world.compute_checksum());
    // Behind a running job, the same admission at the cap is accepted.
    f.admit()?;
    f.world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn setup_failure_does_not_consume_ids_or_supply() -> TestResult {
    let mut f = Fixture::new()?;
    for (x, y) in [(10, 10), (u32::MAX, u32::MAX)] {
        let before = f.world.compute_checksum();
        assert!(f
            .world
            .spawn_structure(f.producer_type, PlayerId(0), x, y)
            .is_err());
        assert_eq!(before, f.world.compute_checksum());
    }
    for id in [f.producer.0, u32::MAX] {
        f.world.next_entity_id = id;
        let before = f.world.compute_checksum();
        assert!(f
            .world
            .spawn_unit(f.product, PlayerId(0), point(1, 1))
            .is_err());
        assert_eq!(before, f.world.compute_checksum());
    }
    f.world.next_entity_id = 50;
    let before = f.world.compute_checksum();
    assert!(f
        .world
        .spawn_unit(f.product, PlayerId(9), point(1, 1))
        .is_err());
    assert_eq!(before, f.world.compute_checksum());
    Ok(())
}

#[test]
fn captured_supply_survives_catalog_edits_and_provider_loss() -> TestResult {
    let mut f = Fixture::new()?;
    f.world.catalog.get_mut(f.producer_type)?.supply_provided = Supply::whole(190);
    let second = f
        .world
        .spawn_structure(f.producer_type, PlayerId(0), 20, 20)?;
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_provided_total,
        Supply::whole(210)
    );
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_max,
        Supply::whole(200)
    );
    f.admit()?;
    f.admit()?;
    let unit = f.world.spawn_unit(f.product, PlayerId(0), point(2, 2))?;
    f.world.catalog.get_mut(f.product)?.supply_cost = Supply::whole(99);
    f.world.entities.get_mut(&unit).ok_or("unit absent")?.hp = SimScalar::ZERO;
    f.world
        .entities
        .get_mut(&f.producer)
        .ok_or("producer absent")?
        .hp = SimScalar::ZERO;
    f.world.reap_dead_and_emit_shatter();
    assert_eq!(f.world.diagnostics(), []);
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
        Supply::ZERO
    );
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_provided_total,
        Supply::whole(190)
    );
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_max,
        Supply::whole(190)
    );
    assert!(f.world.entities.contains_key(&second));
    f.world.validate_supply_ledger()?;
    Ok(())
}

/// A scratch spell whose one pulse, a tick after it opens, deals 100 000 to everything within 2
/// of its point, structures included: a kill inside phase 2, where the effect engine steps
/// before production completes (plan `2026-11-10-spellcaster-mechanics` D-16; the hazard zone's
/// replacement, D-12).
const LETHAL_PULSE: &str = r#"(effects: [
    (name: "scratch_lethal_pulse", node: Persistent((anchor: TargetPoint,
        periodic: Some(Search((radius: 2.0,
            filter: (alliance: Any, planes: [Ground, Air], structures: Include),
            child: Damage((amount: 100000.0))))),
        period_ticks: 1.0, count: 1))),
])"#;

/// Opens [`LETHAL_PULSE`] at `center`, owned by `owner`.
fn open_lethal_pulse(world: &mut SimWorld, owner: PlayerId, center: SimVec2) -> TestResult {
    let spells = sim_fixtures::spells_with("(statuses: [])", LETHAL_PULSE)?;
    world.catalog.set_spell_catalog(spells)?;
    let root = world
        .catalog
        .spells()
        .effect_id("scratch_lethal_pulse")
        .ok_or("scratch effect")?;
    world.run_effect(
        root,
        EffectContext {
            owner,
            caster: None,
            ability: AbilitySource::default(),
            origin: center,
            source_point: center,
            target: EffectTarget::Point(center),
            cast_point: None,
        },
    );
    Ok(())
}

#[test]
fn dead_and_spell_killed_producers_never_finish_or_leak_supply() -> TestResult {
    for spell in [false, true] {
        let mut f = Fixture::new()?;
        f.admit()?;
        f.world.catalog.get_mut(f.producer_type)?.hp_regen_per_tick = SimScalar::from_i32(5);
        let position = f.world.entities[&f.producer].position;
        if spell {
            open_lethal_pulse(&mut f.world, PlayerId(1), position)?;
            assert!(f.world.entities[&f.producer].is_alive());
        } else {
            f.world
                .entities
                .get_mut(&f.producer)
                .ok_or("producer absent")?
                .hp = SimScalar::ZERO;
        }
        let next = f.world.next_entity_id;
        f.tick();
        assert!(f.world.entities.is_empty());
        assert_eq!(f.world.next_entity_id, next);
        assert_eq!(
            f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
            Supply::ZERO
        );
        assert_eq!(
            f.world.player_resources[PlayerSlot::ALL[0]].supply_provided_total,
            Supply::ZERO
        );
        assert_eq!(f.world.player_resources[PlayerSlot::ALL[0]].minerals, 993);
        assert_eq!(f.world.diagnostics(), []);
        f.world.validate_supply_ledger()?;
    }
    Ok(())
}

#[test]
fn clear_but_disconnected_plateau_is_not_a_production_exit() -> TestResult {
    let mut f = Fixture::new()?;
    let foundation = f.world.map.structures()[&f.producer].clone();
    for y in 0..32 {
        for x in 0..32 {
            if f.world.map.cell(x, y)?.occupying_structure.is_none() {
                f.world.map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
            }
        }
    }
    f.admit()?;
    let next = f.world.next_entity_id;
    for _ in 0..3 {
        f.world.update_production_and_buffs();
    }
    assert_eq!(f.world.entities.len(), 1);
    assert_eq!(f.world.next_entity_id, next);
    assert_eq!(
        f.world.entities[&f.producer]
            .production_queue
            .front()
            .ok_or("lost job")?
            .remaining_ticks,
        0
    );
    assert_eq!(f.world.production_blocks().len(), 1);
    assert_eq!(f.world.diagnostics(), []);
    // Restore the adjacent lower boundary. No remote destination is introduced.
    let y = foundation.top_left.1 - 1;
    for x in foundation.top_left.0.saturating_sub(1)
        ..=foundation.top_left.0 + u32::from(foundation.width)
    {
        f.world.map.cell_mut(x, y)?.cliff_level = CliffLevel(0);
    }
    f.world.update_production_and_buffs();
    assert_eq!(f.world.entities.len(), 2);
    assert!(f.world.entities[&f.producer].production_queue.is_empty());
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
        Supply::whole(2)
    );
    f.world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn corrupt_ready_job_and_allocator_emit_evidence_without_losing_job() -> TestResult {
    for mutation in 0..3 {
        let mut f = Fixture::new()?;
        f.admit()?;
        match mutation {
            0 => {
                f.world
                    .entities
                    .get_mut(&f.producer)
                    .ok_or("producer absent")?
                    .production_queue
                    .front_mut()
                    .ok_or("job absent")?
                    .item = sim_core::production::ProductionItem::Unit(UnitTypeId(u16::MAX));
            }
            1 => f.world.next_entity_id = u32::MAX,
            _ => {
                let bank = &mut f.world.player_resources[PlayerSlot::ALL[0]];
                bank.supply_used = bank.supply_used.checked_add(Supply::ONE).ok_or("supply")?;
            }
        }
        let economy = f.world.player_resources[PlayerSlot::ALL[0]];
        let next = f.world.next_entity_id;
        f.world.update_production_and_buffs();
        assert_eq!(f.world.entities.len(), 1);
        assert_eq!(f.world.entities[&f.producer].production_queue.len(), 1);
        assert_eq!(f.world.player_resources[PlayerSlot::ALL[0]], economy);
        assert_eq!(f.world.next_entity_id, next);
        assert_ne!(f.world.diagnostics(), []);
    }
    let mut f = Fixture::new()?;
    f.world
        .entities
        .get_mut(&f.producer)
        .ok_or("producer absent")?
        .unit_type_id = UnitTypeId(u16::MAX);
    let before = f.world.compute_checksum();
    assert!(matches!(
        f.admit(),
        Err(Rejection::Invariant(
            ProductionInvariant::MissingArchetype { .. }
        ))
    ));
    assert_eq!(before, f.world.compute_checksum());
    Ok(())
}

#[test]
fn catalog_reference_validation_is_complete_bundle_only() -> TestResult {
    let mut f = Fixture::new()?;
    let slug = f.world.catalog.get(f.product)?.slug.clone();
    f.world.catalog.get_mut(f.producer_type)?.trains_units =
        vec![slug.clone(), slug.to_uppercase()];
    assert!(f.world.catalog.validate_production_references().is_err());
    for invalid in ["", "missing-test-reference"] {
        f.world.catalog.get_mut(f.producer_type)?.trains_units = vec![invalid.to_owned()];
        assert!(f.world.catalog.validate_production_references().is_err());
    }
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog/units.ron"),
    )?;
    assert!(UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &source).is_ok());
    Ok(())
}

#[test]
fn replay_keeps_transaction_and_supply_state_identical() -> TestResult {
    let mut a = Fixture::new()?;
    let mut b = Fixture::new()?;
    for tick in 0..2000 {
        if tick % 400 == 0 {
            a.admit()?;
            b.admit()?;
        }
        a.tick();
        b.tick();
        assert_eq!(a.world.compute_checksum(), b.world.compute_checksum());
        assert_eq!(a.world.entities, b.world.entities);
    }
    a.world.validate_supply_ledger()?;
    b.world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn mutated_producer_definition_fails_before_countdown_changes() -> TestResult {
    for change in 0..4 {
        let mut f = Fixture::new()?;
        f.world.catalog.get_mut(f.product)?.build_time_ticks = 10;
        f.admit()?;
        match change {
            0 => {
                f.world
                    .entities
                    .get_mut(&f.producer)
                    .ok_or("producer absent")?
                    .unit_type_id = UnitTypeId(u16::MAX);
            }
            1 => f
                .world
                .catalog
                .get_mut(f.producer_type)?
                .trains_units
                .clear(),
            2 => {
                let arch = f.world.catalog.get_mut(f.producer_type)?;
                arch.collision_radius = SimScalar::ZERO;
                arch.default_locomotion.terrain_radius = SimScalar::ZERO;
            }
            _ => {
                f.world.catalog.get_mut(f.producer_type)?.shape = ShapeKind::BuildingDome {
                    footprint_w: 0,
                    footprint_h: 1,
                    shape: sim_types::FootprintShape::full(0, 1),
                }
            }
        }
        f.world.update_production_and_buffs();
        assert_eq!(
            f.world.entities[&f.producer]
                .production_queue
                .front()
                .ok_or("lost paid job")?
                .remaining_ticks,
            10
        );
        assert_eq!(
            f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
            Supply::whole(2)
        );
        assert_ne!(f.world.diagnostics(), []);
        assert_eq!(f.world.production_blocks(), []);
    }
    Ok(())
}

#[test]
fn two_mobile_producers_take_exits_in_stable_id_order() -> TestResult {
    let mut f = Fixture::new()?;
    let source_type = f
        .world
        .catalog
        .archetypes()
        .find(|a| a.unit_type_id != f.product && !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .ok_or("no second mobile")?
        .unit_type_id;
    let slug = f.world.catalog.get(f.product)?.slug.clone();
    let source = f.world.catalog.get_mut(source_type)?;
    source.collision_radius = SimScalar::from_num(0.1);
    source.default_locomotion.terrain_radius = SimScalar::from_num(0.1);
    source.supply_provided = Supply::whole(20);
    source.supply_cost = Supply::ZERO;
    source.trains_units = vec![slug];
    let center = SimVec2::new(SimScalar::from_num(3.5), SimScalar::from_num(3.5));
    let first = f.world.spawn_unit(source_type, PlayerId(0), center)?;
    let second = f.world.spawn_unit(source_type, PlayerId(0), center)?;
    for y in 2..=4 {
        for x in 2..=4 {
            if (x == 3 && y == 3) || (x == 2 && y == 2) {
                continue;
            }
            f.world.spawn_unit(
                f.product,
                PlayerId(0),
                SimVec2::new(
                    SimScalar::from_num(x) + SimScalar::HALF,
                    SimScalar::from_num(y) + SimScalar::HALF,
                ),
            )?;
        }
    }
    for producer in [first, second] {
        f.world
            .try_queue_production(PlayerId(0), &[producer], f.product)?;
    }
    let next = f.world.next_entity_id;
    f.world.update_production_and_buffs();
    // Plan `2026-11-23-production-queue` D-9 (B-66): the lower id takes ring 0's one free
    // cell, (2, 2); the second no longer waits but takes ring 1's first cell, which with no
    // rally is its cell nearest the map's centre (S-exit-order, Q0140): (5, 5).
    assert_eq!(f.world.next_entity_id, next + 2);
    assert_eq!(f.world.entities[&first].production_queue.len(), 0);
    assert_eq!(f.world.entities[&second].production_queue.len(), 0);
    let at = |id: u32| f.world.entities[&EntityId(id)].position;
    let cell = |x: i32, y: i32| point(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF);
    assert_eq!(at(next), cell(2, 2));
    assert_eq!(at(next + 1), centre(from_map_centre(&f, (1, 1, 5, 5))[0]));
    assert_eq!(at(next + 1), cell(5, 5));
    assert_eq!(f.world.production_blocks(), []);
    f.world.validate_supply_ledger()?;
    Ok(())
}

/// An air product ignores ground walls and meets only air bodies. Ring 0's cells are walls,
/// each holding an air body: the unit appears on ring 1's first cell, its cell nearest the map's
/// centre with no rally (plan `2026-11-23-production-queue` D-9, B-66, and S-exit-order; before
/// D-9, the job waited). With the air bodies gone, the next one appears on ring 0's first cell,
/// a ground wall.
#[test]
fn air_training_ignores_ground_walls_but_respects_air_occupants() -> TestResult {
    let mut f = Fixture::new()?;
    f.world
        .catalog
        .get_mut(f.product)?
        .default_locomotion
        .mover_type = sim_types::MoverType::Air;
    let placed = f.world.map.structures()[&f.producer].clone();
    let mut blockers = Vec::new();
    for y in placed.top_left.1 - 1..=placed.top_left.1 + u32::from(placed.height) {
        for x in placed.top_left.0 - 1..=placed.top_left.0 + u32::from(placed.width) {
            if f.world.map.cell(x, y)?.occupying_structure.is_none() {
                f.world
                    .map
                    .cell_mut(x, y)?
                    .flags
                    .remove(sim_map::CellFlags::GROUND_PATHABLE);
                blockers.push(f.world.spawn_unit(
                    f.product,
                    PlayerId(1),
                    SimVec2::new(
                        SimScalar::from_num(x) + SimScalar::HALF,
                        SimScalar::from_num(y) + SimScalar::HALF,
                    ),
                )?);
            }
        }
    }
    f.admit()?;
    let next = f.world.next_entity_id;
    f.world.update_production_and_buffs();
    assert_eq!(f.world.next_entity_id, next + 1);
    assert_eq!(
        f.world.entities[&EntityId(next)].position,
        centre(from_map_centre(&f, ring_bounds(&f, 1)?)[0])
    );
    assert_eq!(f.world.production_blocks(), []);
    for id in blockers {
        f.world
            .entities
            .get_mut(&id)
            .ok_or("air blocker absent")?
            .hp = SimScalar::ZERO;
    }
    f.world.reap_dead_and_emit_shatter();
    f.admit()?;
    f.world.update_production_and_buffs();
    assert_eq!(f.world.next_entity_id, next + 2);
    assert_eq!(
        f.world.entities[&EntityId(next + 1)].position,
        centre(from_map_centre(&f, ring_bounds(&f, 0)?)[0])
    );
    assert_eq!(f.world.entities[&f.producer].production_queue.len(), 0);
    assert_eq!(f.world.diagnostics(), []);
    f.world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn prerequisite_and_incomplete_selection_reject_without_debit() -> TestResult {
    let mut f = Fixture::new()?;
    f.world
        .entities
        .get_mut(&f.producer)
        .ok_or("producer absent")?
        .is_completed = false;
    let before = f.world.compute_checksum();
    assert_eq!(f.admit(), Err(Rejection::NoEligibleProducer));
    assert_eq!(before, f.world.compute_checksum());
    f.world
        .entities
        .get_mut(&f.producer)
        .ok_or("producer absent")?
        .is_completed = true;
    let prerequisite = f
        .world
        .catalog
        .archetypes()
        .find(|a| {
            a.unit_type_id != f.producer_type && matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("no prerequisite")?
        .clone();
    f.world.catalog.get_mut(f.product)?.requires_structures = vec![prerequisite.slug];
    let before = f.world.compute_checksum();
    assert_eq!(
        f.admit(),
        Err(Rejection::MissingPrerequisite(prerequisite.unit_type_id))
    );
    assert_eq!(before, f.world.compute_checksum());
    f.world
        .spawn_structure(prerequisite.unit_type_id, PlayerId(0), 22, 22)?;
    f.admit()?;
    Ok(())
}

#[test]
fn ramp_orientation_and_map_edge_exits_use_actual_connectivity() -> TestResult {
    let mut f = Fixture::new()?;
    let placed = f.world.map.structures()[&f.producer].clone();
    for y in placed.top_left.1..placed.top_left.1 + u32::from(placed.height) {
        for x in placed.top_left.0..placed.top_left.0 + u32::from(placed.width) {
            f.world.map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let y = placed.top_left.1 - 1;
    for x in placed.top_left.0..placed.top_left.0 + u32::from(placed.width) {
        let cell = f.world.map.cell_mut(x, y)?;
        cell.ramp = Some(sim_map::RampDir::East);
        cell.flags = sim_map::CellFlags::GROUND_PATHABLE | sim_map::CellFlags::RAMP;
    }
    f.admit()?;
    f.world.update_production_and_buffs();
    assert_eq!(f.world.entities.len(), 1);
    assert_eq!(f.world.production_blocks().len(), 1);
    for x in placed.top_left.0..placed.top_left.0 + u32::from(placed.width) {
        f.world.map.cell_mut(x, y)?.ramp = Some(sim_map::RampDir::North);
    }
    f.world.update_production_and_buffs();
    assert_eq!(f.world.entities.len(), 2);
    assert_eq!(f.world.diagnostics(), []);
    let child = f
        .world
        .entities
        .values()
        .find(|entity| entity.id != f.producer)
        .ok_or("no child")?;
    let (x, y) = f.world.map.world_to_cell(child.position)?;
    assert_eq!(f.world.map.cell(x, y)?.ramp, Some(sim_map::RampDir::North));

    let mut f = Fixture::new()?;
    f.world
        .entities
        .get_mut(&f.producer)
        .ok_or("producer absent")?
        .hp = SimScalar::ZERO;
    f.world.reap_dead_and_emit_shatter();
    f.producer = f
        .world
        .spawn_structure(f.producer_type, PlayerId(0), 0, 0)?;
    f.admit()?;
    f.world.update_production_and_buffs();
    assert_eq!(f.world.entities.len(), 2);
    assert_eq!(f.world.diagnostics(), []);
    f.world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn command_outcomes_preserve_input_indices_and_are_derived() -> TestResult {
    let mut f = Fixture::new()?;
    let bundle = TickBundle {
        tick: Tick(1),
        commands: vec![
            sim_types::PlayerCommand {
                player_id: PlayerId(9),
                entities: vec![f.producer],
                order: sim_types::UnitOrder::Produce {
                    unit_type: f.product,
                },
                queue: false,
            },
            sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![],
                order: sim_types::UnitOrder::Produce {
                    unit_type: f.product,
                },
                queue: false,
            },
        ],
        state_checksum: None,
    };
    let before = f.world.compute_checksum();
    f.world.process_commands(&bundle);
    assert_eq!(f.world.compute_checksum(), before);
    assert_eq!(f.world.production_outcomes().len(), 2);
    assert_eq!(f.world.production_outcomes()[0].command_index, 0);
    assert_eq!(
        f.world.production_outcomes()[0].result,
        Err(Rejection::InvalidPlayer(PlayerId(9)))
    );
    assert_eq!(f.world.production_outcomes()[1].command_index, 1);
    assert_eq!(
        f.world.production_outcomes()[1].result,
        Err(Rejection::EmptySelection)
    );
    assert_eq!(f.world.drain_production_outcomes().count(), 2);
    assert_eq!(f.world.production_outcomes(), []);
    assert_eq!(f.world.compute_checksum(), before);
    f.world.process_commands(&bundle);
    f.tick();
    assert_eq!(f.world.production_outcomes(), []);
    Ok(())
}

#[test]
fn checked_supply_and_vitals_overflow_reject_before_spawn() -> TestResult {
    let mut f = Fixture::new()?;
    f.world.catalog.get_mut(f.product)?.supply_provided = Supply::MAX;
    let before = f.world.compute_checksum();
    assert!(f
        .world
        .spawn_unit(f.product, PlayerId(0), point(2, 2))
        .is_err());
    assert_eq!(f.world.compute_checksum(), before);
    f.world.catalog.get_mut(f.product)?.supply_provided = Supply::ZERO;
    f.world.catalog.get_mut(f.product)?.max_hp = SimScalar::from_raw(i64::MAX);
    let slug = f.world.catalog.get(f.product)?.slug.clone();
    let modifier = f.world.player_upgrades[PlayerSlot::ALL[0]]
        .unit_stat_modifiers
        .entry(slug)
        .or_default();
    modifier.max_hp_delta = SimScalar::ONE;
    let before = f.world.compute_checksum();
    assert!(f
        .world
        .spawn_unit(f.product, PlayerId(0), point(2, 2))
        .is_err());
    assert_eq!(f.world.compute_checksum(), before);
    Ok(())
}

#[test]
fn fractional_mobile_producer_walled_at_ring_zero_places_on_ring_one() -> TestResult {
    let mut f = Fixture::new()?;
    let source_type = f
        .world
        .catalog
        .archetypes()
        .find(|a| a.unit_type_id != f.product && !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .ok_or("no second mobile")?
        .unit_type_id;
    let wall_type = f
        .world
        .catalog
        .archetypes()
        .find(|a| {
            a.unit_type_id != f.producer_type && matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("no wall definition")?
        .unit_type_id;
    let slug = f.world.catalog.get(f.product)?.slug.clone();
    let source = f.world.catalog.get_mut(source_type)?;
    source.collision_radius = SimScalar::from_num(0.1);
    source.default_locomotion.terrain_radius = SimScalar::from_num(0.1);
    source.supply_cost = Supply::ZERO;
    source.supply_provided = Supply::whole(10);
    source.trains_units = vec![slug];
    let wall = f.world.catalog.get_mut(wall_type)?;
    wall.shape = ShapeKind::BuildingDome {
        footprint_w: 1,
        footprint_h: 1,
        shape: sim_types::FootprintShape::full(1, 1),
    };
    wall.supply_provided = Supply::ZERO;
    wall.collision_radius = SimScalar::from_num(0.4);
    wall.default_locomotion.terrain_radius = SimScalar::from_num(0.4);
    let blocker = f.world.spawn_structure(wall_type, PlayerId(0), 2, 2)?;
    let origin = SimVec2::new(SimScalar::from_num(3.1), SimScalar::from_num(2.5));
    let producer = f.world.spawn_unit(source_type, PlayerId(0), origin)?;
    f.world
        .try_queue_production(PlayerId(0), &[producer], f.product)?;
    let next = f.world.next_entity_id;
    f.world.update_production_and_buffs();
    // The producer's own disc touches the wall, so no ring-0 cell connects to it; plan
    // `2026-11-23-production-queue` D-9 (B-66) places the unit on ring 1's first cell instead of
    // holding the paid job: with no rally, its cell nearest the map's centre (S-exit-order), (5, 4).
    assert_eq!(f.world.next_entity_id, next + 1);
    assert_eq!(f.world.entities[&producer].position, origin);
    assert_eq!(
        f.world.entities[&EntityId(next)].position,
        centre(from_map_centre(&f, (1, 0, 5, 4))[0])
    );
    assert_eq!(
        f.world.entities[&EntityId(next)].position,
        SimVec2::new(SimScalar::from_num(5.5), SimScalar::from_num(4.5))
    );
    assert_eq!(f.world.entities[&producer].production_queue.len(), 0);
    assert_eq!(f.world.production_blocks(), []);
    assert_eq!(f.world.diagnostics(), []);
    assert!(f.world.entities.contains_key(&blocker));
    f.world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn extreme_mobile_source_radius_rejects_before_perimeter_enumeration() -> TestResult {
    let mut f = Fixture::new()?;
    let source_type = f
        .world
        .catalog
        .archetypes()
        .find(|a| a.unit_type_id != f.product && !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .ok_or("no second mobile")?
        .unit_type_id;
    let slug = f.world.catalog.get(f.product)?.slug.clone();
    let source = f.world.catalog.get_mut(source_type)?;
    source.collision_radius = SimScalar::from_num(0.1);
    source.default_locomotion.terrain_radius = SimScalar::from_num(0.1);
    source.supply_cost = Supply::ZERO;
    source.supply_provided = Supply::whole(10);
    source.trains_units = vec![slug];
    let producer = f.world.spawn_unit(source_type, PlayerId(0), point(3, 3))?;
    {
        let arch = f.world.catalog.get_mut(source_type)?;
        arch.collision_radius = SimScalar::from_raw(i64::MAX);
        arch.default_locomotion.terrain_radius = SimScalar::from_raw(i64::MAX);
    }
    let before = f.world.compute_checksum();
    assert!(matches!(
        f.world
            .try_queue_production(PlayerId(0), &[producer], f.product),
        Err(Rejection::Invariant(ProductionInvariant::EntityState {
            reason: "mobile producer footprint outside map",
            ..
        }))
    ));
    assert_eq!(f.world.compute_checksum(), before);
    {
        let arch = f.world.catalog.get_mut(source_type)?;
        arch.collision_radius = SimScalar::from_num(0.1);
        arch.default_locomotion.terrain_radius = SimScalar::from_num(0.1);
    }
    f.world.catalog.get_mut(f.product)?.build_time_ticks = 10;
    f.world
        .try_queue_production(PlayerId(0), &[producer], f.product)?;
    {
        let arch = f.world.catalog.get_mut(source_type)?;
        arch.collision_radius = SimScalar::from_raw(i64::MAX);
        arch.default_locomotion.terrain_radius = SimScalar::from_raw(i64::MAX);
    }
    let next = f.world.next_entity_id;
    let economy = f.world.player_resources[PlayerSlot::ALL[0]];
    f.world.update_production_and_buffs();
    assert_eq!(
        f.world.entities[&producer]
            .production_queue
            .front()
            .ok_or("lost job")?
            .remaining_ticks,
        10
    );
    assert_eq!(f.world.next_entity_id, next);
    assert_eq!(f.world.player_resources[PlayerSlot::ALL[0]], economy);
    assert_eq!(f.world.production_blocks(), []);
    Ok(())
}

/// The exit ring around `f.producer` for the fixture's product: `(left, bottom, right, top)` in
/// cells, the footprint widened by `ceil(terrain_radius + 0.5)` (plan `2026-11-18-inner-radius`
/// D-8), and `step` cells more for outer ring `step`.
fn ring_bounds(f: &Fixture, step: i64) -> Result<(i64, i64, i64, i64), Box<dyn std::error::Error>> {
    let placed = &f.world.map.structures()[&f.producer];
    let radius = f
        .world
        .catalog
        .get(f.product)?
        .default_locomotion
        .terrain_radius
        .raw();
    let margin = (radius + (1_i64 << 31) + (1_i64 << 32) - 1) >> 32;
    let (left, bottom) = (i64::from(placed.top_left.0), i64::from(placed.top_left.1));
    Ok((
        left - margin - step,
        bottom - margin - step,
        left + i64::from(placed.width) - 1 + margin + step,
        bottom + i64::from(placed.height) - 1 + margin + step,
    ))
}

/// The cells of a ring clockwise from its minimum corner: the walk `exits.rs` orders by distance
/// to a rally, or with no rally starts at the cell nearest the map's centre ([`from_map_centre`]).
fn clockwise(bounds: (i64, i64, i64, i64)) -> Vec<(i64, i64)> {
    let (left, bottom, right, top) = bounds;
    let mut cells: Vec<(i64, i64)> = (left..=right).map(|x| (x, bottom)).collect();
    cells.extend((bottom + 1..top).map(|y| (right, y)));
    cells.extend((left..=right).rev().map(|x| (x, top)));
    cells.extend((bottom + 1..top).rev().map(|y| (left, y)));
    cells
}

fn centre(cell: (i64, i64)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_raw((cell.0 << 32) + (1_i64 << 31)),
        SimScalar::from_raw((cell.1 << 32) + (1_i64 << 31)),
    )
}

/// Places a unit of the product on every cell of ring 0, so no ring-0 cell is free.
fn crowd_ring(f: &mut Fixture) -> TestResult {
    for cell in clockwise(ring_bounds(f, 0)?) {
        f.world.spawn_unit(f.product, PlayerId(1), centre(cell))?;
    }
    Ok(())
}

/// The entity `f.world` made last, after a production update that made one.
fn made(f: &Fixture, next: u32) -> SimVec2 {
    assert_eq!(f.world.next_entity_id, next + 1, "one unit was made");
    f.world.entities[&EntityId(next)].position
}

/// B-66, P-5 (D-9): a producer walled in by a ring of 1×1 structures places its unit on the
/// first cell of ring 1, with no rally its cell nearest the map's centre (S-exit-order); the job
/// leaves the queue and the ledger holds. (Replaces `real_structure_ring_preserves_paid_ready_job_until_removal`, whose
/// premise, a stall, the plan removes.)
#[test]
fn a_ringed_producer_places_its_unit_on_the_next_ring() -> TestResult {
    for radius in [SimScalar::from_num(0.375), SimScalar::from_num(1.125)] {
        let mut f = Fixture::new()?;
        {
            let arch = f.world.catalog.get_mut(f.product)?;
            arch.collision_radius = radius;
            arch.default_locomotion.terrain_radius = radius;
        }
        let blocker_type = f
            .world
            .catalog
            .archetypes()
            .find(|a| {
                a.unit_type_id != f.producer_type
                    && matches!(a.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("no second structure")?
            .unit_type_id;
        let arch = f.world.catalog.get_mut(blocker_type)?;
        arch.shape = ShapeKind::BuildingDome {
            footprint_w: 1,
            footprint_h: 1,
            shape: sim_types::FootprintShape::full(1, 1),
        };
        arch.supply_provided = Supply::ZERO;
        arch.collision_radius = SimScalar::from_num(0.4);
        arch.default_locomotion.terrain_radius = SimScalar::from_num(0.4);
        let placed = f.world.map.structures()[&f.producer].clone();
        let min_x = placed.top_left.0 - 1;
        let min_y = placed.top_left.1 - 1;
        let max_x = placed.top_left.0 + u32::from(placed.width);
        let max_y = placed.top_left.1 + u32::from(placed.height);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                if x == min_x || x == max_x || y == min_y || y == max_y {
                    f.world.spawn_structure(blocker_type, PlayerId(0), x, y)?;
                }
            }
        }
        f.admit()?;
        let next = f.world.next_entity_id;
        f.world.update_production_and_buffs();
        assert_eq!(f.world.diagnostics(), []);
        assert_eq!(f.world.production_blocks(), []);
        let expected = centre(from_map_centre(&f, ring_bounds(&f, 1)?)[0]);
        assert_eq!(made(&f, next), expected, "radius {radius:?}");
        assert!(f.world.entities[&f.producer].production_queue.is_empty());
        f.world.validate_supply_ledger()?;
    }
    Ok(())
}

/// B-66, P-5: bodies standing on every cell of ring 0 do not stall production: the unit appears
/// on ring 1's first free cell, with no rally its cell nearest the map's centre (S-exit-order).
#[test]
fn units_crowding_the_ring_do_not_stall_production() -> TestResult {
    let mut f = Fixture::new()?;
    crowd_ring(&mut f)?;
    f.admit()?;
    let next = f.world.next_entity_id;
    f.world.update_production_and_buffs();
    assert_eq!(f.world.diagnostics(), []);
    assert_eq!(
        made(&f, next),
        centre(from_map_centre(&f, ring_bounds(&f, 1)?)[0])
    );
    Ok(())
}

/// P-5 (D-9 rule 2): with a rally, the unit appears on the free cell of ring 0 nearest the rally
/// point; with ring 0 full, on the cell of ring 1 nearest it.
#[test]
fn the_unit_exits_nearest_the_rally_point() -> TestResult {
    let rally = SimVec2::new(SimScalar::from_num(29.3), SimScalar::from_num(14.6));
    let nearest = |bounds| {
        clockwise(bounds)
            .into_iter()
            .min_by_key(|&cell| {
                let at = centre(cell);
                let dx = i128::from(at.x.raw()) - i128::from(rally.x.raw());
                let dy = i128::from(at.y.raw()) - i128::from(rally.y.raw());
                dx * dx + dy * dy
            })
            .map(centre)
    };
    for crowded in [false, true] {
        let mut f = Fixture::new()?;
        f.world.step(&TickBundle {
            tick: Tick(f.world.current_tick + 1),
            commands: vec![sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![f.producer],
                order: sim_types::UnitOrder::SetRally {
                    target: sim_types::RallyTarget::Point(rally),
                    slot: None,
                },
                queue: false,
            }],
            state_checksum: None,
        });
        if crowded {
            crowd_ring(&mut f)?;
        }
        f.admit()?;
        let next = f.world.next_entity_id;
        f.world.update_production_and_buffs();
        assert_eq!(f.world.diagnostics(), []);
        let ring = ring_bounds(&f, i64::from(crowded))?;
        assert_eq!(Some(made(&f, next)), nearest(ring), "crowded {crowded}");
    }
    Ok(())
}

/// The cells of a ring in the order `exits.rs` tries them with no rally (owner answer to Q0140,
/// S-exit-order): the clockwise walk of [`clockwise`], started at the cell whose centre is
/// nearest the centre of `f`'s map (squared fixed-point distance; on a tie, the cell earlier in
/// the clockwise walk).
fn from_map_centre(f: &Fixture, bounds: (i64, i64, i64, i64)) -> Vec<(i64, i64)> {
    let mut cells = clockwise(bounds);
    let centre = (
        i128::from(f.world.map.width()) << 31,
        i128::from(f.world.map.height()) << 31,
    );
    let distance = |cell: &(i64, i64)| {
        let at = centre_raw(*cell);
        let (dx, dy) = (at.0 - centre.0, at.1 - centre.1);
        dx * dx + dy * dy
    };
    let start = (0..cells.len())
        .min_by_key(|&index| (distance(&cells[index]), index))
        .unwrap_or(0);
    cells.rotate_left(start);
    cells
}

/// The centre of `cell` in raw Q32.32 world units.
fn centre_raw(cell: (i64, i64)) -> (i128, i128) {
    (
        (i128::from(cell.0) << 32) + (1_i128 << 31),
        (i128::from(cell.1) << 32) + (1_i128 << 31),
    )
}

/// Trains one fixture product at `producer` with no rally and returns where it appeared.
fn train_at(f: &mut Fixture, producer: EntityId) -> Result<SimVec2, Box<dyn std::error::Error>> {
    f.world
        .try_queue_production(PlayerId(0), &[producer], f.product)?;
    let next = f.world.next_entity_id;
    f.world.update_production_and_buffs();
    assert_eq!(f.world.diagnostics(), []);
    Ok(made(f, next))
}

/// S-exit-order (owner answer to Q0140; plan `2026-12-01-rallies-and-smart-command` Amendment 1):
/// with no rally, the unit appears on the ring-0 cell nearest the map's centre, not on the
/// ring's minimum corner.
#[test]
fn with_no_rally_the_unit_exits_on_the_ring_cell_nearest_the_map_centre() -> TestResult {
    let mut f = Fixture::new()?;
    let ring = ring_bounds(&f, 0)?;
    let expected = from_map_centre(&f, ring)[0];
    assert_ne!(
        expected,
        clockwise(ring)[0],
        "the fixture tells the rules apart"
    );
    let producer = f.producer;
    assert_eq!(train_at(&mut f, producer)?, centre(expected));
    Ok(())
}

/// S-exit-order: two producers placed point-symmetrically about the centre of a symmetric
/// (flat, square) map give point-symmetric exits, so symmetric spawns behave identically.
#[test]
fn mirrored_producers_on_a_symmetric_map_exit_on_mirrored_cells() -> TestResult {
    let mut f = Fixture::new()?;
    let placed = f.world.map.structures()[&f.producer].clone();
    let (width, height) = (f.world.map.width(), f.world.map.height());
    let mirror_x = width - placed.top_left.0 - u32::from(placed.width);
    let mirror_y = height - placed.top_left.1 - u32::from(placed.height);
    let mirrored = f
        .world
        .spawn_structure(f.producer_type, PlayerId(0), mirror_x, mirror_y)?;
    let producer = f.producer;
    let first = train_at(&mut f, producer)?;
    let second = train_at(&mut f, mirrored)?;
    let reflect = |at: SimVec2| {
        SimVec2::new(
            SimScalar::from_i32(i32::try_from(width).unwrap_or(i32::MAX)) - at.x,
            SimScalar::from_i32(i32::try_from(height).unwrap_or(i32::MAX)) - at.y,
        )
    };
    assert_eq!(second, reflect(first));
    Ok(())
}

/// S-exit-order: with the start cell taken, the unit appears on the next cell clockwise from
/// it; with all of ring 0 taken, on ring 1's cell nearest the map's centre.
#[test]
fn blocked_exits_fall_through_clockwise_then_to_the_outer_ring() -> TestResult {
    let mut f = Fixture::new()?;
    let order = from_map_centre(&f, ring_bounds(&f, 0)?);
    f.world
        .spawn_unit(f.product, PlayerId(1), centre(order[0]))?;
    let producer = f.producer;
    assert_eq!(train_at(&mut f, producer)?, centre(order[1]));

    let mut f = Fixture::new()?;
    crowd_ring(&mut f)?;
    let outer = from_map_centre(&f, ring_bounds(&f, 1)?);
    let producer = f.producer;
    assert_eq!(train_at(&mut f, producer)?, centre(outer[0]));
    Ok(())
}
