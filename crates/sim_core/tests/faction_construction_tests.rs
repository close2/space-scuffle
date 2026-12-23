//! Construction by faction (plan `2026-12-10-faction-construction`): each worker raises
//! structures by its archetype's `BuilderSpec`.
//!
//! # Responsibility
//! Checks the principled properties of the plan's §7 on the public tick API, with the shipped
//! catalog on a flat map: the Terran model is unchanged (P-1), a released builder is free at once
//! and its foundation raises itself (P-2, P-3, P-9's Probe half), the Creep Tumor analogue's
//! foundation behaves as before and reports its completion (P-10), a foundation that raises
//! itself refuses `Construct` (D-5), and a consumed builder becomes its foundation: hidden at
//! the site's centre with no supply, removed at completion, returned by a cancel even above the
//! cap, killed with a destroyed foundation, obstructed only by others, its queue dropped (P-4 to
//! P-8, P-9's consumed half), with the supply ledger checked on every tick (P-12) and the same
//! checksums under movement-order rotations 0, 1 and 7 (P-16), and shields rise with
//! construction from a tenth, keep the damage taken and regenerate only after completion (P-11,
//! B-350). The snapshot publishes the builder inside a foundation as housed and says which
//! foundations raise themselves (D-11). A site no ground unit can reach is `Unreachable` for a
//! consumed builder as for a maintained one (evidence §5.2).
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
    BuildApproach, BuilderSpec, EntityId, PeonRule, PlayerCommand, PlayerId, PlayerSlot,
    ResourceNodeId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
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

/// The trace digest after every hundredth tick of P-1's Terran world. First recorded on the tree
/// before the plan (`faction-build` `6c9e83c3`) and unchanged by it; recorded again when the
/// clean-room movement pipeline became the default (owner answer Q0274), under which the builders
/// walk other steps.
const TERRAN_TRACE: [u64; 9] = [
    0x6975_94f5_0d7c_c851,
    0x4c56_80bf_6b13_56ec,
    0xc46d_64b7_91bf_4357,
    0x09c4_6dd7_6710_2fa0,
    0x4860_b39c_a10e_8cf2,
    0x35ad_c214_a49f_f6fc,
    0x2df3_2e47_1f0d_76a4,
    0x2564_8780_22f0_11fb,
    0xb44b_c8f7_caba_d76b,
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

// ---------------------------------------------------------------------------------------------
// The consumed builder (plan `2026-12-10-faction-construction` WP3, D-4): P-4 to P-8, P-9's
// consumed half, P-12 and P-16's rotations.
// ---------------------------------------------------------------------------------------------

const ENEMY: PlayerId = PlayerId(1);

/// The rows a consumed builder's test needs, found by capability, never by name.
struct CreepRows {
    /// The first authored worker whose builder spec is `Consumed`.
    builder: UnitTypeId,
    /// Its faction's town hall: a creep source and resource drop-off with no prerequisite.
    hall: UnitTypeId,
    /// A structure it raises that requires creep and needs nothing but the hall.
    pool: UnitTypeId,
    /// Its faction's gas extractor.
    extractor: UnitTypeId,
}

impl CreepRows {
    fn of(world: &SimWorld) -> Result<Self, Box<dyn Error>> {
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
                    .is_some_and(|spec| spec.peon == PeonRule::Consumed)
            })
            .ok_or("no authored consumed builder")?;
        let raised = |arch: &&UnitArchetype| is_structure(arch) && builder.can_raise(arch);
        let hall = authored()
            .filter(raised)
            .find(|arch| {
                arch.capabilities.is_resource_dropoff
                    && arch.capabilities.creep_source.is_some()
                    && arch.requires_structures.is_empty()
            })
            .ok_or("no creep town hall")?;
        let hall_slug = hall.slug.clone();
        let pool = authored()
            .filter(raised)
            .find(|arch| {
                arch.placement_requires.has(sim_types::PlacementFlag::Creep)
                    && arch.capabilities.power_user.is_none()
                    && arch
                        .requires_structures
                        .iter()
                        .all(|slug| *slug == hall_slug)
            })
            .ok_or("no creep structure that needs only the hall")?;
        let extractor = authored()
            .filter(raised)
            .find(|arch| arch.capabilities.is_gas_extractor)
            .ok_or("no extractor")?;
        Ok(Self {
            builder: builder.unit_type_id,
            hall: hall.unit_type_id,
            pool: pool.unit_type_id,
            extractor: extractor.unit_type_id,
        })
    }
}

/// The consumed builder's world: its hall complete at cell (2, 2) with its start creep, two
/// workers at (12, 12) and (12, 16), a full bank, and the first site of the creep structure,
/// nearest (14, 4), that the player may order.
struct CreepWorld {
    world: SimWorld,
    rows: CreepRows,
    drones: [EntityId; 2],
    site: (u32, u32),
}

