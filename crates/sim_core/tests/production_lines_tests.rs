//! Modules that add production lines (Q0295, 5.0.14's Reactor): a structure beside a module
//! trains two units at a time.
//!
//! Every world here is built from the shipped catalog: the module is the structure that carries
//! `extra_lines`, the producer the first structure it serves, and every price, time and supply is
//! the catalog's. No identity is named. After every tick the world's diagnostics and its supply
//! ledger are checked, so no job loses or doubles its supply.

use sim_core::economy::GameCommandError;
use sim_core::production::construction::BuildRejection;
use sim_core::production::{ProductionBlock, ProductionItem, ProductionJob};
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, ModuleLinkView, PlayerCommand, PlayerId, PlayerSlot, PlayerView, ShapeKind,
    SimScalar, SimVec2, SiteRefusal, Supply, Tick, TickBundle, UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ME: PlayerId = PlayerId(0);
/// The producer's minimum corner; its footprint is 3 by 3 cells.
const BAY: (u32, u32) = (20, 20);

struct Fixture {
    world: SimWorld,
    bay: EntityId,
    bay_type: UnitTypeId,
    module_type: UnitTypeId,
    /// A unit the producer trains, with no prerequisite.
    product: UnitTypeId,
}

impl Fixture {
    /// Open ground with a supply provider, one finished producer at [`BAY`] and a full bank.
    fn new() -> TestResult<Self> {
        let catalogs = sim_fixtures::shipped_catalogs();
        let units = &catalogs.units;
        let module = units
            .archetypes()
            .find(|a| a.capabilities.extra_lines.is_some())
            .ok_or("no module")?;
        let spec = module.capabilities.extra_lines.as_ref().ok_or("a spec")?;
        assert_eq!(spec.lines, 1);
        let bay = units.get_by_slug(&spec.serves[0]).ok_or("a producer")?;
        let product = bay
            .trains_units
            .iter()
            .filter_map(|slug| units.get_by_slug(slug))
            .find(|unit| unit.requires_structures.is_empty())
            .ok_or("a product")?
            .unit_type_id;
        let hall = units
            .archetypes()
            .find(|a| a.faction == bay.faction && a.capabilities.is_resource_dropoff)
            .ok_or("a hall")?
            .unit_type_id;
        let (bay_type, module_type) = (bay.unit_type_id, module.unit_type_id);
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world =
            SimWorld::with_catalogs(map, 295, units.clone(), catalogs.upgrades.clone())?;
        world.spawn_structure(hall, ME, 4, 4)?;
        let bay = world.spawn_structure(bay_type, ME, BAY.0, BAY.1)?;
        let bank = &mut world.player_resources[PlayerSlot::ALL[0]];
        (bank.minerals, bank.gas) = (5_000, 5_000);
        let mut fixture = Self {
            world,
            bay,
            bay_type,
            module_type,
            product,
        };
        fixture.tick()?;
        Ok(fixture)
    }

    /// [`Self::new`] with a finished module against the producer's right edge.
    fn with_module() -> TestResult<(Self, EntityId)> {
        let mut f = Self::new()?;
        let module = f.module_at(BAY.0 + 3, BAY.1)?;
        f.tick()?;
        Ok((f, module))
    }

    fn module_at(&mut self, x: u32, y: u32) -> TestResult<EntityId> {
        Ok(self.world.spawn_structure(self.module_type, ME, x, y)?)
    }

    fn step(&mut self, orders: Vec<(EntityId, UnitOrder)>) -> TestResult {
        let commands = orders
            .into_iter()
            .map(|(entity, order)| PlayerCommand {
                player_id: ME,
                entities: vec![entity],
                order,
                queue: false,
            })
            .collect();
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        assert_eq!(self.world.diagnostics(), []);
        self.world.validate_supply_ledger()?;
        Ok(())
    }

    fn tick(&mut self) -> TestResult {
        self.step(Vec::new())
    }

    fn ticks(&mut self, count: u32) -> TestResult {
        (0..count).try_for_each(|_| self.tick())
    }

    fn train(&mut self, count: u32) -> TestResult {
        for _ in 0..count {
            self.world
                .try_queue_production(ME, &[self.bay], self.product)?;
        }
        Ok(())
    }

