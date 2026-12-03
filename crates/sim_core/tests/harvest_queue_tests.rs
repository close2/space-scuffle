//! A harvest yields to orders queued behind it after the worker's next delivery (plan
//! `2026-12-03-harvest-yields-to-queued-orders`, B-284).
//!
//! # Responsibility
//! Proves D-1 and D-2 of the plan on the public tick API: an order queued (Shift) behind a
//! `Harvest` runs once the worker has delivered the trip it is on. An empty worker (walking to
//! its node, waiting in its line or gathering) gathers, returns and delivers first (Q0171's
//! default (a): it mines once); a carrying worker delivers and never gathers again under that
//! order; `ReturnCargo` with an order behind it ends at its delivery; with nothing queued the
//! cycle never ends, as before. Exhaustion keeps the queue until the trip ends, and the yield is
//! the same under every movement order rotation (P-14).
//!
//! # How it fits
//! Worlds come from `sim_fixtures` with the shipped catalog on a flat map, as the harvest timing
//! tests build them; the worker, the hall and any structure are found by capability, and every
//! time and amount is read from the catalog's resource rows. "Twin" is the same world without
//! the queued order, stepped in lockstep. Behaviour is driven by `PlayerCommand`s; setup may
//! place entities, set a bank, and (P-10 only) empty a node, as another worker's last take would.
//!
//! # Invariants
//! Ticks are simulation ticks; a tick's number is `SimWorld::current_tick` after its step.
//! Positions are fixed-point world units. The exact tick a yielded worker starts walking its
//! queued order is the movement phase's, so no test pins it (plan §6).

use std::error::Error;

use sim_core::catalog::{ResourceHarvest, UnitArchetype};
use sim_core::economy::{GameCommandReceipt, TaskEventKind};
use sim_core::{Cargo, SimWorld, UnitTask};
use sim_map::{CliffLevel, GameMap, MapCell, ResourceNode};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, ResourceKind, ResourceNodeId, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};

type TestResult = Result<(), Box<dyn Error>>;
/// A builder of a bench and its one worker, for the rotation runs of P-14.
type Build = fn() -> Result<(SimWorld, EntityId), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
/// The most ticks any one leg of a test may take before it is called a failure.
const LIMIT: u32 = 2_000;
/// The field every bench mines first.
const FIELD: (u32, u32) = (16, 4);
/// A second field, within a worker's acquire radius of the first.
const SECOND_FIELD: (u32, u32) = (16, 9);
/// Where a worker spawns: away from the field, so it walks before it gathers.
const START: (i32, i32) = (10, 14);
/// Where the queued `Move` leads.
const AWAY: (i32, i32) = (30, 30);
/// Where P-7's structure is laid, its minimum corner.
const SITE: (u32, u32) = (24, 20);

fn at((x, y): (i32, i32)) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn away() -> UnitOrder {
    UnitOrder::Move { target: at(AWAY) }
}

fn node(kind: ResourceKind, cell: (u32, u32), remaining: u32) -> ResourceNode {
    let centre = |v: u32| SimScalar::from_num(v) + SimScalar::HALF;
    ResourceNode {
        pos: SimVec2::new(centre(cell.0), centre(cell.1)),
        kind,
        remaining,
        cell,
        placed: None,
    }
}

/// The first archetype of `world`'s catalog that `test` accepts.
fn find(
    world: &SimWorld,
    test: impl Fn(&UnitArchetype) -> bool,
    what: &'static str,
) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|a| test(a))
        .map(|a| a.unit_type_id)
        .ok_or(what)?)
}

/// The mineral harvest of `world`'s catalog.
fn mineral(world: &SimWorld) -> Result<ResourceHarvest, Box<dyn Error>> {
    Ok(*world
        .catalog
        .placement_rules()
        .harvest(ResourceKind::Mineral)
        .ok_or("no mineral harvest row")?)
}