fn creep_world(rotation: u32) -> Result<CreepWorld, Box<dyn Error>> {
    let mut world = sim_fixtures::world(map_with_minerals()?, 7);
    world.set_movement_order_rotation(rotation);
    let rows = CreepRows::of(&world)?;
    world.spawn_structure(rows.hall, ME, 2, 2)?;
    let first = world.spawn_unit(rows.builder, ME, at(12, 12))?;
    let second = world.spawn_unit(rows.builder, ME, at(12, 16))?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = 2000;
    world.player_resources[PlayerSlot::ALL[0]].gas = 500;
    // One tick grows the hall's start creep.
    idle(&mut world, 1);
    let mut site = None;
    let mut nearest = u32::MAX;
    for y in 0..20_u32 {
        for x in 0..20_u32 {
            let distance = x.abs_diff(14) + y.abs_diff(4);
            if distance < nearest && world.preview_site(ME, rows.pool, x, y).is_ok() {
                nearest = distance;
                site = Some((x, y));
            }
        }
    }
    let site = site.ok_or("no creeped site for the creep structure")?;
    Ok(CreepWorld {
        world,
        rows,
        drones: [first, second],
        site,
    })
}

/// Steps one tick with `order` from `player`, checks the supply ledger (P-12), and returns how
/// many shatters the tick drew.
fn step_checked(
    world: &mut SimWorld,
    player: PlayerId,
    order: Option<(Vec<EntityId>, UnitOrder)>,
) -> usize {
    let tick = world.current_tick;
    let out = world.step(&TickBundle {
        tick: Tick(tick),
        commands: order
            .map(|(entities, order)| PlayerCommand {
                player_id: player,
                entities,
                order,
                queue: false,
            })
            .into_iter()
            .collect(),
        state_checksum: None,
    });
    assert_eq!(world.diagnostics(), []);
    assert_eq!(
        world.validate_supply_ledger(),
        Ok(()),
        "P-12 on tick {tick}"
    );
    out.combat_events
        .iter()
        .filter(|event| matches!(event, sim_types::CombatEventVisual::BubbleShatter { .. }))
        .count()
}

/// Steps `ticks` idle ticks with the ledger checked; returns the shatters drawn.
fn idle_checked(world: &mut SimWorld, ticks: u32) -> usize {
    (0..ticks).map(|_| step_checked(world, ME, None)).sum()
}

/// Steps with the ledger checked until `count` of `unit_type` stand, at most 800 ticks.
fn until_laid_checked(
    world: &mut SimWorld,
    unit_type: UnitTypeId,
    count: usize,
) -> Result<EntityId, Box<dyn Error>> {
    for _ in 0..800 {
        let laid = foundations(world, unit_type);
        if laid.len() >= count {
            return laid.last().copied().ok_or_else(|| "none laid".into());
        }
        idle_checked(world, 1);
    }
    Err("the foundation was never laid".into())
}

fn supply_used(world: &SimWorld) -> sim_types::Supply {
    world.player_resources[PlayerSlot::ALL[0]].supply_used
}

/// The centre of the site whose minimum corner is `(x, y)`, for `structure`.
fn site_centre(
    world: &SimWorld,
    structure: UnitTypeId,
    (x, y): (u32, u32),
) -> Result<SimVec2, Box<dyn Error>> {
    let ShapeKind::BuildingDome {
        footprint_w,
        footprint_h,
        ..
    } = world.catalog.get(structure)?.shape
    else {
        return Err("not a structure".into());
    };
    let half = |corner: u32, side: u8| {
        SimScalar::from_num(corner) + SimScalar::from_num(side) * SimScalar::HALF
    };
    Ok(SimVec2::new(half(x, footprint_w), half(y, footprint_h)))
}

/// Lays the creep structure with the first worker; returns the foundation, the supply used
/// before the order, and the worker's life on entry.
fn lay_pool(
    cw: &mut CreepWorld,
) -> Result<(EntityId, sim_types::Supply, SimScalar), Box<dyn Error>> {
    let before = supply_used(&cw.world);
    let drone = cw.drones[0];
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.pool, cw.site.0, cw.site.1),
        false,
    );
    let pool = until_laid_checked(&mut cw.world, cw.rows.pool, 1)?;
    Ok((pool, before, cw.world.entities[&drone].hp))
}

