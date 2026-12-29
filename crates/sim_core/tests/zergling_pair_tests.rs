//! The Zergling pair (plan `2026-12-05-half-unit-supply` WP2, Q0178 (b), B-86).
//!
//! # Responsibility
//! Proves, on the shipped catalogs, that one larva egg of the Zergling analogue makes two units
//! of half a supply each, as 5.0.14's `LarvaTrain` `Train2` (which lists the Zergling twice):
//! - Reference values: the egg's 428.571 ticks, the pool requirement, `count` 2; the row's 25
//!   minerals and half a supply; the egg's price 50 minerals, no gas, one supply.
//! - An egg at 13 / 14 charges 50 and 1 supply and the view shows 14 / 14; on its 429th update
//!   two units with consecutive ids appear within 4 of it, both walk to the spawner's rally, the
//!   egg is gone without a death, each captures half a supply and the total stays 14; one death
//!   leaves 13.5.
//! - At 199.5 / 200 the egg is refused `Larva(Supply)` and nothing changes.
//! - A cancel returns 50 minerals and the supply, and no larva.
//! - A crowded egg waits and then hatches both at once, never one alone.
//!
//! # How it fits
//! Rows are found by their `sc2_analogue` name, never by slug (charter §3.3), in the catalogs
//! loaded from `assets/catalog/`. Behaviour is reached through `SimWorld::step` and
//! `PlayerCommand`; the setup spawns place the starting units.
//!
//! # Invariants
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.

use sim_core::production::{MorphAdmissionError, ProductionAdmissionError, ProductionReceipt};
use sim_core::{SimWorld, UnitArchetype, UnitCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    CombatEventVisual, CommandSubject, EntityId, PlayerCommand, PlayerId, PlayerSlot, PlayerView,
    RallyTarget, SimScalar, SimVec2, Supply, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;
/// The Hatchery analogue's minimum cell (a 5 × 5 footprint, centre 30.5, 40.5).
const HATCHERY_CELL: (u32, u32) = (28, 38);

/// The analogue of a row: its `sc2_analogue` up to the first " (".
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

fn by_analogue(catalog: &UnitCatalog, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalog
        .archetypes()
        .find(|archetype| analogue(archetype) == name)
        .ok_or_else(|| format!("an archetype with the analogue {name}"))?
        .unit_type_id)
}

/// A flat world with the shipped catalogs, a rich player, a completed Hatchery analogue (6
/// supply) with one standing larva, and a Spawning Pool analogue.
struct Field {
    world: SimWorld,
    hatchery: EntityId,
    zergling: UnitTypeId,
    next_spot: i32,
}

impl Field {
    fn new(seed: u64) -> Result<Self, Box<dyn Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, seed, catalogs.units, catalogs.upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 10_000;
        resources.gas = 10_000;
        let hatchery_type = by_analogue(&world.catalog, "Hatchery")?;
        let hatchery =
            world.spawn_structure(hatchery_type, ME, HATCHERY_CELL.0, HATCHERY_CELL.1)?;
        let pool = by_analogue(&world.catalog, "Spawning Pool")?;
        world.spawn_structure(pool, ME, 10, 10)?;
        world.spawn_larva(hatchery)?.ok_or("a place for a larva")?;
        let zergling = by_analogue(&world.catalog, "Zergling")?;
        Ok(Self {
            world,
            hatchery,
            zergling,
            next_spot: 0,
        })
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    fn used(&self) -> Supply {
        self.world.player_resources[PlayerSlot::ALL[0]].supply_used
    }

    fn minerals(&self) -> u32 {
        self.world.player_resources[PlayerSlot::ALL[0]].minerals
    }

    /// A spot along the map's southern edge for the next setup unit.
    fn spot(&mut self) -> SimVec2 {
        let (x, y) = (
            4 + 2 * (self.next_spot % 28),
            56 + 2 * (self.next_spot / 28),
        );
        self.next_spot += 1;
        SimVec2::from_i32(x, y)
    }