/// A flat 40 × 40 world on the shipped catalog with mineral fields of 1,000 at `fields`, a
/// depot of `ME` at (2, 2), one worker at each of `workers`, and the bank emptied.
fn bench(
    fields: &[(u32, u32)],
    workers: &[(i32, i32)],
) -> Result<(SimWorld, Vec<EntityId>), Box<dyn Error>> {
    let nodes = fields
        .iter()
        .map(|&cell| node(ResourceKind::Mineral, cell, 1_000))
        .collect();
    let map = GameMap::from_cells(
        40,
        40,
        vec![MapCell::default_ground(CliffLevel(0)); 1600],
        nodes,
        Vec::new(),
    )?;
    let mut world = sim_fixtures::try_world(map, 11)?;
    let worker_type = find(
        &world,
        |a| a.capabilities.harvester.is_some(),
        "a harvester",
    )?;
    let hall = find(
        &world,
        |a| a.is_resource_dropoff && a.requires_structures.is_empty(),
        "a depot",
    )?;
    world.spawn_structure(hall, ME, 2, 2)?;
    let ids = workers
        .iter()
        .map(|&cell| world.spawn_unit(worker_type, ME, at(cell)))
        .collect::<Result<Vec<_>, _>>()?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    world.player_resources[PlayerSlot::ALL[0]].gas = 0;
    Ok((world, ids))
}

fn command(entities: Vec<EntityId>, order: UnitOrder, queue: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: ME,
        entities,
        order,
        queue,
    }
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
    assert_eq!(world.diagnostics(), []);
}

/// Steps one tick with `commands` and checks that every one was accepted.
fn accepted(world: &mut SimWorld, commands: Vec<PlayerCommand>) -> TestResult {
    step(world, commands);
    for outcome in world.game_command_outcomes() {
        if !matches!(outcome.result, Ok(GameCommandReceipt::Accepted { .. })) {
            return Err(format!("refused: {outcome:?}").into());
        }
    }
    Ok(())
}

/// Steps until `done`, at most [`LIMIT`] ticks; fails at the limit.
fn until(world: &mut SimWorld, what: &str, done: impl Fn(&SimWorld) -> bool) -> TestResult {
    for _ in 0..LIMIT {
        if done(world) {
            return Ok(());
        }
        step(world, Vec::new());
    }
    if done(world) {
        Ok(())
    } else {
        Err(format!("never: {what}").into())
    }
}

fn front(world: &SimWorld, id: EntityId) -> Option<UnitOrder> {
    world.entities[&id].order_queue.front().cloned()
}

fn orders(world: &SimWorld, id: EntityId) -> Vec<UnitOrder> {
    world.entities[&id].order_queue.iter().cloned().collect()
}

fn minerals(world: &SimWorld) -> u32 {
    world.player_resources[PlayerSlot::ALL[0]].minerals
}

fn remaining(world: &SimWorld, node: ResourceNodeId) -> u32 {
    world.map.resources()[node.0 as usize].remaining
}

fn harvest(target: ResourceNodeId) -> UnitOrder {
    UnitOrder::Harvest { target }
}

/// What lockstep compares of one worker: where it is, what it holds, and its task.
fn worker_state(world: &SimWorld, id: EntityId) -> (SimVec2, Option<Cargo>, UnitTask) {
    let entity = &world.entities[&id];
    (entity.position, entity.cargo, entity.task)
}

/// Gives `worker` the queued `order` in `world` while `twin` steps the same tick without it.
fn shift_beside_twin(
    world: &mut SimWorld,
    twin: &mut SimWorld,
    worker: EntityId,
    order: UnitOrder,
) -> TestResult {
    accepted(world, vec![command(vec![worker], order, true)])?;
    step(twin, Vec::new());
    Ok(())
}