/// P-4 (D-4): the consumed builder walks onto its site and lays the foundation; on that tick it
/// is hidden at the site's centre, inside the foundation the record names, with an empty queue
/// and no supply, and its owner's `supply_used` fell by its cost. An enemy beside it neither
/// finds nor harms it. The foundation raises itself and completes after `build_time_ticks`;
/// on that tick the builder is gone with no shatter of its own, and `supply_used` holds. The
/// ledger holds on every tick (P-12).
#[test]
fn a_consumed_builder_becomes_its_foundation() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    let cost = cw.world.catalog.get(cw.rows.builder)?.supply_cost;
    let ticks = cw.world.catalog.get(cw.rows.pool)?.build_time_ticks;
    let (pool, before, _) = lay_pool(&mut cw)?;
    assert!(
        cw.world.task_events().is_empty(),
        "with no building queued behind, becoming the building says nothing"
    );
    let centre = site_centre(&cw.world, cw.rows.pool, cw.site)?;
    let record = cw.world.entities[&pool]
        .construction
        .ok_or("the foundation is unfinished")?;
    assert_eq!(record.raising, Raising::Itself);
    assert_eq!(
        record.consumed_builder.map(|b| (b.unit, b.release)),
        Some((drone, false))
    );
    let hidden = &cw.world.entities[&drone];
    assert!(hidden.is_hidden());
    assert_eq!(hidden.inside_foundation, Some(pool));
    assert_eq!(hidden.position, centre);
    assert!(hidden.order_queue.is_empty());
    assert!(hidden.captured_supply_used.is_zero());
    assert_eq!(supply_used(&cw.world).checked_add(cost), Some(before));

    // An enemy worker beside the site: the builder is not in the spatial hash, an attack order
    // on it is not kept, and nothing harms it.
    let enemy_rows = Rows::of(&cw.world, PeonRule::Maintained)?;
    let enemy = cw.world.spawn_unit(
        enemy_rows.builder,
        ENEMY,
        centre + SimVec2::new(SimScalar::from_num(3), SimScalar::ZERO),
    )?;
    let life = cw.world.entities[&drone].hp;
    step_checked(
        &mut cw.world,
        ENEMY,
        Some((
            vec![enemy],
            UnitOrder::AttackTarget {
                target: drone,
                origin: sim_types::AttackOrigin::default(),
            },
        )),
    );
    let mut near = Vec::new();
    cw.world
        .spatial_hash
        .query_radius(centre, SimScalar::from_num(4), &mut near);
    assert!(near.contains(&enemy) && !near.contains(&drone));
    idle_checked(&mut cw.world, 59);
    assert!(cw.world.entities[&drone].hp >= life, "nothing harms it");
    assert!(
        !cw.world.entities[&enemy].order_queue.iter().any(
            |order| matches!(order, UnitOrder::AttackTarget { target, .. } if *target == drone)
        ),
        "no attack on a hidden unit is kept"
    );
    // Setup: the enemy leaves through the normal reap.
    if let Some(entity) = cw.world.entities.get_mut(&enemy) {
        entity.hp = SimScalar::ZERO;
    }
    idle_checked(&mut cw.world, 1);
    assert!(!cw.world.entities.contains_key(&enemy));

    let used = supply_used(&cw.world);
    idle_checked(&mut cw.world, ticks - 61 - 1);
    assert!(!cw.world.entities[&pool].is_completed);
    assert!(cw.world.entities.contains_key(&drone));
    let shatters = idle_checked(&mut cw.world, 1);
    assert!(
        cw.world.entities[&pool].is_completed,
        "complete {ticks} phases after laying"
    );
    assert!(
        !cw.world.entities.contains_key(&drone),
        "the builder is gone"
    );
    assert_eq!(completion_reported(&cw.world, pool), 1);
    assert_eq!(shatters, 0, "no shatter");
    assert_eq!(
        supply_used(&cw.world),
        used,
        "supply unchanged at completion"
    );
    Ok(())
}

/// Cancels `foundation` halfway through its build; returns the refund the bank received.
fn cancel_halfway(cw: &mut CreepWorld, foundation: EntityId) -> Result<(u32, u32), Box<dyn Error>> {
    let ticks = cw.world.catalog.get(cw.rows.pool)?.build_time_ticks;
    idle_checked(&mut cw.world, ticks / 2);
    let bank = cw.world.player_resources[PlayerSlot::ALL[0]];
    step_checked(
        &mut cw.world,
        ME,
        Some((vec![foundation], UnitOrder::CancelConstruction)),
    );
    let after = cw.world.player_resources[PlayerSlot::ALL[0]];
    Ok((after.minerals - bank.minerals, after.gas - bank.gas))
}

/// P-5 (D-4, Q0207 U-24, U-25): cancelling the foundation halfway refunds 75 % of its price,
/// and on that tick's reap the builder comes back at the site's centre, idle with an empty
/// queue, its life at least as at entry (it regenerated inside), and `supply_used` rises by its
/// cost. The returned builder stands on free, walkable ground (S-C4).
#[test]
fn a_cancel_returns_the_consumed_builder() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    let cost = cw.world.catalog.get(cw.rows.builder)?.supply_cost;
    let price = cw.world.catalog.get(cw.rows.pool)?.mineral_cost;
    // Hurt the builder first, so that regeneration inside shows.
    let max = cw.world.entities[&drone].max_hp;
    if let Some(entity) = cw.world.entities.get_mut(&drone) {
        entity.hp = max / SimScalar::from_num(2);
    }
    let (pool, _, life) = lay_pool(&mut cw)?;
    let centre = cw.world.entities[&drone].position;
    let used = supply_used(&cw.world);
    let refund = cancel_halfway(&mut cw, pool)?;
    assert_eq!(refund, (price * 75 / 100, 0));
    assert!(
        !cw.world.entities.contains_key(&pool),
        "the foundation is reaped"
    );
    let back = &cw.world.entities[&drone];
    assert!(!back.is_hidden());
    assert_eq!(back.inside_foundation, None);
    assert_eq!(back.position, centre);
    assert!(back.order_queue.is_empty());
    assert_eq!(back.captured_supply_used, cost);
    assert!(
        back.hp > life && back.hp <= max,
        "its own life, regenerated (U-25)"
    );
    assert_eq!(used.checked_add(cost), Some(supply_used(&cw.world)));
    // S-C4: it stands on free ground and takes orders again.
    assert!(!cw.world.map.structures().values().any(|placed| {
        let (x, y) = (back.position.x.raw() >> 32, back.position.y.raw() >> 32);
        let (left, bottom) = (i64::from(placed.top_left.0), i64::from(placed.top_left.1));
        (left..left + i64::from(placed.width)).contains(&x)
            && (bottom..bottom + i64::from(placed.height)).contains(&y)
    }));
    command(
        &mut cw.world,
        vec![drone],
        UnitOrder::Move { target: at(12, 20) },
        false,
    );
    idle_checked(&mut cw.world, 40);
    assert!(cw.world.entities[&drone].position.distance(centre) > SimScalar::ONE);
    Ok(())
}

