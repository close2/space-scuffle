//! Structure carriers: the Command Center and Planetary Fortress analogues' transport (plan
//! `2026-12-07-transport-unload-cadence` Amendment 1, A1.6, P-A10 to P-A16, P-A22; B-309).
//!
//! # Responsibility
//! Proves, through `PlayerCommand` on the shipped catalogs, that a structure whose row carries a
//! [`sim_types::TransportSpec`] behaves as 5.0.14's `CommandCenterTransport`:
//! - Load All calls in the owner's nearest eligible units within its search radius, up to its
//!   free room, and they walk in and board (P-A10, P-A11);
//! - only the listed passenger types board, at admission and at the door (P-A12);
//! - Unload All with a period of 0 sets everyone with ground down on one tick (P-A10, P-A16);
//! - its passengers survive its death (no `CargoDeath`, P-A13);
//! - it keeps them through a morph into a carrier that holds them and refuses a morph into one
//!   that does not (P-A14);
//! - Neosteel Armor's analogue adds five slots for its owner only (P-A15).
//!
//! # How it fits
//! `unload_cadence_tests` covers the unit carriers' cadence and the unload here,
//! `load_orders_tests` boarding, `transport_ownership_tests` the carrier transaction and deaths
//! with `CargoDeath`. Rows are found by their `sc2_inspiration` analogue, never by slug
//! (charter §3.3); every count and range is read back from the spec.
//!
//! # Invariants
//! No step raises a diagnostic, and every scenario gives one checksum under the movement order
//! rotations 0, 1 and 7 (P-A22).

use sim_core::economy::{GameCommandError, GameCommandReceipt, TaskEventKind};
use sim_core::production::MorphAdmissionError;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, Tick, TickBundle,
    TransportSpec, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The command hall's cell: its 5×5 footprint covers cells 20 to 24, centre (22.5, 22.5).
const HALL_CELL: u32 = 20;
/// The command hall's centre, world units.
const CENTRE: (f64, f64) = (22.5, 22.5);
/// The movement order rotations every scenario is replayed under (P-A22).
const ROTATIONS: [u32; 3] = [0, 1, 7];

fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A flat world with the shipped catalogs, two rich players and a completed command hall.
struct Hall {
    world: SimWorld,
    hall: EntityId,
}

impl Hall {
    fn new(rotation: u32) -> Result<Self, Box<dyn Error>> {
        let catalogs = sim_fixtures::shipped_catalogs();
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 43, catalogs.units, catalogs.upgrades)?;
        world.set_movement_order_rotation(rotation);
        for slot in PlayerSlot::ALL.into_iter().take(2) {
            let resources = &mut world.player_resources[slot];
            resources.minerals = 5_000;
            resources.gas = 5_000;
        }
        let kind = Self::id_in(&world, "Command Center")?;
        let hall = world.spawn_structure(kind, ME, HALL_CELL, HALL_CELL)?;
        Ok(Self { world, hall })
    }

    fn id_in(world: &SimWorld, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        Ok(world
            .catalog
            .archetypes()
            .find(|archetype| analogue(archetype) == name)
            .ok_or_else(|| format!("an archetype with the analogue {name}"))?
            .unit_type_id)
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        Self::id_in(&self.world, name)
    }

    /// The hall's effective spec, as the simulation reads it.
    fn spec(&self) -> Result<TransportSpec, Box<dyn Error>> {
        let kind = self.world.entities[&self.hall].unit_type_id;
        Ok(self
            .world
            .catalog
            .get(kind)?
            .capabilities
            .transport
            .clone()
            .ok_or("the hall carries")?)
    }

    /// The hall's radius plus its `max_unload_range`: the landing bound (D-A7).
    fn landing_bound(&self) -> Result<SimScalar, Box<dyn Error>> {
        let kind = self.world.entities[&self.hall].unit_type_id;
        Ok(self.spec()?.max_unload_range + self.world.catalog.get(kind)?.collision_radius)
    }

    fn worker(&mut self, owner: PlayerId, x: f64, y: f64) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id("SCV")?;
        Ok(self.world.spawn_unit(kind, owner, at(x, y))?)
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) -> Result<Option<Outcome>, Box<dyn Error>> {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .map(|outcome| outcome.result.clone()))
    }

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn order(
        &mut self,
        player: PlayerId,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?
        .ok_or_else(|| "an outcome".into())
    }

    /// Steps one tick with the plain (non-game) `order` from the owner to `entities`, which
    /// reports no outcome.
    fn plain(&mut self, entities: &[EntityId], order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?;
        Ok(())
    }

    fn aboard(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|entity| entity.transport_carrier() == Some(self.hall))
            .map(|entity| entity.id)
            .collect()
    }

    /// Five of the owner's workers in a row south of the hall, inside its search radius.
    fn five_workers(&mut self) -> Result<Vec<EntityId>, Box<dyn Error>> {
        (0..5)
            .map(|index| self.worker(ME, 20.5 + f64::from(index), 16.5))
            .collect()
    }

    /// Loads the five workers by Load All and waits until they are aboard.
    fn load_five(&mut self) -> Result<Vec<EntityId>, Box<dyn Error>> {
        let workers = self.five_workers()?;
        let hall = self.hall;
        assert_eq!(
            self.order(ME, &[hall], UnitOrder::LoadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        for _ in 0..300 {
            if self.aboard().len() == workers.len() {
                break;
            }
            self.step(Vec::new())?;
        }
        assert_eq!(self.aboard(), workers, "all five walked in and boarded");
        Ok(workers)
    }

    /// The front order of `id`.
    fn front(&self, id: EntityId) -> Option<UnitOrder> {
        self.world.entities[&id].order_queue.front().cloned()
    }
}

/// Runs `scenario` under every rotation and checks it gives one checksum (P-A22).
fn under_rotations(scenario: impl Fn(u32) -> Result<u64, Box<dyn Error>>) -> TestResult {
    let sums = ROTATIONS
        .iter()
        .map(|&rotation| scenario(rotation))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        sums.windows(2).all(|pair| pair[0] == pair[1]),
        "one checksum under rotations {ROTATIONS:?}: {sums:x?}"
    );
    Ok(())
}