/// Steps `world` and its `twin` together until `worker` delivers in the twin; returns that tick.
///
/// On every earlier tick each of `watched` (which includes `worker`) is the same in both worlds
/// and so is the bank; on the delivery tick `worker` has delivered in `world` too, the banks
/// agree, and the world's `Harvest` has ended while the twin's goes on.
fn lockstep_to_delivery(
    world: &mut SimWorld,
    twin: &mut SimWorld,
    worker: EntityId,
    watched: &[EntityId],
) -> Result<u32, Box<dyn Error>> {
    for &id in watched {
        assert_eq!(worker_state(world, id), worker_state(twin, id));
    }
    let mut carried = twin.entities[&worker].cargo.is_some();
    for _ in 0..LIMIT {
        step(world, Vec::new());
        step(twin, Vec::new());
        let tick = world.current_tick;
        assert_eq!(minerals(world), minerals(twin), "tick {tick}");
        let delivered = carried && twin.entities[&worker].cargo.is_none();
        carried = twin.entities[&worker].cargo.is_some();
        if delivered {
            assert_eq!(world.entities[&worker].cargo, None, "tick {tick}");
            assert!(matches!(
                front(twin, worker),
                Some(UnitOrder::Harvest { .. })
            ));
            return Ok(tick);
        }
        for &id in watched {
            assert_eq!(
                worker_state(world, id),
                worker_state(twin, id),
                "tick {tick}, worker {id:?}"
            );
            assert!(
                matches!(front(world, id), Some(UnitOrder::Harvest { .. })),
                "tick {tick}: the harvest waits for the delivery"
            );
        }
    }
    Err("the twin never delivered".into())
}

/// After its yield: `worker` walks to [`AWAY`] holding nothing and gathering nothing while
/// `node` keeps what it had, then stands there with no order.
fn walks_away_without_mining(
    world: &mut SimWorld,
    worker: EntityId,
    node: ResourceNodeId,
) -> TestResult {
    assert_eq!(
        orders(world, worker),
        [away()],
        "the queued order is the front"
    );
    let left = remaining(world, node);
    let target = at(AWAY);
    for _ in 0..LIMIT {
        let entity = &world.entities[&worker];
        assert_eq!(entity.cargo, None);
        assert_eq!(entity.task.gather_ticks, 0);
        assert_eq!(remaining(world, node), left, "it never mines again");
        if (entity.position - target).length_sq() < SimScalar::ONE && entity.order_queue.is_empty()
        {
            return Ok(());
        }
        step(world, Vec::new());
    }
    Err("the worker never reached the point".into())
}

/// A bench whose one worker has just been told to harvest [`FIELD`] and is walking to it, empty.
fn walking_empty() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let (mut world, workers) = bench(&[FIELD], &[START])?;
    let worker = workers[0];
    accepted(
        &mut world,
        vec![command(vec![worker], harvest(ResourceNodeId(0)), false)],
    )?;
    step(&mut world, Vec::new());
    let entity = &world.entities[&worker];
    if entity.cargo.is_some() || entity.task.gather_ticks > 0 || entity.task.wait_ticks > 0 {
        return Err("the worker is not walking to its node".into());
    }
    Ok((world, worker))
}

/// P-1 (D-1, rule 2, Q0171 default (a)): an empty worker walking to its node, given a queued
/// `Move`, is its twin's equal up to its first delivery; on that tick the `Move` is its front
/// order; it reaches the point and gathers nothing more.
#[test]
fn an_empty_worker_mines_once_then_moves() -> TestResult {
    let (mut world, worker) = walking_empty()?;
    let (mut twin, _) = walking_empty()?;
    shift_beside_twin(&mut world, &mut twin, worker, away())?;
    assert_eq!(orders(&world, worker), [harvest(ResourceNodeId(0)), away()]);
    lockstep_to_delivery(&mut world, &mut twin, worker, &[worker])?;
    assert_eq!(minerals(&world), mineral(&world)?.amount, "one load banked");
    walks_away_without_mining(&mut world, worker, ResourceNodeId(0))
}

/// Three workers on one field: the first gathering, the other two waiting in its line.
fn line() -> Result<(SimWorld, [EntityId; 3]), Box<dyn Error>> {
    let (mut world, ids) = bench(&[FIELD], &[(12, 3), (12, 5), (12, 7)])?;
    accepted(
        &mut world,
        vec![command(ids.clone(), harvest(ResourceNodeId(0)), false)],
    )?;
    until(&mut world, "one gathering and two in line", |w| {
        let gathering = ids
            .iter()
            .filter(|id| w.entities[*id].task.gather_ticks > 0)
            .count();
        let waiting = ids
            .iter()
            .filter(|id| w.entities[*id].task.wait_ticks > 0)
            .count();
        gathering == 1 && waiting == 2
    })?;
    Ok((world, [ids[0], ids[1], ids[2]]))
}