/// P-5 at the cap (Q0207 U-24, the extractor trick): with `supply_used == supply_max` when the
/// foundation is cancelled, the builder still returns and `supply_used` exceeds the cap by its
/// cost; the ledger holds.
#[test]
fn a_cancel_at_the_cap_returns_the_builder_above_it() -> TestResult {
    let mut cw = creep_world(0)?;
    let cost = cw.world.catalog.get(cw.rows.builder)?.supply_cost;
    let (pool, _, _) = lay_pool(&mut cw)?;
    // Setup: workers until the player is at its cap.
    let mut spawned = 0;
    while supply_used(&cw.world) < cw.world.player_resources[PlayerSlot::ALL[0]].supply_max {
        cw.world
            .spawn_unit(cw.rows.builder, ME, at(14 + spawned % 6, 26))?;
        spawned += 1;
        assert!(spawned < 400, "the cap is reached");
    }
    let cap = cw.world.player_resources[PlayerSlot::ALL[0]].supply_max;
    assert_eq!(supply_used(&cw.world), cap);
    cancel_halfway(&mut cw, pool)?;
    assert!(cw.world.entities[&cw.drones[0]].inside_foundation.is_none());
    assert_eq!(cap.checked_add(cost), Some(supply_used(&cw.world)));
    assert_eq!(
        cw.world.player_resources[PlayerSlot::ALL[0]].supply_max,
        cap
    );
    Ok(())
}

/// P-6 (D-4, Q0207 U-26): a foundation killed by damage kills its hidden builder in the same
/// reap; no unit appears, there is one shatter (the foundation's), and the supply, released
/// when the builder went in, is not released again.
#[test]
fn a_destroyed_foundation_takes_its_builder_with_it() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    let (pool, _, _) = lay_pool(&mut cw)?;
    let used = supply_used(&cw.world);
    let builders = |world: &SimWorld, kind| {
        world
            .entities
            .values()
            .filter(|e| e.unit_type_id == kind)
            .count()
    };
    let count = builders(&cw.world, cw.rows.builder);
    // Setup: the foundation is left with a sliver of life, and an enemy at its edge strikes it.
    if let Some(entity) = cw.world.entities.get_mut(&pool) {
        entity.hp = SimScalar::from_raw(1);
    }
    let enemy_rows = Rows::of(&cw.world, PeonRule::Maintained)?;
    let centre = cw.world.entities[&pool].position;
    let enemy = cw.world.spawn_unit(
        enemy_rows.builder,
        ENEMY,
        centre + SimVec2::new(SimScalar::from_num(3), SimScalar::ZERO),
    )?;
    step_checked(
        &mut cw.world,
        ENEMY,
        Some((
            vec![enemy],
            UnitOrder::AttackTarget {
                target: pool,
                origin: sim_types::AttackOrigin::default(),
            },
        )),
    );
    let mut shatters = 0;
    for _ in 0..400 {
        if !cw.world.entities.contains_key(&pool) {
            break;
        }
        // Setup: the foundation's growth must not outrun one worker's blows.
        if let Some(entity) = cw.world.entities.get_mut(&pool) {
            entity.hp = entity.hp.min(SimScalar::from_raw(1));
        }
        shatters = idle_checked(&mut cw.world, 1);
    }
    assert!(
        !cw.world.entities.contains_key(&pool),
        "the foundation was destroyed"
    );
    assert!(
        !cw.world.entities.contains_key(&drone),
        "its builder died with it"
    );
    assert_eq!(
        builders(&cw.world, cw.rows.builder),
        count - 1,
        "no unit appears"
    );
    assert_eq!(shatters, 1, "the foundation's shatter only");
    assert_eq!(supply_used(&cw.world), used, "released once only");
    Ok(())
}

/// P-7 (D-4): the builder never obstructs its own site, but another friendly unit holding
/// position on it makes the builder wait, and after the site's patience the order ends
/// `SiteObstructed` with the builder visible and its supply intact.
#[test]
fn another_unit_on_the_site_obstructs_a_consumed_builder() -> TestResult {
    let mut cw = creep_world(0)?;
    let [drone, other] = cw.drones;
    let centre = site_centre(&cw.world, cw.rows.pool, cw.site)?;
    // Setup: the second worker stands at the site's centre and holds there.
    if let Some(entity) = cw.world.entities.get_mut(&other) {
        entity.position = centre;
    }
    command(&mut cw.world, vec![other], UnitOrder::HoldPosition, false);
    let used = supply_used(&cw.world);
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.pool, cw.site.0, cw.site.1),
        false,
    );
    let mut obstructed = false;
    for _ in 0..400 {
        idle_checked(&mut cw.world, 1);
        if cw
            .world
            .task_events()
            .iter()
            .any(|event| event.entity == drone && event.kind == TaskEventKind::SiteObstructed)
        {
            obstructed = true;
            break;
        }
    }
    assert!(obstructed, "the order ended SiteObstructed");
    assert_eq!(foundations(&cw.world, cw.rows.pool), Vec::<EntityId>::new());
    let builder = &cw.world.entities[&drone];
    assert!(!builder.is_hidden());
    assert!(
        matches!(builder.order_queue.front(), Some(UnitOrder::Move { .. })),
        "it leaves the site it cannot lay on"
    );
    assert!(!builder.captured_supply_used.is_zero());
    assert_eq!(supply_used(&cw.world), used);
    idle_checked(&mut cw.world, 50);
    assert!(cw.world.entities[&drone].is_idle());
    let held = &cw.world.entities[&other];
    assert_eq!(held.order_queue.front(), Some(&UnitOrder::HoldPosition));
    Ok(())
}