    fn queue_of(&self, structure: EntityId) -> Vec<ProductionJob> {
        let queue = &self.world.entities[&structure].production_queue;
        queue.iter().copied().collect()
    }

    fn queue(&self) -> Vec<ProductionJob> {
        self.queue_of(self.bay)
    }

    fn running(&self) -> Vec<bool> {
        self.queue().iter().map(|job| job.in_production).collect()
    }

    fn trained(&self) -> Vec<EntityId> {
        let entities = self.world.entities.values();
        entities
            .filter(|entity| entity.unit_type_id == self.product)
            .map(|entity| entity.id)
            .collect()
    }

    fn build_time(&self) -> TestResult<u32> {
        Ok(self.world.catalog.get(self.product)?.build_time_ticks)
    }

    /// Minerals, gas and supply used, in half units.
    fn bank(&self) -> (u32, u32, u32) {
        let bank = &self.world.player_resources[PlayerSlot::ALL[0]];
        (bank.minerals, bank.gas, bank.supply_used.halves())
    }

    fn view(&self) -> PlayerView {
        let mut view = PlayerView::default();
        self.world.write_player_view(ME, &mut view);
        view
    }

    fn links(&self) -> Vec<(EntityId, Option<EntityId>)> {
        let links = self.view().module_links;
        links
            .iter()
            .map(|link| (link.module, link.serves))
            .collect()
    }

    /// Destroys `structure` and lets the tick remove it.
    fn destroy(&mut self, structure: EntityId) -> TestResult {
        let entity = self.world.entities.get_mut(&structure);
        entity.ok_or("already gone")?.hp = SimScalar::ZERO;
        self.tick()?;
        assert!(!self.world.entities.contains_key(&structure));
        Ok(())
    }
}

#[test]
fn two_units_take_the_time_of_one_and_leave_together() -> TestResult {
    let time = {
        let mut alone = Fixture::new()?;
        alone.train(2)?;
        let time = alone.build_time()?;
        alone.ticks(time)?;
        assert_eq!(alone.trained().len(), 1, "one line without a module");
        time
    };
    let (mut f, _) = Fixture::with_module()?;
    f.train(4)?;
    f.tick()?;
    assert_eq!(f.running(), [true, true, false, false]);
    let supply = f.world.catalog.get(f.product)?.supply_cost;
    let held: Vec<_> = f.queue().iter().map(|job| job.reserved_supply).collect();
    assert_eq!(held, [supply, supply, Supply::ZERO, Supply::ZERO]);
    f.ticks(time - 2)?;
    assert_eq!(f.trained(), []);
    f.tick()?;
    let first = f.trained();
    assert_eq!(first.len(), 2, "both on the tick the first is due");
    let [a, b] = [first[0], first[1]].map(|id| f.world.entities[&id].position);
    let radius = f.world.catalog.get(f.product)?.collision_radius;
    assert!(
        a.distance_sq(b) >= (radius + radius) * (radius + radius) - SimScalar::from_num(0.01),
        "each has its own exit: {a:?} {b:?}"
    );
    f.ticks(time)?;
    assert_eq!(f.trained().len(), 4);
    assert_eq!(f.queue(), []);
    Ok(())
}

/// Two jobs admitted at different times end at different times, and a job that ends hands its line
/// to the next in the queue while the other runs on.
#[test]
fn each_line_keeps_its_own_time() -> TestResult {
    let (mut f, _) = Fixture::with_module()?;
    let time = f.build_time()?;
    f.train(1)?;
    f.ticks(10)?;
    f.train(2)?;
    f.tick()?;
    let left: Vec<_> = f.queue().iter().map(|job| job.remaining_ticks).collect();
    assert_eq!(left, [time - 11, time - 1, time]);
    f.ticks(time - 11)?;
    assert_eq!(f.trained().len(), 1);
    f.tick()?;
    assert_eq!(f.running(), [true, true]);
    let left: Vec<_> = f.queue().iter().map(|job| job.remaining_ticks).collect();
    assert_eq!(left, [9, time - 1]);
    Ok(())
}