/// P-2 (D-1, rule 2): a queued `Move` given to a worker waiting in the line, and to the worker
/// gathering, changes nothing until that worker's delivery: the gather keeps its time and the
/// line grants the field in the same order to every worker; then the `Move` runs.
#[test]
fn a_queued_order_waits_for_the_gather_and_the_delivery() -> TestResult {
    for gatherer in [false, true] {
        let (mut world, ids) = line()?;
        let (mut twin, _) = line()?;
        let chosen = *ids
            .iter()
            .find(|id| (world.entities[*id].task.gather_ticks > 0) == gatherer)
            .ok_or("no such worker")?;
        shift_beside_twin(&mut world, &mut twin, chosen, away())?;
        lockstep_to_delivery(&mut world, &mut twin, chosen, &ids)?;
        assert_eq!(front(&world, chosen), Some(away()), "gatherer {gatherer}");
        assert_eq!(orders(&world, chosen).len(), 1, "gatherer {gatherer}");
    }
    Ok(())
}

/// A bench whose worker has taken its first load and is one tick into its `ReturnDelay` wait.
fn carrying_waiting() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let (mut world, worker) = walking_empty()?;
    until(&mut world, "a load", |w| {
        w.entities[&worker].cargo.is_some()
    })?;
    step(&mut world, Vec::new());
    if world.entities[&worker].task.return_ticks == 0 {
        return Err("the worker is not waiting".into());
    }
    Ok((world, worker))
}

/// A bench whose worker carries its first load and is walking it to the depot.
fn carrying_walking() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let (mut world, worker) = carrying_waiting()?;
    until(&mut world, "the walk to the depot", |w| {
        let entity = &w.entities[&worker];
        entity.cargo.is_some() && entity.task.return_ticks == 0 && entity.task.depot.is_some()
    })?;
    step(&mut world, Vec::new());
    Ok((world, worker))
}

/// P-3 (D-1, rule 3): a carrying worker given a queued `Move` during its `ReturnDelay` and
/// while it walks to the depot is its twin's equal through the delivery and then moves; the
/// field never loses another load to it.
#[test]
fn a_carrying_worker_delivers_then_moves() -> TestResult {
    for build in [carrying_waiting, carrying_walking] {
        let (mut world, worker) = build()?;
        let (mut twin, _) = build()?;
        shift_beside_twin(&mut world, &mut twin, worker, away())?;
        lockstep_to_delivery(&mut world, &mut twin, worker, &[worker])?;
        walks_away_without_mining(&mut world, worker, ResourceNodeId(0))?;
    }
    Ok(())
}

/// P-4 (D-1): `Harvest` and a queued `Move` given together to a carrying worker: it delivers
/// first, then moves, and never gathers.
#[test]
fn a_harvest_given_with_cargo_and_a_queue_only_delivers() -> TestResult {
    let (mut world, worker) = carrying_walking()?;
    let left = remaining(&world, ResourceNodeId(0));
    accepted(
        &mut world,
        vec![
            command(vec![worker], harvest(ResourceNodeId(0)), false),
            command(vec![worker], away(), true),
        ],
    )?;
    assert_eq!(orders(&world, worker), [harvest(ResourceNodeId(0)), away()]);
    for _ in 0..LIMIT {
        if world.entities[&worker].cargo.is_none() {
            break;
        }
        assert_eq!(world.entities[&worker].task.gather_ticks, 0);
        step(&mut world, Vec::new());
    }
    assert_eq!(world.entities[&worker].cargo, None, "delivered");
    assert_eq!(remaining(&world, ResourceNodeId(0)), left);
    walks_away_without_mining(&mut world, worker, ResourceNodeId(0))
}

/// P-5 (D-1, rule 5): with nothing queued the cycle never ends: after each of three
/// deliveries the worker's only order is still its `Harvest`.
#[test]
fn without_a_queue_the_cycle_never_ends() -> TestResult {
    let (mut world, worker) = walking_empty()?;
    let mut deliveries = 0;
    let mut carried = false;
    for _ in 0..(LIMIT * 3) {
        step(&mut world, Vec::new());
        assert_eq!(orders(&world, worker), [harvest(ResourceNodeId(0))]);
        let carrying = world.entities[&worker].cargo.is_some();
        if carried && !carrying {
            deliveries += 1;
            if deliveries == 3 {
                return Ok(());
            }
        }
        carried = carrying;
    }
    Err(format!("{deliveries} deliveries").into())
}