/// Every kind of builder has its own idle units walk off the site and lays there: one that stays
/// with its foundation, one that is released, and one that is consumed at the site's centre.
#[test]
fn an_idle_unit_leaves_the_site_of_every_kind_of_builder() -> TestResult {
    for peon in [PeonRule::Maintained, PeonRule::Released] {
        let (mut world, rows, [builder, other]) = faction_world(peon)?;
        let order = build(rows.provider, 12, 16);
        command(&mut world, vec![builder], order, false);
        until_laid(&mut world, rows.provider, 1)?;
        idle(&mut world, 50);
        assert!(world.entities[&other].is_idle(), "{peon:?}");
    }
    let mut cw = creep_world(0)?;
    let [drone, other] = cw.drones;
    let centre = site_centre(&cw.world, cw.rows.pool, cw.site)?;
    // Setup: the second worker stands idle at the site's centre.
    if let Some(entity) = cw.world.entities.get_mut(&other) {
        entity.position = centre;
    }
    let order = build(cw.rows.pool, cw.site.0, cw.site.1);
    command(&mut cw.world, vec![drone], order, false);
    until_laid_checked(&mut cw.world, cw.rows.pool, 1)?;
    idle_checked(&mut cw.world, 50);
    assert!(cw.world.entities[&other].is_idle());
    Ok(())
}

/// A builder that lays from the centre and is refused for lack of money walks off the site, and
/// another one lays the same building there afterwards.
#[test]
fn a_refused_builder_leaves_the_centre_of_its_site() -> TestResult {
    let mut cw = creep_world(0)?;
    let [first, second] = cw.drones;
    let order = build(cw.rows.pool, cw.site.0, cw.site.1);
    command(&mut cw.world, vec![first], order.clone(), false);
    cw.world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    let mut refused = false;
    for _ in 0..400 {
        idle_checked(&mut cw.world, 1);
        refused |= cw
            .world
            .task_events()
            .iter()
            .any(|event| matches!(event.kind, TaskEventKind::BuildAbandoned(_)));
    }
    assert!(refused);
    let builder = &cw.world.entities[&first];
    assert!(builder.is_idle());
    let centre = site_centre(&cw.world, cw.rows.pool, cw.site)?;
    let ShapeKind::BuildingDome { footprint_w, .. } = cw.world.catalog.get(cw.rows.pool)?.shape
    else {
        return Err("not a structure".into());
    };
    let half = SimScalar::from_num(footprint_w) * SimScalar::HALF;
    let off = builder.position - centre;
    assert!(off.x.abs().max(off.y.abs()) > half, "it left the site");
    cw.world.player_resources[PlayerSlot::ALL[0]].minerals = 2000;
    command(&mut cw.world, vec![second], order, false);
    until_laid_checked(&mut cw.world, cw.rows.pool, 1)?;
    Ok(())
}

/// P-8 (D-4, D-5): orders queued behind a consumed builder's `Build` are admitted and dropped
/// when it lays its foundation; the second site is never laid.
#[test]
fn orders_queued_behind_a_consumed_builder_are_dropped() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.pool, cw.site.0, cw.site.1),
        false,
    );
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.extractor, 19, 19),
        true,
    );
    assert!(cw.world.game_command_outcomes()[0].result.is_ok());
    command(
        &mut cw.world,
        vec![drone],
        UnitOrder::Move { target: at(30, 30) },
        true,
    );
    assert_eq!(cw.world.entities[&drone].order_queue.len(), 3);
    until_laid_checked(&mut cw.world, cw.rows.pool, 1)?;
    assert!(cw.world.entities[&drone].order_queue.is_empty());
    idle_checked(&mut cw.world, 300);
    assert_eq!(
        foundations(&cw.world, cw.rows.extractor),
        Vec::<EntityId>::new()
    );
    assert!(cw.world.entities[&drone].is_hidden());
    Ok(())
}

