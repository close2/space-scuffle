//! Construction by faction (plan `2026-12-10-faction-construction`): each worker raises
//! structures by its archetype's `BuilderSpec`.
//!
//! # Responsibility
//! Checks the principled properties of the plan's §7 on the public tick API, with the shipped
//! catalog on a flat map: the Terran model is unchanged (P-1), a released builder is free at once
//! and its foundation raises itself (P-2, P-3, P-9's Probe half), the Creep Tumor analogue's
//! foundation behaves as before and reports its completion (P-10), and a foundation that raises
//! itself refuses `Construct` (D-5).
//!
//! # Invariants
//! Setup may place entities and set a bank directly. The behaviour under test is reached only
//! through commands. No rule here names a unit or faction: builders are found by their
//! `PeonRule`, structures by the capabilities the test needs.

use sim_core::economy::{GameCommandError, TaskEventKind};
use sim_core::production::construction::Raising;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell, ResourceKind, ResourceNode};
use sim_types::{
    EntityId, PeonRule, PlayerCommand, PlayerId, PlayerSlot, ResourceNodeId, ShapeKind, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

const ME: PlayerId = PlayerId(0);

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

fn command(world: &mut SimWorld, entities: Vec<EntityId>, order: UnitOrder, queue: bool) {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands: vec![PlayerCommand {
            player_id: ME,
            entities,
            order,
            queue,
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

/// A flat 40×40 map with a gas node at cell (20, 20).
fn flat_map() -> Result<GameMap, Box<dyn Error>> {
    Ok(GameMap::from_cells(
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
    )?)
}

/// FNV-1a, a fixed byte-order digest that does not depend on the checksum's schema.
struct Trace(u64);

impl Trace {
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn int(&mut self, value: i64) {
        self.bytes(&value.to_le_bytes());
    }

    fn scalar(&mut self, value: SimScalar) {
        self.int(value.raw());
    }
}

/// The state of every entity and of the bank, field by field, that the Terran model produced
/// before the plan: positions, vitals, orders, animation, completion, captured supply and the
/// construction record's fields as they stood (the plan's new record fields are left out).
fn digest_tick(world: &SimWorld, trace: &mut Trace) {
    for entity in world.entities.values() {
        trace.int(i64::from(entity.id.0));
        trace.scalar(entity.position.x);
        trace.scalar(entity.position.y);
        trace.scalar(entity.hp);
        trace.scalar(entity.shields);
        trace.bytes(format!("{:?}", entity.order_queue).as_bytes());
        trace.bytes(format!("{:?}", entity.current_anim).as_bytes());
        trace.int(i64::from(entity.is_completed));
        trace.bytes(format!("{:?}", entity.captured_supply_used).as_bytes());
        trace.bytes(format!("{:?}", entity.captured_supply_provided).as_bytes());
        if let Some(record) = entity.construction {
            trace.int(i64::from(record.remaining_ticks));
            trace.int(i64::from(record.total_ticks));
            trace.scalar(record.hp_per_tick);
            trace.scalar(record.final_hp_residue);
            trace.int(i64::from(record.paid_minerals));
            trace.int(i64::from(record.paid_gas));
            trace.bytes(format!("{:?}", record.last_worked_tick).as_bytes());
        }
    }
    let bank = &world.player_resources[PlayerSlot::ALL[0]];
    trace.int(i64::from(bank.minerals));
    trace.int(i64::from(bank.gas));
    trace.bytes(format!("{:?} {:?}", bank.supply_used, bank.supply_max).as_bytes());
}

/// The trace digest after every hundredth tick of P-1's Terran world, recorded on the tree
/// before the plan (`faction-build` `6c9e83c3`).
const TERRAN_TRACE: [u64; 9] = [
    0x7076_de35_f11f_1981,
    0x786a_a511_5834_10d4,
    0x646f_567d_35fb_bc46,
    0x78ae_67a6_a54f_16b1,
    0x4ed4_1e5b_4c9a_4a7f,
    0xa780_f9c4_fd42_caad,
    0xd08f_1bcb_54e8_9ff1,
    0xecef_a498_11fc_5496,
    0x0b12_671e_2d39_726a,
];

/// P-1: a SCV analogue builds the depot analogue, is called away at tick 200, and a second SCV
/// analogue resumes with `Construct` at tick 260; the trace of 900 ticks is the one the Terran
/// model produced before the plan, digest for digest.
#[test]
fn the_terran_model_is_unchanged_tick_for_tick() -> TestResult {
    let mut world = sim_fixtures::world(flat_map()?, 7);
    let scv = id_of(&world, "welder_drone")?;
    let hall = id_of(&world, "foundry_core_dome")?;
    let depot = id_of(&world, "capacitor_dome")?;
    world.spawn_structure(hall, ME, 2, 2)?;
    let first = world.spawn_unit(scv, ME, at(12, 12))?;
    let second = world.spawn_unit(scv, ME, at(12, 16))?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = 1000;
    let mut trace = Trace(0xcbf2_9ce4_8422_2325);
    let mut digests = Vec::new();
    for tick in 0..900_u32 {
        match tick {
            0 => command(
                &mut world,
                vec![first],
                UnitOrder::Build {
                    structure_type: depot,
                    cell_x: 24,
                    cell_y: 12,
                },
                false,
            ),
            200 => command(
                &mut world,
                vec![first],
                UnitOrder::Move { target: at(6, 30) },
                false,
            ),
            260 => {
                let foundation = world
                    .entities
                    .values()
                    .find(|e| e.unit_type_id == depot)
                    .map(|e| e.id)
                    .ok_or("the depot was laid by tick 260")?;
                command(
                    &mut world,
                    vec![second],
                    UnitOrder::Construct { foundation },
                    false,
                );
            }
            _ => idle(&mut world, 1),
        }
        digest_tick(&world, &mut trace);
        if tick % 100 == 99 {
            digests.push(trace.0);
        }
    }
    assert!(world
        .entities
        .values()
        .any(|e| e.unit_type_id == depot && e.is_completed));
    assert_eq!(digests, TERRAN_TRACE);
    Ok(())
}

/// A flat 40×40 map with a gas node at cell (20, 20) and a mineral node at cell (6, 30)
/// ([`MINERALS`]).
fn map_with_minerals() -> Result<GameMap, Box<dyn Error>> {
    let node = |kind, cell: (u32, u32)| ResourceNode {
        pos: at(
            i32::try_from(cell.0).unwrap_or(0),
            i32::try_from(cell.1).unwrap_or(0),
        ),
        kind,
        remaining: 20_000,
        cell,
        placed: None,
    };
    Ok(GameMap::from_cells(
        40,
        40,
        vec![MapCell::default_ground(CliffLevel(0)); 1600],
        vec![
            node(ResourceKind::Gas, (20, 20)),
            node(ResourceKind::Mineral, (6, 30)),
        ],
        Vec::new(),
    )?)
}

const MINERALS: ResourceNodeId = ResourceNodeId(1);

/// The rows a faction's construction test needs, found by capability, never by name.
struct Rows {
    /// The first authored worker whose builder spec has the wanted `PeonRule`.
    builder: UnitTypeId,
    /// Its faction's town hall: a resource drop-off with no prerequisite.
    hall: UnitTypeId,
    /// A structure it raises on plain ground with no prerequisite and no power or creep: a
    /// supply provider (the Pylon analogue for the Probe analogue).
    provider: UnitTypeId,
    /// Its faction's gas extractor.
    extractor: UnitTypeId,
}

fn is_structure(arch: &UnitArchetype) -> bool {
    matches!(arch.shape, ShapeKind::BuildingDome { .. })
}

impl Rows {
    fn of(world: &SimWorld, peon: PeonRule) -> Result<Self, Box<dyn Error>> {
        let catalog = &world.catalog;
        let authored = || {
            catalog
                .archetypes()
                .filter(|arch| !catalog.factions().is_derived(arch.faction))
        };
        let builder = authored()
            .find(|arch| {
                arch.capabilities
                    .builder
                    .is_some_and(|spec| spec.peon == peon)
            })
            .ok_or("no authored builder with this peon rule")?;
        let raised = |arch: &&UnitArchetype| is_structure(arch) && builder.can_raise(arch);
        let hall = authored()
            .filter(raised)
            .find(|arch| {
                arch.capabilities.is_resource_dropoff && arch.requires_structures.is_empty()
            })
            .ok_or("no town hall")?;
        let provider = authored()
            .filter(raised)
            .find(|arch| {
                arch.requires_structures.is_empty()
                    && !arch.supply_provided.is_zero()
                    && !arch.capabilities.is_resource_dropoff
                    && arch.capabilities.power_user.is_none()
                    && arch.placement_requires.is_empty()
            })
            .ok_or("no plain supply provider")?;
        let extractor = authored()
            .filter(raised)
            .find(|arch| arch.capabilities.is_gas_extractor)
            .ok_or("no extractor")?;
        Ok(Self {
            builder: builder.unit_type_id,
            hall: hall.unit_type_id,
            provider: provider.unit_type_id,
            extractor: extractor.unit_type_id,
        })
    }
}

/// A world of the faction whose worker builds by `peon`: its hall at cell (2, 2), two workers
/// at (12, 12) and (12, 16), and a full bank.
fn faction_world(peon: PeonRule) -> Result<(SimWorld, Rows, [EntityId; 2]), Box<dyn Error>> {
    let mut world = sim_fixtures::world(map_with_minerals()?, 7);
    let rows = Rows::of(&world, peon)?;
    world.spawn_structure(rows.hall, ME, 2, 2)?;
    let first = world.spawn_unit(rows.builder, ME, at(12, 12))?;
    let second = world.spawn_unit(rows.builder, ME, at(12, 16))?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = 2000;
    world.player_resources[PlayerSlot::ALL[0]].gas = 500;
    Ok((world, rows, [first, second]))
}

fn build(structure_type: UnitTypeId, cell_x: u32, cell_y: u32) -> UnitOrder {
    UnitOrder::Build {
        structure_type,
        cell_x,
        cell_y,
    }
}

/// The foundations of `unit_type`, in id order.
fn foundations(world: &SimWorld, unit_type: UnitTypeId) -> Vec<EntityId> {
    world
        .entities
        .values()
        .filter(|e| e.unit_type_id == unit_type)
        .map(|e| e.id)
        .collect()
}

/// Steps until `count` of `unit_type` stand, at most 800 ticks; returns the newest.
fn until_laid(
    world: &mut SimWorld,
    unit_type: UnitTypeId,
    count: usize,
) -> Result<EntityId, Box<dyn Error>> {
    for _ in 0..800 {
        let laid = foundations(world, unit_type);
        if laid.len() >= count {
            return laid.last().copied().ok_or_else(|| "none laid".into());
        }
        idle(world, 1);
    }
    Err("the foundation was never laid".into())
}

/// Whether the latest tick reported `foundation`'s completion on itself, for its owner.
fn completion_reported(world: &SimWorld, foundation: EntityId) -> usize {
    world
        .task_events()
        .iter()
        .filter(|event| {
            event.entity == foundation
                && event.owner == ME
                && event.kind == TaskEventKind::StructureCompleted { foundation }
        })
        .count()
}

/// P-2 (D-3, Q0207 U-27): a released builder lays its foundation on arrival and is free on that
/// tick: its `Build` has ended and the `Harvest` queued behind it is its order, which it starts
/// on the next task step. The foundation raises itself and completes exactly
/// `build_time_ticks` production phases after it was laid, reporting the completion on itself
/// (D-9), with the builder away gathering.
#[test]
fn a_released_builder_is_free_as_its_foundation_is_laid() -> TestResult {
    let (mut world, rows, [probe, _]) = faction_world(PeonRule::Released)?;
    let ticks = world.catalog.get(rows.provider)?.build_time_ticks;
    command(&mut world, vec![probe], build(rows.provider, 24, 12), false);
    command(
        &mut world,
        vec![probe],
        UnitOrder::Harvest { target: MINERALS },
        true,
    );
    let pylon = until_laid(&mut world, rows.provider, 1)?;
    let record = world.entities[&pylon]
        .construction
        .ok_or("the foundation is unfinished")?;
    assert_eq!(record.raising, Raising::Itself);
    assert_eq!(
        record.remaining_ticks, ticks,
        "nothing raised it on the tick it was laid"
    );
    assert_eq!(
        world.entities[&probe].order_queue.front(),
        Some(&UnitOrder::Harvest { target: MINERALS }),
        "the Build ended on the tick the foundation was laid"
    );
    let laid_at = world.entities[&probe].position;
    idle(&mut world, 1);
    assert_eq!(
        world.entities[&pylon]
            .construction
            .map(|r| r.remaining_ticks),
        Some(ticks - 1),
        "the foundation raised itself"
    );
    idle(&mut world, 24);
    assert!(
        world.entities[&probe].position.distance(laid_at) > SimScalar::ONE,
        "the builder walks to its next order"
    );
    idle(&mut world, ticks - 26);
    assert!(!world.entities[&pylon].is_completed);
    assert_eq!(completion_reported(&world, pylon), 0);
    idle(&mut world, 1);
    assert!(
        world.entities[&pylon].is_completed,
        "complete {ticks} production phases after it was laid"
    );
    assert_eq!(completion_reported(&world, pylon), 1);
    assert_eq!(
        world.entities[&probe].order_queue.front(),
        Some(&UnitOrder::Harvest { target: MINERALS }),
        "the builder took no part in the completion"
    );
    world.validate_supply_ledger()?;
    Ok(())
}

/// P-2 and D-5: `Construct` on a foundation that raises itself is refused `RaisesItself`, for
/// one builder or two, and the foundation's progress is the same as with none.
#[test]
fn construct_on_a_foundation_that_raises_itself_is_refused() -> TestResult {
    let (mut world, rows, [probe, other]) = faction_world(PeonRule::Released)?;
    command(&mut world, vec![probe], build(rows.provider, 24, 12), false);
    let pylon = until_laid(&mut world, rows.provider, 1)?;
    let before = world.entities[&pylon]
        .construction
        .map(|r| r.remaining_ticks);
    command(
        &mut world,
        vec![probe, other],
        UnitOrder::Construct { foundation: pylon },
        false,
    );
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::RaisesItself(pylon))
    );
    assert!(world.entities[&probe].order_queue.is_empty());
    assert!(world.entities[&other].order_queue.is_empty());
    assert_eq!(
        world.entities[&pylon]
            .construction
            .map(|r| r.remaining_ticks),
        before.map(|ticks| ticks - 1),
        "one tick of its own raising, as with no builder"
    );
    Ok(())
}

/// P-3: two Shift-queued `Build`s on one released builder lay two foundations, the second after
/// a walk from the first; both complete with no builder.
#[test]
fn a_released_builder_lays_its_queued_foundations_in_turn() -> TestResult {
    let (mut world, rows, [probe, _]) = faction_world(PeonRule::Released)?;
    let ticks = world.catalog.get(rows.provider)?.build_time_ticks;
    command(&mut world, vec![probe], build(rows.provider, 24, 12), false);
    command(&mut world, vec![probe], build(rows.provider, 30, 4), true);
    let first = until_laid(&mut world, rows.provider, 1)?;
    let first_laid = world.current_tick;
    let second = until_laid(&mut world, rows.provider, 2)?;
    let second_laid = world.current_tick;
    assert_ne!(first, second);
    assert!(second_laid > first_laid + 5, "a walk between the two sites");
    assert!(world.entities[&probe].order_queue.is_empty());
    for foundation in [first, second] {
        assert_eq!(
            world.entities[&foundation].construction.map(|r| r.raising),
            Some(Raising::Itself)
        );
    }
    idle(&mut world, ticks);
    assert!(world.entities[&first].is_completed);
    assert!(world.entities[&second].is_completed);
    world.validate_supply_ledger()?;
    Ok(())
}

/// P-9, the released half: a released builder lays its extractor and walks away free; at
/// completion it does not gather from it, since no builder constructs it (5.0.14
/// `WorkerConstructingThisRefinery` finds none).
#[test]
fn a_released_builder_does_not_gather_from_its_extractor() -> TestResult {
    let (mut world, rows, [probe, _]) = faction_world(PeonRule::Released)?;
    let ticks = world.catalog.get(rows.extractor)?.build_time_ticks;
    command(
        &mut world,
        vec![probe],
        build(rows.extractor, 19, 19),
        false,
    );
    let extractor = until_laid(&mut world, rows.extractor, 1)?;
    assert!(
        world.entities[&probe].order_queue.is_empty(),
        "free at once"
    );
    idle(&mut world, ticks);
    assert!(world.entities[&extractor].is_completed);
    assert!(world.entities[&probe].order_queue.is_empty());
    assert!(world.entities[&probe].cargo.is_none());
    Ok(())
}

/// D-2 and P-1: a maintained builder's foundation is raised by its builders, and `Construct`
/// on it is admitted.
#[test]
fn a_maintained_builder_lays_a_foundation_its_builders_raise() -> TestResult {
    let (mut world, rows, [scv, other]) = faction_world(PeonRule::Maintained)?;
    command(&mut world, vec![scv], build(rows.provider, 24, 12), false);
    let depot = until_laid(&mut world, rows.provider, 1)?;
    assert_eq!(
        world.entities[&depot].construction.map(|r| r.raising),
        Some(Raising::Builders)
    );
    assert_eq!(
        world.entities[&scv].order_queue.front(),
        Some(&UnitOrder::Construct { foundation: depot })
    );
    command(
        &mut world,
        vec![other],
        UnitOrder::Construct { foundation: depot },
        false,
    );
    assert!(world.game_command_outcomes()[0].result.is_ok());
    Ok(())
}