/// P-6 (D-2): `ReturnCargo` with a queued `Move` delivers, then the `Move` is the front and no
/// `Harvest` is issued; without a queue it resumes its last node, as before.
#[test]
fn return_cargo_yields_to_its_queue() -> TestResult {
    let (mut world, worker) = carrying_walking()?;
    accepted(
        &mut world,
        vec![
            command(vec![worker], UnitOrder::ReturnCargo, false),
            command(vec![worker], away(), true),
        ],
    )?;
    until(&mut world, "the delivery", |w| {
        w.entities[&worker].cargo.is_none()
    })?;
    walks_away_without_mining(&mut world, worker, ResourceNodeId(0))?;

    let (mut world, worker) = carrying_walking()?;
    accepted(
        &mut world,
        vec![command(vec![worker], UnitOrder::ReturnCargo, false)],
    )?;
    until(&mut world, "the delivery", |w| {
        w.entities[&worker].cargo.is_none()
    })?;
    assert_eq!(
        orders(&world, worker),
        [harvest(ResourceNodeId(0))],
        "it resumes its last node"
    );
    Ok(())
}

/// The cheapest structure `worker` can raise that needs no other structure and no special
/// ground: neither a depot nor an extractor; the lowest id on a tie.
fn plain_structure(world: &SimWorld, worker: EntityId) -> Result<UnitArchetype, Box<dyn Error>> {
    let builder = world.catalog.get(world.entities[&worker].unit_type_id)?;
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            builder.can_raise(a)
                && a.requires_structures.is_empty()
                && a.placement_requires.is_empty()
                && !a.is_resource_dropoff
                && !a.capabilities.is_gas_extractor
        })
        .min_by_key(|a| (a.mineral_cost, a.gas_cost, a.unit_type_id))
        .ok_or("no plain structure the worker raises")?
        .clone())
}

/// P-7 (D-1, the motivating case): a mining worker given a Shift-queued, affordable `Build`
/// delivers its trip, then walks to the site and lays the foundation.
#[test]
fn a_queued_build_runs_after_the_trip() -> TestResult {
    let (mut world, worker) = walking_empty()?;
    let structure = plain_structure(&world, worker)?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = structure.mineral_cost;
    world.player_resources[PlayerSlot::ALL[0]].gas = structure.gas_cost;
    let build = UnitOrder::Build {
        structure_type: structure.unit_type_id,
        cell_x: SITE.0,
        cell_y: SITE.1,
    };
    accepted(&mut world, vec![command(vec![worker], build.clone(), true)])?;
    let laid = |w: &SimWorld| {
        w.entities
            .values()
            .any(|e| e.unit_type_id == structure.unit_type_id)
    };
    let mut carried = false;
    for _ in 0..LIMIT {
        step(&mut world, Vec::new());
        let carrying = world.entities[&worker].cargo.is_some();
        if carried && !carrying {
            assert_eq!(
                front(&world, worker),
                Some(build.clone()),
                "the build is next"
            );
            return until(&mut world, "the foundation", laid);
        }
        carried = carrying;
        assert!(!laid(&world), "no foundation before the delivery");
        assert_eq!(
            orders(&world, worker),
            [harvest(ResourceNodeId(0)), build.clone()]
        );
    }
    Err("the worker never delivered".into())
}