/// The buildings queued behind a consumed builder's are reported once, to its owner, on the tick
/// it becomes its foundation.
#[test]
fn a_consumed_builder_reports_the_buildings_it_will_not_raise() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    let halls = [(26, 4), (30, 30)];
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.pool, cw.site.0, cw.site.1),
        false,
    );
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.extractor, 19, 19),
        true,
    );
    for (x, y) in halls {
        command(&mut cw.world, vec![drone], build(cw.rows.hall, x, y), true);
        let outcome = &cw.world.game_command_outcomes()[0].result;
        assert!(outcome.is_ok(), "the site ({x}, {y}): {outcome:?}");
    }
    assert_eq!(cw.world.entities[&drone].order_queue.len(), 4);
    let mut events = Vec::new();
    for _ in 0..800 {
        idle(&mut cw.world, 1);
        events.extend(cw.world.task_events().iter().cloned());
        if cw.world.entities[&drone].is_hidden() {
            break;
        }
    }
    idle(&mut cw.world, 1);
    assert!(cw.world.task_events().is_empty(), "reported once");
    let [event] = events.as_slice() else {
        return Err(format!("one notice, got {events:?}").into());
    };
    assert_eq!((event.entity, event.owner), (drone, ME), "the owner only");
    assert_eq!(event.kind, TaskEventKind::BuilderConsumed { further: 2 });
    let first = event.build.ok_or("it names a site")?;
    assert_eq!(
        (first.structure, first.cell_x, first.cell_y),
        (cw.rows.extractor, 19, 19)
    );
    Ok(())
}

/// P-9, the consumed half: the consumed builder laying its extractor (a site it cannot walk
/// onto) is consumed at the site's centre, and the extractor completes with no gatherer.
#[test]
fn a_consumed_builder_becomes_its_extractor() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    let ticks = cw.world.catalog.get(cw.rows.extractor)?.build_time_ticks;
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.extractor, 19, 19),
        false,
    );
    let extractor = until_laid_checked(&mut cw.world, cw.rows.extractor, 1)?;
    assert_eq!(cw.world.entities[&drone].inside_foundation, Some(extractor));
    assert_eq!(
        cw.world.entities[&drone].position,
        cw.world.entities[&extractor].position
    );
    idle_checked(&mut cw.world, ticks);
    assert!(cw.world.entities[&extractor].is_completed);
    assert!(!cw.world.entities.contains_key(&drone));
    assert!(cw
        .world
        .entities
        .values()
        .all(|e| e.cargo.is_none() && e.order_queue.is_empty()));
    Ok(())
}

/// The consumed builder of a cancelled extractor comes out on top of the gas node, where nobody
/// may stand: it is set beside the node before anyone moves, and takes orders again.
#[test]
fn a_cancelled_extractor_sets_its_builder_beside_the_node() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    command(
        &mut cw.world,
        vec![drone],
        build(cw.rows.extractor, 19, 19),
        false,
    );
    let extractor = until_laid_checked(&mut cw.world, cw.rows.extractor, 1)?;
    let cancel = (vec![extractor], UnitOrder::CancelConstruction);
    step_checked(&mut cw.world, ME, Some(cancel));
    for _ in 0..10 {
        step_checked(&mut cw.world, ME, None);
        let out = cw.world.entities[&drone].position;
        assert!(SimWorld::is_position_pathable(&cw.world.map, out, out));
    }
    let out = cw.world.entities[&drone].position;
    let away = UnitOrder::Move { target: at(12, 20) };
    command(&mut cw.world, vec![drone], away, false);
    idle_checked(&mut cw.world, 40);
    assert!(cw.world.entities[&drone].position.distance(out) > SimScalar::ONE);
    Ok(())
}

/// The checksums of a world that plays P-4, P-5 and P-8 (two consumed builders, one cancel,
/// one queued order dropped) and P-2's release, for movement-order rotation `rotation`.
fn rotation_checksums(rotation: u32) -> Result<Vec<u64>, Box<dyn Error>> {
    let mut cw = creep_world(rotation)?;
    let [first, second] = cw.drones;
    let released = Rows::of(&cw.world, PeonRule::Released)?;
    let probe = cw.world.spawn_unit(released.builder, ME, at(30, 8))?;
    cw.world.spawn_structure(released.hall, ME, 30, 30)?;
    let mut sums = Vec::new();
    command(
        &mut cw.world,
        vec![first],
        build(cw.rows.pool, cw.site.0, cw.site.1),
        false,
    );
    command(
        &mut cw.world,
        vec![first],
        UnitOrder::Move { target: at(30, 30) },
        true,
    );
    command(
        &mut cw.world,
        vec![second],
        build(cw.rows.extractor, 19, 19),
        false,
    );
    command(
        &mut cw.world,
        vec![probe],
        build(released.provider, 32, 12),
        false,
    );
    for _ in 0..12 {
        idle_checked(&mut cw.world, 50);
        sums.push(cw.world.compute_checksum());
    }
    let pool = foundations(&cw.world, cw.rows.pool);
    command(&mut cw.world, pool, UnitOrder::CancelConstruction, false);
    for _ in 0..6 {
        idle_checked(&mut cw.world, 50);
        sums.push(cw.world.compute_checksum());
    }
    Ok(sums)
}

/// P-16's rotations: movement-order rotations 0, 1 and 7 give identical checksums on the
/// worlds of P-2 to P-8.
#[test]
fn movement_order_rotations_agree_on_faction_construction() -> TestResult {
    let shipped = rotation_checksums(0)?;
    for rotation in [1, 7] {
        assert_eq!(
            rotation_checksums(rotation)?,
            shipped,
            "rotation {rotation}"
        );
    }
    Ok(())
}