    fn unit(&mut self, name: &str) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        let at = self.spot();
        Ok(self.world.spawn_unit(kind, ME, at)?)
    }

    /// Places Drone analogues (one supply each) until `target` is used.
    fn fill_to(&mut self, target: Supply) -> TestResult {
        while self.used() < target {
            self.unit("Drone")?;
        }
        assert_eq!(self.used(), target);
        Ok(())
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) -> TestResult {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(())
    }

    fn command(&mut self, entity: EntityId, order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![entity],
            order,
            queue: false,
        }])
    }

    /// Steps one tick with `Produce` of the Zergling analogue to the Hatchery analogue and
    /// returns its outcome.
    fn produce(
        &mut self,
    ) -> Result<Result<ProductionReceipt, ProductionAdmissionError>, Box<dyn Error>> {
        let (hatchery, zergling) = (self.hatchery, self.zergling);
        self.command(
            hatchery,
            UnitOrder::Produce {
                unit_type: zergling,
            },
        )?;
        Ok(self
            .world
            .production_outcomes()
            .last()
            .ok_or("a production outcome")?
            .result
            .clone())
    }

    fn zerglings(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|e| e.unit_type_id == self.zergling)
            .map(|e| e.id)
            .collect()
    }

    fn view(&self) -> PlayerView {
        let mut view = PlayerView::default();
        self.world.write_player_view(ME, &mut view);
        view
    }
}

/// H2, H3: the egg's spec and the row, and the price one order shows.
#[test]
fn the_pair_follows_starcraft() -> TestResult {
    let field = Field::new(1)?;
    let catalog = &field.world.catalog;
    let larva = catalog.get(field.id("Larva")?)?;
    let row = catalog.get(field.zergling)?;
    let spec = catalog
        .morph_spec(larva, field.zergling)
        .ok_or("the larva's Zergling morph")?;
    assert_eq!(spec.count, 2, "Train2 lists the Zergling twice");
    assert_eq!(spec.whole_ticks(), 429, "24 Normal s, 428.571 ticks");
    assert!(
        (spec.ticks - SimScalar::from_num(24.0 * 25.0 / 1.4)).abs() < SimScalar::from_num(1e-6),
        "exact time"
    );
    let pool = catalog.get(field.id("Spawning Pool")?)?;
    assert_eq!(spec.requires_structures, std::slice::from_ref(&pool.slug));
    assert_eq!(spec.hatch_range, Some(SimScalar::from_i32(4)), "Range 4");
    assert_eq!(
        (row.mineral_cost, row.gas_cost, row.supply_cost),
        (25, 0, Supply::HALF),
        "CostResource Minerals 25, Food -0.5"
    );
    let increment =
        UnitCatalog::morph_increment(larva, row, spec.count).ok_or("the egg's increment")?;
    assert_eq!(
        (increment.minerals, increment.gas, increment.supply),
        (50, 0, Supply::ONE),
        "the egg costs the pair"
    );
    Ok(())
}

/// D-4: the larva's Zergling option is priced at the egg, 50 / 0 / 1, and makes two; the
/// admission charges exactly that.
#[test]
fn the_larva_offers_the_pair_at_the_eggs_price() -> TestResult {
    let mut field = Field::new(2)?;
    field.unit("Overlord")?;
    let view = field.view();
    let option = view
        .options
        .iter()
        .find(|o| o.subject == CommandSubject::Morph(field.zergling))
        .ok_or("the larva's Zergling option")?;
    assert_eq!(
        (option.minerals, option.gas, option.supply, option.count),
        (50, 0, Supply::ONE, 2)
    );
    assert_eq!(option.lock, None);
    let (minerals, used) = (field.minerals(), field.used());
    field.produce()?.map_err(|e| e.to_string())?;
    assert_eq!(field.minerals(), minerals - option.minerals);
    assert_eq!(Some(field.used()), used.checked_add(option.supply));
    Ok(())
}