/// P-10 (D-1, unchanged paths): a worker whose field is exhausted under it, with a `Move`
/// queued, moves on to the next field in reach keeping its queue and yields at that trip's
/// delivery; with no field in reach the order ends with `ResourceExhausted` and the `Move` runs
/// at once. Setup empties the field, as another worker's last take would.
#[test]
fn exhaustion_keeps_the_queue_until_the_trip_ends() -> TestResult {
    let (mut world, workers) = bench(&[FIELD, SECOND_FIELD], &[START])?;
    let worker = workers[0];
    accepted(
        &mut world,
        vec![
            command(vec![worker], harvest(ResourceNodeId(0)), false),
            command(vec![worker], away(), true),
        ],
    )?;
    world.map.resources_mut()[0].remaining = 0;
    until(&mut world, "the move to the next field", |w| {
        front(w, worker) != Some(harvest(ResourceNodeId(0)))
    })?;
    assert_eq!(
        orders(&world, worker),
        [harvest(ResourceNodeId(1)), away()],
        "moved on, queue kept"
    );
    until(&mut world, "a load", |w| {
        w.entities[&worker].cargo.is_some()
    })?;
    while world.entities[&worker].cargo.is_some() {
        assert_eq!(orders(&world, worker), [harvest(ResourceNodeId(1)), away()]);
        step(&mut world, Vec::new());
        assert!(world.current_tick < LIMIT * 2, "never delivered");
    }
    walks_away_without_mining(&mut world, worker, ResourceNodeId(1))?;

    let (mut world, workers) = bench(&[FIELD], &[START])?;
    let worker = workers[0];
    accepted(
        &mut world,
        vec![
            command(vec![worker], harvest(ResourceNodeId(0)), false),
            command(vec![worker], away(), true),
        ],
    )?;
    world.map.resources_mut()[0].remaining = 0;
    let exhausted = |w: &SimWorld| {
        w.task_events()
            .iter()
            .any(|event| event.entity == worker && event.kind == TaskEventKind::ResourceExhausted)
    };
    for _ in 0..LIMIT {
        step(&mut world, Vec::new());
        if exhausted(&world) {
            assert_eq!(orders(&world, worker), [away()], "the Move runs at once");
            return Ok(());
        }
        assert_eq!(orders(&world, worker), [harvest(ResourceNodeId(0)), away()]);
    }
    Err("the order never ended with ResourceExhausted".into())
}

/// P-13 (D-1): a `Harvest` on a second field queued behind a `Harvest` on the first mines the
/// first once, then the second on every later trip.
#[test]
fn a_queued_harvest_switches_nodes_after_one_trip() -> TestResult {
    let (mut world, workers) = bench(&[FIELD, SECOND_FIELD], &[START])?;
    let worker = workers[0];
    let load = mineral(&world)?.amount;
    accepted(
        &mut world,
        vec![
            command(vec![worker], harvest(ResourceNodeId(0)), false),
            command(vec![worker], harvest(ResourceNodeId(1)), true),
        ],
    )?;
    let mut deliveries = 0;
    let mut carried = false;
    for _ in 0..(LIMIT * 3) {
        step(&mut world, Vec::new());
        let carrying = world.entities[&worker].cargo.is_some();
        if carried && !carrying {
            deliveries += 1;
            assert_eq!(orders(&world, worker), [harvest(ResourceNodeId(1))]);
            if deliveries == 3 {
                assert_eq!(remaining(&world, ResourceNodeId(0)), 1_000 - load);
                assert_eq!(remaining(&world, ResourceNodeId(1)), 1_000 - 2 * load);
                return Ok(());
            }
        }
        carried = carrying;
    }
    Err(format!("{deliveries} deliveries").into())
}

/// The checksum after every tick of `scenario` run under movement order `rotation`.
fn checksums(build: Build, rotation: u32) -> Result<Vec<u64>, Box<dyn Error>> {
    let (mut world, worker) = build()?;
    world.set_movement_order_rotation(rotation);
    accepted(&mut world, vec![command(vec![worker], away(), true)])?;
    let mut sums = Vec::new();
    for _ in 0..600 {
        step(&mut world, Vec::new());
        sums.push(world.compute_checksum());
    }
    if !world.entities[&worker].order_queue.is_empty() && front(&world, worker) != Some(away()) {
        return Err("the scenario never yielded".into());
    }
    Ok(sums)
}

/// P-14: P-1's and P-3's worlds give the same checksum on every tick under movement order
/// rotations 0, 1 and 7.
#[test]
fn the_yield_is_the_same_under_every_rotation() -> TestResult {
    let builds: [Build; 3] = [walking_empty, carrying_waiting, carrying_walking];
    for build in builds {
        let reference = checksums(build, 0)?;
        for rotation in [1, 7] {
            assert_eq!(
                checksums(build, rotation)?,
                reference,
                "rotation {rotation}"
            );
        }
    }
    Ok(())
}