/// Lays the plain supply provider of the faction whose worker builds by `peon` and returns the
/// world, the foundation and its archetype's maximum life and shields.
fn laid_provider(
    peon: PeonRule,
) -> Result<(SimWorld, EntityId, SimScalar, SimScalar), Box<dyn Error>> {
    let (mut world, rows, [worker, _]) = faction_world(peon)?;
    command(
        &mut world,
        vec![worker],
        build(rows.provider, 24, 12),
        false,
    );
    let foundation = until_laid(&mut world, rows.provider, 1)?;
    let arch = world.catalog.get(rows.provider)?;
    let (max_hp, max_shields) = (arch.max_hp, arch.max_shields);
    Ok((world, foundation, max_hp, max_shields))
}

/// P-11 (D-8, B-350; 5.0.14 `VitalStartFactor Shields 0.1`): a Protoss foundation starts at a
/// tenth of its life and of its shields, rounded as life is; after k worked ticks its shields
/// are the start plus k × `shields_per_tick` (the record's `built_shields`), and undamaged it
/// completes at exactly its maximum shields and life.
#[test]
fn shields_rise_with_construction_from_a_tenth() -> TestResult {
    let (mut world, pylon, max_hp, max_shields) = laid_provider(PeonRule::Released)?;
    assert!(max_shields > SimScalar::ZERO, "the provider has shields");
    let tenth = SimScalar::from_i32(10);
    let record = world.entities[&pylon]
        .construction
        .ok_or("the foundation is unfinished")?;
    let start = max_shields / tenth;
    assert_eq!(world.entities[&pylon].shields, start);
    assert_eq!(world.entities[&pylon].hp, max_hp / tenth);
    assert_eq!(record.built_shields(max_shields), start);
    assert!(record.shields_per_tick > SimScalar::ZERO);
    let ticks = record.remaining_ticks;
    for k in 1..ticks {
        idle(&mut world, 1);
        let entity = &world.entities[&pylon];
        let record = entity.construction.ok_or("completed early")?;
        let k_scalar = SimScalar::from_i32(i32::try_from(k)?);
        assert_eq!(
            entity.shields,
            start + record.shields_per_tick * k_scalar,
            "after {k} worked ticks"
        );
        assert_eq!(entity.shields, record.built_shields(max_shields));
        assert_eq!(entity.hp, record.built_hp(max_hp));
    }
    idle(&mut world, 1);
    let entity = &world.entities[&pylon];
    assert!(entity.is_completed);
    assert_eq!(
        entity.shields, max_shields,
        "the last tick reaches the maximum"
    );
    assert_eq!(entity.hp, max_hp);
    Ok(())
}

/// P-11 (D-8): shield damage taken during construction is still missing at completion (nothing
/// regenerates before it, and completion no longer fills the shields), and the shields
/// regenerate afterwards at the row's rate.
#[test]
fn shield_damage_during_construction_stays_taken_until_regeneration() -> TestResult {
    let (mut world, pylon, _, max_shields) = laid_provider(PeonRule::Released)?;
    let arch = world.catalog.get(world.entities[&pylon].unit_type_id)?;
    let (rate, delay) = (
        arch.shield_regen_per_tick,
        arch.shield_regen_delay_ticks.ok_or("shields regenerate")?,
    );
    let ticks = world.entities[&pylon]
        .construction
        .ok_or("the foundation is unfinished")?
        .remaining_ticks;
    assert!(
        ticks > u32::from(delay) + 20,
        "the delay passes before completion"
    );
    idle(&mut world, 10);
    let damage = world.entities[&pylon].shields / SimScalar::from_i32(2);
    assert!(damage > SimScalar::ZERO);
    world
        .entities
        .get_mut(&pylon)
        .ok_or("the foundation stands")?
        .apply_damage(damage, SimScalar::ZERO, sim_types::SimAngle::ZERO);
    idle(&mut world, ticks - 11);
    let shields = world.entities[&pylon].shields;
    assert_eq!(
        world.entities[&pylon]
            .construction
            .map(|r| r.remaining_ticks),
        Some(1)
    );
    idle(&mut world, 1);
    let entity = &world.entities[&pylon];
    assert!(entity.is_completed);
    assert_eq!(
        entity.shields,
        max_shields - damage,
        "the damage is still missing at completion"
    );
    assert!(
        shields < max_shields - damage,
        "the work raised it to there"
    );
    let mut before = entity.shields;
    while before < max_shields {
        idle(&mut world, 1);
        let now = world.entities[&pylon].shields;
        assert_eq!(
            now,
            (before + rate).min(max_shields),
            "regenerates at the row's rate"
        );
        before = now;
    }
    Ok(())
}

/// P-11 (D-8): a foundation without shields (the Terran analogue's) gains none; its record's
/// shield pair is zero and its life rises as before.
#[test]
fn a_foundation_without_shields_gains_none() -> TestResult {
    let (mut world, depot, max_hp, max_shields) = laid_provider(PeonRule::Maintained)?;
    assert_eq!(max_shields, SimScalar::ZERO);
    let record = world.entities[&depot]
        .construction
        .ok_or("the foundation is unfinished")?;
    assert_eq!(record.shields_per_tick, SimScalar::ZERO);
    assert_eq!(record.final_shields_residue, SimScalar::ZERO);
    assert_eq!(world.entities[&depot].hp, max_hp / SimScalar::from_i32(10));
    idle(&mut world, 30);
    assert_eq!(world.entities[&depot].shields, SimScalar::ZERO);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Presentation (plan `2026-12-10-faction-construction` WP5, D-11).
// ---------------------------------------------------------------------------------------------

/// The render record of `id` on one idle tick's snapshot, or `None` when it is not published.
fn bubble_of(world: &mut SimWorld, id: EntityId) -> Option<sim_types::BubbleRenderInstance> {
    let tick = world.current_tick;
    world
        .step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        })
        .bubbles
        .into_iter()
        .find(|bubble| bubble.entity_id == id)
}