/// D-6: an egg at 13 / 14 takes the last supply; on its 429th update two units appear together
/// with consecutive ids within 4 of it, take the rally, and hold half a supply each.
#[test]
fn one_egg_hatches_two_on_the_rally() -> TestResult {
    let mut field = Field::new(3)?;
    field.unit("Overlord")?;
    field.fill_to(Supply::whole(13))?;
    let rally = SimVec2::from_i32(50, 30);
    let hatchery = field.hatchery;
    field.command(
        hatchery,
        UnitOrder::SetRally {
            target: RallyTarget::Point(rally),
            slot: None,
        },
    )?;
    let minerals = field.minerals();
    let egg = field.produce()?.map_err(|e| e.to_string())?.producer;
    let admitted = field.world.current_tick;
    assert_eq!(field.minerals(), minerals - 50);
    let view = field.view();
    assert_eq!(
        (view.status.supply_used, view.status.supply_max),
        (Supply::whole(14), Supply::whole(14))
    );
    let egg_at = field.world.entities[&egg].position;
    let next_id = field.world.next_entity_id;
    let mut hatched = None;
    for _ in 0..500 {
        field.step(Vec::new())?;
        if !field.world.entities.contains_key(&egg) {
            hatched = Some(field.world.current_tick - admitted);
            break;
        }
    }
    assert_eq!(
        hatched,
        Some(428),
        "the 429th update counting the admitting one"
    );
    assert!(
        !field
            .world
            .pending_events
            .iter()
            .any(|event| matches!(event, CombatEventVisual::BubbleShatter { .. })),
        "the egg leaves without a death"
    );
    let pair = field.zerglings();
    assert!(next_id <= pair[0].0, "both are new units");
    assert_eq!(
        pair.iter().map(|id| id.0 - pair[0].0).collect::<Vec<_>>(),
        [0, 1],
        "two units with consecutive ids"
    );
    for id in &pair {
        let unit = &field.world.entities[id];
        let reach = unit.position - egg_at;
        assert!(
            reach.length() <= SimScalar::from_i32(4),
            "within the hatch range"
        );
        assert_eq!(unit.captured_supply_used, Supply::HALF);
        assert_eq!(
            unit.order_queue.front(),
            Some(&UnitOrder::Move { target: rally }),
            "the spawner's rally"
        );
    }
    assert_ne!(
        field.world.entities[&pair[0]].position,
        field.world.entities[&pair[1]].position
    );
    assert_eq!(field.used(), Supply::whole(14));
    field.world.entities.get_mut(&pair[0]).ok_or("one")?.hp = SimScalar::ZERO;
    field.step(Vec::new())?;
    assert_eq!(field.used(), Supply::from_halves(27));
    assert_eq!(field.view().status.supply_used.to_string(), "13.5");
    Ok(())
}

/// D-3, H2 (`WaitForFood 0`): at 199.5 / 200 the egg's one supply does not fit; it is refused at
/// once and nothing changes.
#[test]
fn an_egg_without_its_supply_is_refused_and_changes_nothing() -> TestResult {
    let mut field = Field::new(4)?;
    for _ in 0..25 {
        field.unit("Overlord")?;
    }
    field.fill_to(Supply::whole(199))?;
    let at = field.spot();
    field.world.spawn_unit(field.zergling, ME, at)?;
    assert_eq!(field.used(), Supply::from_halves(399));
    let before = field.world.compute_checksum();
    let (hatchery, zergling) = (field.hatchery, field.zergling);
    field.world.process_commands(&TickBundle {
        tick: Tick(field.world.current_tick + 1),
        commands: vec![PlayerCommand {
            player_id: ME,
            entities: vec![hatchery],
            order: UnitOrder::Produce {
                unit_type: zergling,
            },
            queue: false,
        }],
        state_checksum: None,
    });
    let outcome = field
        .world
        .production_outcomes()
        .last()
        .ok_or("an outcome")?
        .result
        .clone();
    assert_eq!(
        outcome.err(),
        Some(ProductionAdmissionError::Larva(
            MorphAdmissionError::Supply {
                used: Supply::from_halves(399),
                required: Supply::ONE,
                capacity: Supply::whole(200),
            }
        ))
    );
    assert_eq!(field.world.compute_checksum(), before, "nothing changed");
    Ok(())
}