/// Asserts that every one of `ids` stands alive, outside any carrier, within `bound` of the hall's
/// centre, and clear of the hall's contour (the chamfered 5×5 contour leaves its corner cells
/// free, so a passenger may stand on one).
fn assert_set_down(hall: &Hall, ids: &[EntityId], bound: SimScalar) {
    let centre = at(CENTRE.0, CENTRE.1);
    for id in ids {
        let entity = &hall.world.entities[id];
        assert!(entity.is_alive(), "{id:?} alive");
        assert!(!entity.is_loaded_in_transport(), "{id:?} set down");
        let gap = entity.position.distance(centre);
        assert!(gap <= bound, "{id:?} within the edge bound: {gap}");
        assert!(
            gap > SimScalar::from_num(2.5),
            "{id:?} clear of the contour: {:?}",
            entity.position
        );
    }
}

/// P-A10, P-A16: a command hall given Load All takes five workers in; Unload All sets all five
/// down on the same tick on legal ground around it, within its edge bound.
#[test]
fn a_command_center_loads_and_unloads_its_workers() -> TestResult {
    under_rotations(|rotation| {
        let mut hall = Hall::new(rotation)?;
        assert_eq!(hall.spec()?.unload_period_ticks, 0, "no UnloadPeriod (S14)");
        let workers = hall.load_five()?;
        let id = hall.hall;
        assert_eq!(
            hall.order(ME, &[id], UnitOrder::UnloadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        assert_eq!(hall.aboard(), [], "everyone down on the order's tick");
        let bound = hall.landing_bound()?;
        assert_set_down(&hall, &workers, bound);
        assert!(hall.world.entities[&id].unload_here.is_none());
        Ok(hall.world.compute_checksum())
    })
}

/// P-A11: Load All calls the nearest eligible units within the radius, ties by id, up to the free
/// room; units out of radius, of another type or of another player are not called, and a unit
/// already on its way counts against the room and keeps its order.
#[test]
fn load_all_calls_the_nearest_eligible_units() -> TestResult {
    under_rotations(|rotation| {
        let mut hall = Hall::new(rotation)?;
        let spec = hall.spec()?;
        let radius = f64::from(spec.load_all_radius.ok_or("Load All")?.to_f32());
        let edge = 2.75;
        // Already on its way: given a Load before the Load All.
        let walking = hall.worker(ME, 22.5, 14.5)?;
        let hall_id = hall.hall;
        assert_eq!(
            hall.order(ME, &[walking], UnitOrder::Load { carrier: hall_id })?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        // Nearest first; two equally near (8.5), the tie broken by id; one farther, in radius.
        let tie_a = hall.worker(ME, 22.5, 31.0)?;
        let tie_b = hall.worker(ME, 31.0, 22.5)?;
        let close = hall.worker(ME, 22.5, 26.5)?;
        let near = hall.worker(ME, 22.5, 28.0)?;
        let middle = hall.worker(ME, 29.0, 22.5)?;
        let far = hall.worker(ME, 12.5, 22.5)?;
        // Beyond the radius from the edge, another type, another player.
        let outside = hall.worker(ME, CENTRE.0 + edge + radius + 1.5, 22.5)?;
        let soldier_kind = hall.id("Marine")?;
        let soldier = hall.world.spawn_unit(soldier_kind, ME, at(26.5, 26.5))?;
        let foe = hall.worker(FOE, 18.0, 22.5)?;
        assert_eq!(
            hall.order(ME, &[hall_id], UnitOrder::LoadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        let called = |hall: &Hall, id| hall.front(id) == Some(UnitOrder::Load { carrier: hall_id });
        // Room for five: the walker plus the four nearest, the last of them the tie's lower id.
        for id in [walking, close, near, middle, tie_a] {
            assert!(called(&hall, id), "{id:?} called");
        }
        for id in [tie_b, far, outside, soldier, foe] {
            assert!(!called(&hall, id), "{id:?} not called");
        }
        assert_eq!(hall.front(hall_id), None, "the order ended at once");
        Ok(hall.world.compute_checksum())
    })
}

/// P-A12: a type not on the passenger list is refused with `PassengerNotAccepted` at admission
/// and at the door; an empty list accepts any.
#[test]
fn only_listed_passengers_board() -> TestResult {
    let mut hall = Hall::new(0)?;
    let hall_id = hall.hall;
    let soldier_kind = hall.id("Marine")?;
    let soldier = hall.world.spawn_unit(soldier_kind, ME, at(22.5, 16.5))?;
    assert_eq!(
        hall.order(ME, &[soldier], UnitOrder::Load { carrier: hall_id })?,
        Err(GameCommandError::PassengerNotAccepted {
            carrier: hall_id,
            passenger: soldier,
        }),
        "refused at admission"
    );
    // An empty list accepts any: the soldier is admitted and walks in.
    let kind = hall.world.entities[&hall_id].unit_type_id;
    let listed = hall.spec()?.passenger_types;
    let set_list = |hall: &mut Hall, list: std::sync::Arc<[UnitTypeId]>| -> TestResult {
        hall.world
            .catalog
            .get_mut(kind)?
            .capabilities
            .transport
            .as_mut()
            .ok_or("a spec")?
            .passenger_types = list;
        Ok(())
    };
    set_list(&mut hall, std::sync::Arc::from([]))?;
    assert_eq!(
        hall.order(ME, &[soldier], UnitOrder::Load { carrier: hall_id })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    // The list comes back before it arrives: it is refused at the door.
    set_list(&mut hall, listed.clone())?;
    let mut refused = false;
    for _ in 0..200 {
        hall.step(Vec::new())?;
        refused |= hall.world.task_events().iter().any(|event| {
            event.entity == soldier && event.kind == TaskEventKind::CarrierUnavailable
        });
        if refused {
            break;
        }
    }
    assert!(refused, "refused at the door");
    assert_eq!(hall.aboard(), []);
    // With the empty list it boards.
    set_list(&mut hall, std::sync::Arc::from([]))?;
    assert_eq!(
        hall.order(ME, &[soldier], UnitOrder::Load { carrier: hall_id })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    hall.idle(200)?;
    assert_eq!(hall.aboard(), [soldier], "an empty list accepts any");
    Ok(())
}

/// P-A13: a command hall without `CargoDeath` dies with five aboard: all five stand alive on
/// legal ground around it on that tick.
#[test]
fn a_command_centers_workers_survive_its_death() -> TestResult {
    under_rotations(|rotation| {
        let mut hall = Hall::new(rotation)?;
        assert!(!hall.spec()?.cargo_death, "no CargoDeath (S14, S15)");
        let workers = hall.load_five()?;
        let bound = hall.landing_bound()?;
        let id = hall.hall;
        hall.world.entities.get_mut(&id).ok_or("the hall")?.hp = SimScalar::ZERO;
        hall.step(Vec::new())?;
        assert!(!hall.world.entities.contains_key(&id), "the hall is reaped");
        assert_set_down(&hall, &workers, bound);
        Ok(hall.world.compute_checksum())
    })
}

/// P-A14 (Q0195 U-7): a command hall with five aboard morphs into the Planetary Fortress
/// analogue and keeps them; its morph into the Orbital Command analogue is refused while anyone
/// is aboard and admitted once it is empty.
#[test]
fn a_loaded_command_center_morphs_only_into_a_carrier() -> TestResult {
    let mut hall = Hall::new(0)?;
    for (name, cell) in [("Engineering Bay", (40, 40)), ("Barracks", (40, 48))] {
        let kind = hall.id(name)?;
        hall.world.spawn_structure(kind, ME, cell.0, cell.1)?;
    }
    let workers = hall.load_five()?;
    let hall_id = hall.hall;
    let orbital = hall.id("Orbital Command")?;
    assert_eq!(
        hall.order(ME, &[hall_id], UnitOrder::Morph { into: orbital })?,
        Err(MorphAdmissionError::CarriesPassengers(hall_id).into()),
        "the Orbital analogue carries nobody"
    );
    let fortress = hall.id("Planetary Fortress")?;
    assert_eq!(
        hall.order(ME, &[hall_id], UnitOrder::Morph { into: fortress })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    hall.idle(900)?;
    assert_eq!(hall.world.entities[&hall_id].unit_type_id, fortress);
    assert_eq!(hall.aboard(), workers, "it kept them");
    // Empty, a command hall may morph into the Orbital analogue.
    let mut empty = Hall::new(0)?;
    let kind = empty.id("Barracks")?;
    empty.world.spawn_structure(kind, ME, 40, 48)?;
    empty.load_five()?;
    let id = empty.hall;
    assert_eq!(
        empty.order(ME, &[id], UnitOrder::UnloadAll)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    assert_eq!(empty.aboard(), []);
    assert_eq!(
        empty.order(ME, &[id], UnitOrder::Morph { into: orbital })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    Ok(())
}

/// P-A15 (S16): after Neosteel Armor's analogue, the owner's command halls hold ten at
/// admission, at the door and in `CarrierView::capacity`; the other player's still five.
#[test]
fn neosteel_armor_adds_five_slots() -> TestResult {
    let mut hall = Hall::new(0)?;
    let base = hall.spec()?;
    let kind = hall.world.entities[&hall.hall].unit_type_id;
    let foe_hall = hall.world.spawn_structure(kind, FOE, 40, 40)?;
    let slug = hall
        .world
        .upgrade_catalog
        .upgrades()
        .find(|upgrade| upgrade.display_name == "Neosteel Armor")
        .ok_or("the Neosteel Armor analogue")?
        .slug
        .clone();
    hall.world.research_upgrade(ME, &slug)?;
    let capacity = |hall: &Hall, viewer: PlayerId, carrier: EntityId| {
        let mut view = sim_types::PlayerView::default();
        hall.world.write_player_view(viewer, &mut view);
        view.carriers
            .iter()
            .find(|seen| seen.entity == carrier)
            .map(|seen| seen.capacity)
    };
    let hall_id = hall.hall;
    assert_eq!(capacity(&hall, ME, hall_id), Some(base.cargo_space + 5));
    assert_eq!(capacity(&hall, FOE, foe_hall), Some(base.cargo_space));
    // Ten workers board by one Load: admission and the door take ten.
    let workers: Vec<EntityId> = (0..10)
        .map(|index| hall.worker(ME, 18.5 + f64::from(index), 16.5))
        .collect::<Result<_, _>>()?;
    assert_eq!(
        hall.order(ME, &workers, UnitOrder::Load { carrier: hall_id })?,
        Ok(GameCommandReceipt::Accepted { recipients: 10 })
    );
    hall.idle(400)?;
    assert_eq!(hall.aboard().len(), 10, "ten aboard");
    // The other player's hall still takes five: six are refused at admission.
    let foes: Vec<EntityId> = (0..6)
        .map(|index| hall.worker(FOE, 36.5 + f64::from(index), 34.5))
        .collect::<Result<_, _>>()?;
    assert_eq!(
        hall.order(FOE, &foes, UnitOrder::Load { carrier: foe_hall })?,
        Err(GameCommandError::CarrierFull {
            carrier: foe_hall,
            free: base.cargo_space,
            needed: 6,
        })
    );
    Ok(())
}

/// P-A16 (D-A8): with a period of 0, one tick sets down everyone with ground; those without stay
/// aboard, and only a tick on which nobody lands counts toward the patience.
#[test]
fn a_zero_period_sets_everyone_down_at_once() -> TestResult {
    let mut hall = Hall::new(0)?;
    let workers = hall.load_five()?;
    let hall_id = hall.hall;
    // The bound is shrunk to 2.9 so that only the four corner cells of the footprint remain
    // (2.83 from the centre; the chamfered contour leaves them free), and two of them are
    // taken by the owner's units holding position.
    let kind = hall.world.entities[&hall_id].unit_type_id;
    hall.world
        .catalog
        .get_mut(kind)?
        .capabilities
        .transport
        .as_mut()
        .ok_or("a spec")?
        .max_unload_range = SimScalar::from_num(0.15);
    let bound = hall.landing_bound()?;
    let blockers_kind = hall.id("Marine")?;
    for (x, y) in [(20.5, 20.5), (24.5, 24.5)] {
        let blocker = hall.world.spawn_unit(blockers_kind, ME, at(x, y))?;
        hall.plain(&[blocker], UnitOrder::HoldPosition)?;
    }
    assert_eq!(
        hall.order(ME, &[hall_id], UnitOrder::UnloadAll)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    let down: Vec<EntityId> = workers
        .iter()
        .copied()
        .filter(|id| !hall.world.entities[id].is_loaded_in_transport())
        .collect();
    assert_eq!(down.len(), 2, "both free spots taken on one tick: {down:?}");
    // A spot is judged by the exact contour; the terrain clamp then sets the body beside the
    // chamfer to the precision of its field, 1/64 units.
    let beside = SimScalar::from_num(1.0 / 32.0);
    assert_set_down(&hall, &down, bound + beside);
    assert_eq!(hall.aboard().len(), 3, "the rest stay aboard");
    // The first tick landed someone, so the patience counts from the next.
    let mut gave_up = None;
    for step in 1..120 {
        hall.step(Vec::new())?;
        if hall
            .world
            .task_events()
            .iter()
            .any(|event| event.entity == hall_id && event.kind == TaskEventKind::NoUnloadSpace)
        {
            gave_up = Some(step);
            break;
        }
    }
    assert_eq!(
        gave_up,
        Some(51),
        "patience counts only ticks without a landing"
    );
    assert_eq!(hall.aboard().len(), 3);
    Ok(())
}

/// P-A17 (A1.7, S17, S18): the Overlord analogue is refused its transport morph without a Lair
/// analogue; with one it pays 25/25, becomes the cocoon, may move, and 375 updates after the
/// admitting one counted in is the transport form with an 8-slot spec. The plain Overlord
/// analogue carries nobody.
#[test]
fn the_overlord_morphs_into_a_transport() -> TestResult {
    let mut hall = Hall::new(0)?;
    let overlord_kind = hall.id("Overlord")?;
    let ferry = hall.id("Overlord Transport")?;
    let cocoon = hall.id("Transport Overlord Cocoon")?;
    let lair = hall.id("Lair")?;
    let overlord = hall.world.spawn_unit(overlord_kind, ME, at(40.5, 20.5))?;
    let marine_kind = hall.id("Marine")?;
    let marine = hall.world.spawn_unit(marine_kind, ME, at(40.5, 24.5))?;
    assert_eq!(
        hall.order(ME, &[marine], UnitOrder::Load { carrier: overlord })?,
        Err(GameCommandError::NotACarrier(overlord)),
        "the plain Overlord analogue carries nobody"
    );
    assert_eq!(
        hall.order(ME, &[overlord], UnitOrder::Morph { into: ferry })?,
        Err(MorphAdmissionError::MissingPrerequisite(lair).into()),
        "HaveLair"
    );
    hall.world.spawn_structure(lair, ME, 44, 44)?;
    let wealth = |hall: &Hall| {
        let resources = hall.world.player_resources[PlayerSlot::ALL[0]];
        (resources.minerals, resources.gas)
    };
    let before = wealth(&hall);
    assert_eq!(
        hall.order(ME, &[overlord], UnitOrder::Morph { into: ferry })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    assert_eq!(wealth(&hall), (before.0 - 25, before.1 - 25), "25/25");
    assert_eq!(hall.world.entities[&overlord].unit_type_id, cocoon);
    let start = hall.world.entities[&overlord].position;
    hall.plain(
        &[overlord],
        UnitOrder::Move {
            target: at(40.5, 40.5),
        },
    )?;
    // The admitting update and the move's update count.
    let mut updates = 2;
    while hall.world.entities[&overlord].unit_type_id != ferry {
        hall.step(Vec::new())?;
        updates += 1;
        assert!(updates <= 400, "the morph ends");
    }
    assert_eq!(updates, 375, "21 Normal s");
    assert!(
        hall.world.entities[&overlord].position.distance(start) > SimScalar::ONE,
        "the cocoon moved"
    );
    let spec = hall
        .world
        .catalog
        .get(ferry)?
        .capabilities
        .transport
        .clone()
        .ok_or("the transport form carries")?;
    assert_eq!(
        (spec.cargo_space, spec.max_cargo_count, spec.max_cargo_size),
        (8, 8, 8)
    );
    assert_eq!(
        hall.order(ME, &[marine], UnitOrder::Load { carrier: overlord })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    Ok(())
}