#[test]
fn a_lost_module_sends_the_second_unit_back_to_waiting_and_loses_nothing() -> TestResult {
    let (mut f, module) = Fixture::with_module()?;
    let time = f.build_time()?;
    let supply = f.world.catalog.get(f.product)?.supply_cost.halves();
    let (minerals, gas, used) = f.bank();
    f.train(2)?;
    let paid = f.bank();
    f.ticks(20)?;
    f.destroy(module)?;
    f.tick()?;
    assert_eq!(f.running(), [true, false]);
    let queue = f.queue();
    assert_eq!(queue[0].remaining_ticks, time - 22);
    assert_eq!(queue[1].remaining_ticks, time - 20, "its progress stays");
    assert_eq!(queue[1].reserved_supply, Supply::ZERO);
    assert_eq!(f.bank().2, used + supply, "one unit's supply is held");
    // It goes on from where it stood once the first has left.
    f.ticks(time - 22)?;
    assert_eq!(f.trained().len(), 1);
    f.ticks(time - 20)?;
    assert_eq!(f.trained().len(), 2);
    assert_eq!(f.bank(), (paid.0, paid.1, used + supply + supply));

    // Cancelled while it waits with its progress, it returns its whole price.
    let (mut f, module) = Fixture::with_module()?;
    f.train(2)?;
    f.ticks(20)?;
    f.destroy(module)?;
    f.tick()?;
    let cancel = |job_index| UnitOrder::CancelProduction { job_index };
    f.step(vec![(f.bay, cancel(1))])?;
    f.step(vec![(f.bay, cancel(0))])?;
    assert_eq!(f.bank(), (minerals, gas, used));
    Ok(())
}

#[test]
fn either_of_the_two_can_be_cancelled_for_its_whole_price() -> TestResult {
    for cancelled in [0, 1] {
        let (mut f, _) = Fixture::with_module()?;
        let time = f.build_time()?;
        let before = f.bank();
        f.train(1)?;
        let one = f.bank();
        f.ticks(5)?;
        f.train(1)?;
        f.ticks(5)?;
        let kept = f.queue()[1 - cancelled].remaining_ticks;
        let job_index = u32::try_from(cancelled)?;
        f.step(vec![(f.bay, UnitOrder::CancelProduction { job_index })])?;
        let (minerals, gas, _) = f.bank();
        assert_eq!((minerals, gas), (one.0, one.1), "one price came back");
        assert_eq!(f.running(), [true]);
        assert_eq!(f.queue()[0].remaining_ticks, kept - 1, "the other runs on");
        f.ticks(time)?;
        assert_eq!(f.trained().len(), 1);
        let supply = f.world.catalog.get(f.product)?.supply_cost.halves();
        assert_eq!(f.bank().2, before.2 + supply);
    }
    Ok(())
}

/// With supply for one of two, the second waits and says so while the first runs on; it starts on
/// the first tick on which its supply fits.
#[test]
fn with_supply_for_one_the_second_waits_for_it() -> TestResult {
    let (mut f, _) = Fixture::with_module()?;
    let supply = f.world.catalog.get(f.product)?.supply_cost.halves();
    let mut filler = Vec::new();
    while f.world.player_resources[PlayerSlot::ALL[0]]
        .supply_max
        .halves()
        >= f.bank().2 + supply + supply
    {
        let row = i32::try_from(filler.len())?;
        let place = SimVec2::from_i32(2 + row % 40, 40 + row / 40);
        filler.push(f.world.spawn_unit(f.product, ME, place)?);
    }
    f.train(3)?;
    f.ticks(3)?;
    assert_eq!(f.running(), [true, false, false]);
    let producer = f.bay;
    assert_eq!(
        f.world.production_blocks(),
        [ProductionBlock::SupplyWait { producer }]
    );
    let first = f.queue()[0].remaining_ticks;
    let view = f.view();
    let queue = view.queue_of(f.bay).ok_or("a queue")?;
    assert!(queue.supply_blocked && !queue.exit_blocked);
    let shown: Vec<_> = view.jobs_of(queue).iter().map(|job| job.running).collect();
    assert_eq!(shown, [true, false, false]);
    f.destroy(filler[0])?;
    f.tick()?;
    assert_eq!(f.running(), [true, true, false]);
    assert_eq!(f.queue()[0].remaining_ticks, first - 2, "it never stopped");
    Ok(())
}