/// Amendment 1 D-9: a cancel returns the egg's 50 minerals and its supply; the egg dies and no
/// larva returns.
#[test]
fn a_cancelled_egg_returns_the_pairs_price() -> TestResult {
    let mut field = Field::new(5)?;
    field.unit("Overlord")?;
    let (minerals, used) = (field.minerals(), field.used());
    let egg = field.produce()?.map_err(|e| e.to_string())?.producer;
    field.step(Vec::new())?;
    field.command(egg, UnitOrder::CancelMorph)?;
    assert_eq!(field.minerals(), minerals);
    assert_eq!(field.used(), used);
    field.step(Vec::new())?;
    assert!(!field.world.entities.contains_key(&egg), "the egg died");
    assert_eq!(field.zerglings(), []);
    let larva = field.id("Larva")?;
    assert!(
        field
            .world
            .entities
            .values()
            .all(|e| e.unit_type_id != larva),
        "no larva returns"
    );
    Ok(())
}

/// D-6, V-b: an egg with room for one unit but not two waits whole, and hatches both on the
/// update a second place frees.
///
/// The hatch search tries the egg's centre, then rings 0.5, 1.0, … 4.0 out in eight directions.
/// Held Zergling analogues (radius 0.375, so two overlap closer than 0.75) stand on each of the
/// eight rays at 1.0, 1.75, 2.5, 3.25 and 4.0: every ring point is covered and the centre is
/// free. The first product takes the centre, which then covers the 0.5 ring, so the second finds
/// no place. Removing the blocker at 1.0 on one ray frees that ring point for the second. The
/// larva's morphs look no further here: the shipped ones find both places past so thin a crowd.
#[test]
fn a_crowded_egg_hatches_both_or_none() -> TestResult {
    let mut field = Field::new(6)?;
    let larva = field.id("Larva")?;
    for spec in &mut field.world.catalog.get_mut(larva)?.capabilities.morphs {
        spec.hatch_crowd_range = None;
    }
    field.unit("Overlord")?;
    let egg = field.produce()?.map_err(|e| e.to_string())?.producer;
    let egg_at = field.world.entities[&egg].position;
    // The egg outlives its spawner (an orphan egg hatches all the same); with the Hatchery
    // analogue razed, every ring point stands on open ground.
    let hatchery = field.hatchery;
    field
        .world
        .entities
        .get_mut(&hatchery)
        .ok_or("the hatchery")?
        .hp = SimScalar::ZERO;
    field.step(Vec::new())?;
    assert!(!field.world.entities.contains_key(&hatchery));
    let mut blockers = Vec::new();
    let mut first_ray = None;
    for direction in 0..8 {
        let angle = sim_types::SimAngle::from_degrees(45 * direction);
        let unit = SimVec2::new(angle.cos(), angle.sin());
        // Quarters of a world unit: 1.0, 1.75, 2.5, 3.25, 4.0.
        for quarters in [4, 7, 10, 13, 16] {
            let at = egg_at + unit * (SimScalar::from_i32(quarters) / SimScalar::from_i32(4));
            let id = field.world.spawn_unit(field.zergling, ME, at)?;
            if direction == 0 && quarters == 4 {
                first_ray = Some(id);
            }
            blockers.push(id);
        }
    }
    let opener = first_ray.ok_or("a blocker at 1.0 on the +x ray")?;
    field.step(vec![PlayerCommand {
        player_id: ME,
        entities: blockers.clone(),
        order: UnitOrder::HoldPosition,
        queue: false,
    }])?;
    let hatched = |field: &Field| -> Vec<EntityId> {
        field
            .zerglings()
            .into_iter()
            .filter(|id| !blockers.contains(id))
            .collect()
    };
    for _ in 0..440 {
        field.step(Vec::new())?;
        assert!(hatched(&field).is_empty(), "never one alone");
    }
    assert!(
        field.world.entities.contains_key(&egg),
        "the crowded egg waits"
    );
    field
        .world
        .entities
        .get_mut(&opener)
        .ok_or("the opener")?
        .hp = SimScalar::ZERO;
    field.step(Vec::new())?;
    field.step(Vec::new())?;
    assert_eq!(hatched(&field).len(), 2, "both hatch together");
    assert!(!field.world.entities.contains_key(&egg));
    Ok(())
}