/// D-11: a consumed builder inside its foundation is published `housed`, so no client draws,
/// picks or selects it, and the foundation says it raises itself. Once a cancel returns the
/// builder, it is published as any unit again. The control: a released builder's foundation
/// raises itself too and the free builder is not housed, and a foundation its builders raise
/// does not.
#[test]
fn the_snapshot_publishes_who_raises_a_foundation_and_hides_the_builder_inside() -> TestResult {
    let mut cw = creep_world(0)?;
    let drone = cw.drones[0];
    let (pool, _, _) = lay_pool(&mut cw)?;
    let inside = bubble_of(&mut cw.world, drone).ok_or("the hidden builder is published")?;
    assert!(inside.housed, "hidden inside its foundation");
    let foundation = bubble_of(&mut cw.world, pool).ok_or("the foundation")?;
    assert!(foundation.raises_itself && !foundation.housed);
    let free = bubble_of(&mut cw.world, cw.drones[1]).ok_or("the other worker")?;
    assert!(!free.housed && !free.raises_itself, "the control");
    cancel_halfway(&mut cw, pool)?;
    let back = bubble_of(&mut cw.world, drone).ok_or("the returned builder")?;
    assert!(!back.housed, "returned by the cancel");

    let (mut world, rows, [probe, _]) = faction_world(PeonRule::Released)?;
    command(&mut world, vec![probe], build(rows.provider, 24, 12), false);
    let pylon = until_laid(&mut world, rows.provider, 1)?;
    assert!(
        bubble_of(&mut world, pylon)
            .ok_or("the warp-in")?
            .raises_itself
    );
    assert!(!bubble_of(&mut world, probe).ok_or("the probe")?.housed);
    let hall = *foundations(&world, rows.hall).first().ok_or("the hall")?;
    let finished = bubble_of(&mut world, hall).ok_or("the hall's record")?;
    assert!(!finished.raises_itself, "a completed structure");

    let (mut world, rows, [scv, _]) = faction_world(PeonRule::Maintained)?;
    command(&mut world, vec![scv], build(rows.provider, 24, 12), false);
    let depot = until_laid(&mut world, rows.provider, 1)?;
    assert!(
        !bubble_of(&mut world, depot)
            .ok_or("the depot")?
            .raises_itself
    );
    Ok(())
}

/// A flat 40×40 map at cliff level 0 with a mesa at level 1 over cells (19..=26, 9..=16) that no
/// ramp climbs: ground units cannot reach it.
fn map_with_mesa() -> Result<GameMap, Box<dyn Error>> {
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 1600];
    for y in 9..=16 {
        for x in 19..=26 {
            cells[y * 40 + x] = MapCell::default_ground(CliffLevel(1));
        }
    }
    Ok(GameMap::from_cells(40, 40, cells, Vec::new(), Vec::new())?)
}

/// A site no ground unit can reach (its footprint and ring on a mesa without a ramp) ends the
/// `Build` order `Unreachable` for a consumed builder as for a maintained one, with nothing
/// laid, nothing paid and the builder still standing visible below (faction construction
/// evidence §5.2: the WP5 review staging's site on the shipped battle map's mesa; not a bug).
#[test]
fn a_site_on_a_mesa_without_a_ramp_is_unreachable_for_every_builder() -> TestResult {
    for peon in [PeonRule::Maintained, PeonRule::Consumed] {
        let mut world = sim_fixtures::world(map_with_mesa()?, 7);
        let rows = Rows::of(&world, PeonRule::Maintained)?;
        world.catalog.get_mut(rows.builder)?.capabilities.builder = Some(BuilderSpec {
            peon,
            approach: if peon == PeonRule::Consumed {
                BuildApproach::Centre
            } else {
                BuildApproach::Edge
            },
        });
        world.spawn_structure(rows.hall, ME, 2, 2)?;
        let builder = world.spawn_unit(rows.builder, ME, at(12, 12))?;
        world.player_resources[PlayerSlot::ALL[0]].minerals = 2000;
        let bank = world.player_resources[PlayerSlot::ALL[0]].minerals;
        let used = supply_used(&world);
        command(
            &mut world,
            vec![builder],
            build(rows.provider, 22, 12),
            false,
        );
        let mut unreachable = false;
        for _ in 0..800 {
            idle(&mut world, 1);
            if world
                .task_events()
                .iter()
                .any(|event| event.entity == builder && event.kind == TaskEventKind::Unreachable)
            {
                unreachable = true;
                break;
            }
        }
        assert!(unreachable, "{peon:?}: the order ended Unreachable");
        assert_eq!(foundations(&world, rows.provider), Vec::<EntityId>::new());
        let actor = &world.entities[&builder];
        assert!(!actor.is_hidden(), "{peon:?}: the builder was not consumed");
        assert!(actor.order_queue.is_empty());
        assert_eq!(world.player_resources[PlayerSlot::ALL[0]].minerals, bank);
        assert_eq!(supply_used(&world), used);
    }
    Ok(())
}