/// One module serves one structure and one structure has one module: chosen by the lowest ID, kept
/// while both stand, and found anew when one is gone.
#[test]
fn modules_and_structures_pair_one_to_one_and_stay_paired() -> TestResult {
    let mut f = Fixture::new()?;
    // bay | first | other bay, and a second module above the bay.
    let first = f.module_at(BAY.0 + 3, BAY.1)?;
    let other = f.world.spawn_structure(f.bay_type, ME, BAY.0 + 5, BAY.1)?;
    f.tick()?;
    assert_eq!(f.links(), [(first, Some(f.bay))], "the lower ID");
    assert_eq!(f.world.production_lines(f.bay), 2);
    assert_eq!(f.world.production_lines(other), 1);
    let second = f.module_at(BAY.0, BAY.1 + 3)?;
    f.tick()?;
    assert_eq!(
        f.links(),
        [(first, Some(f.bay)), (second, None)],
        "the bay has its module, and the second touches nothing else"
    );
    f.destroy(f.bay)?;
    f.tick()?;
    assert_eq!(f.links(), [(first, Some(other)), (second, None)]);
    // The bay comes back where it stood: the first stays with its structure.
    f.bay = f.world.spawn_structure(f.bay_type, ME, BAY.0, BAY.1)?;
    f.tick()?;
    assert_eq!(f.links(), [(first, Some(other)), (second, Some(f.bay))]);
    for structure in [f.bay, other] {
        assert_eq!(f.world.production_lines(structure), 2);
        for _ in 0..2 {
            f.world.try_queue_production(ME, &[structure], f.product)?;
        }
    }
    f.tick()?;
    for structure in [f.bay, other] {
        assert!(f.queue_of(structure).iter().all(|job| job.in_production));
    }
    Ok(())
}

/// A corner is no edge, another player's structure and one the module does not serve are no
/// partners, and a module without a partner adds nothing and says so.
#[test]
fn a_module_that_touches_nothing_it_serves_adds_nothing() -> TestResult {
    let mut f = Fixture::new()?;
    let corner = f.module_at(BAY.0 + 3, BAY.1 + 3)?;
    f.world
        .spawn_structure(f.bay_type, PlayerId(1), BAY.0 + 5, BAY.1 + 2)?;
    f.train(2)?;
    f.tick()?;
    assert_eq!(f.running(), [true, false]);
    let view = f.view();
    let link = ModuleLinkView {
        module: corner,
        serves: None,
        extra_lines: 1,
    };
    assert_eq!(view.module_links, [link]);
    assert_eq!(view.module_link(corner), Some(&link));
    assert_eq!(view.module_serving(f.bay), None);
    Ok(())
}

/// A module goes only where it would serve a structure: the preview, the order and the arrival
/// agree. A foundation holds its place beside the structure but adds nothing yet.
#[test]
fn a_module_is_placed_only_where_it_serves() -> TestResult {
    let mut f = Fixture::new()?;
    let preview = |f: &Fixture, x, y| f.world.preview_site(ME, f.module_type, x, y);
    let refused = Err(SiteRefusal::NothingToServe);
    assert_eq!(preview(&f, 30, 30), refused);
    assert_eq!(preview(&f, BAY.0 + 3, BAY.1 + 3), refused, "a corner");
    assert_eq!(preview(&f, BAY.0 + 3, BAY.1 + 2), Ok(()), "one cell");
    assert_eq!(preview(&f, BAY.0 - 2, BAY.1 - 1), Ok(()));
    let units = &f.world.catalog;
    let module = units.get(f.module_type)?;
    let worker = units
        .archetypes()
        .find(|a| a.can_raise(module))
        .ok_or("nobody raises the module")?
        .unit_type_id;
    assert!(matches!(module.shape, ShapeKind::BuildingDome { .. }));
    let workers = [18, 16].map(|x| f.world.spawn_unit(worker, ME, SimVec2::from_i32(x, 25)));
    let [builder, rival] = workers;
    let (builder, rival) = (builder?, rival?);
    let build = |cell_x, cell_y| UnitOrder::Build {
        structure_type: f.module_type,
        cell_x,
        cell_y,
    };
    let (near, far) = (build(BAY.0, BAY.1 + 3), build(30, 30));
    // Both are ordered to the one bay; the rival walks to the far side.
    let round = build(BAY.0, BAY.1 - 2);
    f.step(vec![(builder, near), (rival, round)])?;
    let refusal = |f: &Fixture| {
        f.world
            .game_command_outcomes()
            .last()
            .map(|o| o.result.clone())
    };
    assert!(refusal(&f).is_some_and(|result| result.is_ok()));
    f.step(vec![(rival, far)])?;
    assert_eq!(
        refusal(&f),
        Some(Err(GameCommandError::Build(BuildRejection::NothingToServe)))
    );
    let mut foundation = None;
    for _ in 0..400 {
        f.tick()?;
        let mut entities = f.world.entities.values();
        foundation = entities
            .find(|entity| entity.unit_type_id == f.module_type)
            .map(|entity| (entity.id, entity.is_completed));
        if foundation.is_some() {
            break;
        }
    }
    assert!(foundation.is_some_and(|(_, completed)| !completed));
    assert_eq!(
        preview(&f, BAY.0 + 3, BAY.1),
        refused,
        "the bay has its module"
    );
    f.train(2)?;
    f.tick()?;
    assert_eq!(f.running(), [true, false], "a foundation adds nothing");
    let time = f.world.catalog.get(f.module_type)?.build_time_ticks;
    f.ticks(time + 5)?;
    f.train(2)?;
    f.tick()?;
    assert_eq!(f.running(), [true, true]);
    Ok(())
}

/// The added line trains units only: research runs beside a unit when it is in front, and waits
/// for the front when it is behind one.
#[test]
fn the_added_line_takes_units_only() -> TestResult {
    let (mut f, _) = Fixture::with_module()?;
    let slug = f.world.catalog.get(f.bay_type)?.slug.clone();
    let upgrades = &f.world.upgrade_catalog;
    let upgrade = upgrades
        .upgrades()
        .find(|upgrade| upgrade.researched_at == slug)
        .ok_or("nothing is researched there")?;
    let research = ProductionItem::Research(upgrade.upgrade_id);
    let id = upgrade.upgrade_id;
    for required in upgrade.requires_structures.clone() {
        let required = f.world.catalog.get_by_slug(&required).ok_or("a row")?;
        let required = required.unit_type_id;
        f.world.spawn_structure(required, ME, 30, 4)?;
    }
    f.train(1)?;
    f.world.try_queue_research(ME, &[f.bay], id)?;
    f.train(1)?;
    f.tick()?;
    assert_eq!(f.running(), [true, false, false], "nothing overtakes");
    f.ticks(f.build_time()?)?;
    assert_eq!(f.queue()[0].item, research);
    assert_eq!(f.running(), [true, true]);
    f.ticks(f.build_time()?)?;
    assert_eq!(f.trained().len(), 2, "the unit does not wait for research");
    assert_eq!(f.queue().len(), 1);
    Ok(())
}

/// The same orders give the same state, tick by tick, through a module's whole life.
#[test]
fn a_replayed_match_with_a_module_has_the_same_checksums() -> TestResult {
    let run = || -> TestResult<Vec<u64>> {
        let (mut f, module) = Fixture::with_module()?;
        let mut sums = Vec::new();
        let unit_type = f.product;
        for tick in 0..400 {
            let mut orders = Vec::new();
            if tick % 60 == 0 {
                orders.push((f.bay, UnitOrder::Produce { unit_type }));
                orders.push((f.bay, UnitOrder::Produce { unit_type }));
            }
            if tick == 70 {
                orders.push((f.bay, UnitOrder::CancelProduction { job_index: 1 }));
            }
            if tick == 250 {
                let module = f.world.entities.get_mut(&module).ok_or("a module")?;
                module.hp = SimScalar::ZERO;
            }
            f.step(orders)?;
            sums.push(f.world.compute_checksum());
        }
        Ok(sums)
    };
    assert_eq!(run()?, run()?);
    Ok(())
}
