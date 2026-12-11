//! A worker sent to its player's extractor under construction waits beside it and gathers when it
//! completes (plan `2026-12-03-worker-to-unfinished-extractor` P-1 to P-8 and P-11, B-196).
//!
//! # Responsibility
//! Proves the simulation half of the plan's D-1 to D-4: `Harvest` on one's own unfinished
//! extractor is admitted, another player's or a bare geyser stays refused; the worker walks to
//! the extractor's edge and stands there, outside it and not idle, until completion; on the tick
//! after completion every waiter claims together, whatever the entity order, and the one that
//! waited longest is granted first; losing the extractor ends the wait with `ExtractorLost` and
//! keeps the queue; a new order ends the wait for good; a waiting worker is no body to another
//! unit under `Horizon`; a rally reaches the wait; cargo is delivered first. Each scene runs under
//! movement order rotations 0, 1 and 7 to the same checksums. An order queued behind the wait
//! runs after the worker's first delivery (plan `2026-12-03-harvest-yields-to-queued-orders` P-9).
//!
//! # How it fits
//! Worlds come from `sim_fixtures`' shipped catalogs on a flat map. Every archetype is found by
//! property: a town hall that trains a harvester, that harvester, and a gas extractor the
//! harvester can raise. The extractor's build time is shortened on the test's own catalog (a
//! scratch archetype), so a wait fits in a few hundred ticks. Behaviour is driven by
//! `PlayerCommand`s; setup may place entities, give cargo, or empty or fill the bank.
//!
//! # Invariants
//! Ticks are simulation ticks: a tick's number is `SimWorld::current_tick` after its step, and
//! "at the end of tick t" means after that step. Positions are fixed-point world units.

use std::error::Error;

use sim_core::catalog::{ContactRules, MovementPipeline, UnitArchetype};
use sim_core::economy::{GameCommandError, GameCommandReceipt, TaskEventKind};
use sim_core::entity::Cargo;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell, PlacedFootprint, ResourceNode};
use sim_types::{
    AnimState, EntityId, MoverType, PlayerCommand, PlayerId, PlayerSlot, RallyTarget, ResourceKind,
    ResourceNodeId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

/// The geyser `ME`'s extractor is raised over; the extractor's 3 × 3 is centred on it.
const GEYSER: (u32, u32) = (20, 6);
/// A geyser under `RIVAL`'s unfinished extractor.
const RIVAL_GEYSER: (u32, u32) = (20, 20);
/// A bare geyser.
const BARE_GEYSER: (u32, u32) = (20, 32);
/// A mineral field, for the cargo of P-8.
const FIELD: (u32, u32) = (8, 20);
/// Worked ticks the scratch extractor takes to raise: long enough for every waiter to arrive.
const BUILD_TICKS: u32 = 300;
/// The movement order rotations every scene's checksum is compared across (P-11).
const ROTATIONS: [u32; 3] = [0, 1, 7];

fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn centre(cell: (u32, u32)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::HALF,
    )
}

fn node(kind: ResourceKind, cell: (u32, u32)) -> ResourceNode {
    ResourceNode {
        pos: centre(cell),
        kind,
        remaining: 20_000,
        cell,
        placed: None,
    }
}

fn is_structure(arch: &UnitArchetype) -> bool {
    matches!(arch.shape, ShapeKind::BuildingDome { .. })
}

/// The archetypes of a scene, found by property in the shipped catalog.
#[derive(Clone, Copy)]
struct Kinds {
    /// A depot with no prerequisite that trains a harvester.
    hall: UnitTypeId,
    /// The first harvester the hall trains; it can raise `extractor`.
    worker: UnitTypeId,
    /// A gas extractor the worker can raise.
    extractor: UnitTypeId,
}

fn kinds(world: &SimWorld) -> Result<Kinds, Box<dyn Error>> {
    for hall in world
        .catalog
        .archetypes()
        .filter(|a| a.is_resource_dropoff && a.requires_structures.is_empty())
    {
        let worker = hall.trains_units.iter().find_map(|slug| {
            world
                .catalog
                .get_by_slug(slug)
                .filter(|p| !is_structure(p) && p.capabilities.harvester.is_some())
        });
        let Some(worker) = worker else { continue };
        let extractor = world
            .catalog
            .archetypes()
            .find(|a| a.capabilities.is_gas_extractor && worker.can_raise(a));
        if let Some(extractor) = extractor {
            return Ok(Kinds {
                hall: hall.unit_type_id,
                worker: worker.unit_type_id,
                extractor: extractor.unit_type_id,
            });
        }
    }
    Err("no hall training a harvester that raises a gas extractor".into())
}

/// A ground unit of `ME` that neither gathers nor builds: the walker of P-6.
fn soldier_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|a| {
            !is_structure(a)
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.capabilities.harvester.is_none()
                && !a.capabilities.can_construct()
                && a.ground_weapon.is_some()
        })
        .map(|a| a.unit_type_id)
        .ok_or("an armed ground soldier")?)
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
    assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
}

fn command(player: PlayerId, entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities,
        order,
        queue: false,
    }
}

/// Issues `order` from `player` to `entities` and returns the economy's verdict.
fn issue(
    world: &mut SimWorld,
    player: PlayerId,
    entities: Vec<EntityId>,
    order: UnitOrder,
    queue: bool,
) -> Result<GameCommandReceipt, GameCommandError> {
    step(
        world,
        vec![PlayerCommand {
            player_id: player,
            entities,
            order,
            queue,
        }],
    );
    world
        .game_command_outcomes()
        .first()
        .map_or(Err(GameCommandError::UnsupportedOrder), |outcome| {
            outcome.result.clone()
        })
}

/// The resource node at `cell`.
fn node_at(world: &SimWorld, cell: (u32, u32)) -> Result<ResourceNodeId, Box<dyn Error>> {
    Ok((0_u32..)
        .zip(world.map.resources())
        .find(|(_, n)| n.cell == cell)
        .map(|(i, _)| ResourceNodeId(i))
        .ok_or("no node at the cell")?)
}

/// The structure standing over `cell`: an extractor over a geyser, or a hall.
fn structure_at(world: &SimWorld, cell: (u32, u32)) -> Option<EntityId> {
    world.map.cell(cell.0, cell.1).ok()?.occupying_structure
}

/// The placed shape of `structure`.
fn shape_of(world: &SimWorld, structure: EntityId) -> Result<PlacedFootprint, Box<dyn Error>> {
    Ok(world
        .map
        .structures()
        .get(&structure)
        .ok_or("the structure is placed")?
        .footprint())
}

/// Whether `worker`'s body touches `shape`: at most its collision radius from it, as the map's
/// capsule predicate decides on the Q16 grid.
fn touches(
    world: &SimWorld,
    worker: EntityId,
    shape: &PlacedFootprint,
) -> Result<bool, Box<dyn Error>> {
    let entity = &world.entities[&worker];
    let radius = world.catalog.get(entity.unit_type_id)?.collision_radius;
    Ok(shape.capsule_meets(
        entity.position,
        entity.position,
        radius + SimScalar::from_raw(1 << 16),
    ))
}

fn gathering(world: &SimWorld, id: EntityId) -> bool {
    world.entities[&id].task.gather_ticks > 0
}

/// A flat 48 × 48 world on movement order `rotation`: three geysers and a mineral field, a hall
/// of `ME` at (2, 2) and one of `RIVAL` at (40, 40), and a full bank for both. The scratch
/// extractor takes [`BUILD_TICKS`] worked ticks.
fn world(rotation: u32) -> Result<(SimWorld, Kinds), Box<dyn Error>> {
    let map = GameMap::from_cells(
        48,
        48,
        vec![MapCell::default_ground(CliffLevel(0)); 48 * 48],
        vec![
            node(ResourceKind::Gas, GEYSER),
            node(ResourceKind::Gas, RIVAL_GEYSER),
            node(ResourceKind::Gas, BARE_GEYSER),
            node(ResourceKind::Mineral, FIELD),
        ],
        Vec::new(),
    )?;
    let mut world = sim_fixtures::try_world(map, 31)?;
    world.set_movement_order_rotation(rotation);
    let kinds = kinds(&world)?;
    world.catalog.get_mut(kinds.extractor)?.build_time_ticks = BUILD_TICKS;
    world.spawn_structure(kinds.hall, ME, 2, 2)?;
    world.spawn_structure(kinds.hall, RIVAL, 40, 40)?;
    for slot in [PlayerSlot::ALL[0], PlayerSlot::ALL[1]] {
        world.player_resources[slot].minerals = 10_000;
        world.player_resources[slot].gas = 10_000;
    }
    Ok((world, kinds))
}

/// Has `builder` of `player` lay `kinds.extractor` over the geyser at `cell`; returns the
/// foundation once it stands.
fn lay_extractor(
    world: &mut SimWorld,
    kinds: Kinds,
    player: PlayerId,
    builder: EntityId,
    cell: (u32, u32),
) -> Result<EntityId, Box<dyn Error>> {
    let order = UnitOrder::Build {
        structure_type: kinds.extractor,
        cell_x: cell.0 - 1,
        cell_y: cell.1 - 1,
    };
    issue(world, player, vec![builder], order, false)?;
    for _ in 0..600 {
        if let Some(foundation) = structure_at(world, cell) {
            assert!(!world.entities[&foundation].is_completed);
            return Ok(foundation);
        }
        step(world, Vec::new());
    }
    Err("the builder never laid the extractor".into())
}

/// Spawns a worker of `ME` at `at`.
fn worker(world: &mut SimWorld, kinds: Kinds, at: SimVec2) -> Result<EntityId, Box<dyn Error>> {
    Ok(world.spawn_unit(kinds.worker, ME, at)?)
}

/// Orders `workers` of `ME` to harvest the node at `cell`; the order must be admitted.
fn send(world: &mut SimWorld, workers: Vec<EntityId>, cell: (u32, u32)) -> TestResult {
    let target = node_at(world, cell)?;
    let receipt = issue(world, ME, workers, UnitOrder::Harvest { target }, false)?;
    assert!(matches!(receipt, GameCommandReceipt::Accepted { .. }));
    Ok(())
}

/// The wait's scene: a builder raising `ME`'s extractor over [`GEYSER`], and the foundation.
/// `builder_last` spawns the builder after `waiters` workers placed at `waiters_at` (so its
/// `EntityId` is the highest), otherwise before them (the lowest).
struct Scene {
    world: SimWorld,
    kinds: Kinds,
    waiters: Vec<EntityId>,
    extractor: EntityId,
}

fn scene(
    rotation: u32,
    waiters_at: &[SimVec2],
    builder_last: bool,
) -> Result<Scene, Box<dyn Error>> {
    let (mut world, kinds) = world(rotation)?;
    let builder_at = point(15.5, 6.5);
    let mut builder = None;
    if !builder_last {
        builder = Some(worker(&mut world, kinds, builder_at)?);
    }
    let waiters = waiters_at
        .iter()
        .map(|&at| worker(&mut world, kinds, at))
        .collect::<Result<Vec<_>, _>>()?;
    let builder = match builder {
        Some(id) => id,
        None => worker(&mut world, kinds, builder_at)?,
    };
    step(&mut world, Vec::new());
    let extractor = lay_extractor(&mut world, kinds, ME, builder, GEYSER)?;
    Ok(Scene {
        world,
        kinds,
        waiters,
        extractor,
    })
}

/// Steps until the extractor completes, checking every tick that no waiter gathers or is inside
/// it before completion (stop rule S-3); returns the completion tick.
fn until_completed(scene: &mut Scene) -> Result<u32, Box<dyn Error>> {
    for _ in 0..=2 * BUILD_TICKS {
        step(&mut scene.world, Vec::new());
        for &waiter in &scene.waiters {
            if scene.world.entities[&waiter].order_queue.front()
                == Some(&UnitOrder::Harvest {
                    target: node_at(&scene.world, GEYSER)?,
                })
                && !scene.world.entities[&scene.extractor].is_completed
            {
                assert!(!gathering(&scene.world, waiter), "S-3: gathered unfinished");
                assert_eq!(scene.world.entities[&waiter].housing(), None);
            }
        }
        if scene.world.entities[&scene.extractor].is_completed {
            return Ok(scene.world.current_tick);
        }
    }
    Err("the extractor never completed".into())
}

/// P-1: `Harvest` on one's own unfinished extractor is admitted; on another player's unfinished
/// extractor, or on a bare geyser, it is refused with `ExtractorRequired`.
#[test]
fn admission_accepts_only_ones_own_unfinished_extractor() -> TestResult {
    let (mut world, kinds) = world(0)?;
    let mine = worker(&mut world, kinds, point(15.5, 6.5))?;
    let theirs = world.spawn_unit(kinds.worker, RIVAL, point(15.5, 20.5))?;
    let crew = worker(&mut world, kinds, point(10.5, 10.5))?;
    step(&mut world, Vec::new());
    lay_extractor(&mut world, kinds, ME, mine, GEYSER)?;
    lay_extractor(&mut world, kinds, RIVAL, theirs, RIVAL_GEYSER)?;
    for (cell, expected) in [
        (GEYSER, None),
        (RIVAL_GEYSER, Some(GameCommandError::ExtractorRequired)),
        (BARE_GEYSER, Some(GameCommandError::ExtractorRequired)),
    ] {
        let target = node_at(&world, cell)?;
        let verdict = issue(
            &mut world,
            ME,
            vec![crew],
            UnitOrder::Harvest { target },
            false,
        );
        match expected {
            None => assert_eq!(verdict, Ok(GameCommandReceipt::Accepted { recipients: 1 })),
            Some(error) => assert_eq!(verdict, Err(error(target)), "{cell:?}"),
        }
    }
    Ok(())
}

/// P-2 and P-11: the worker walks to the extractor's edge, then stands there (`Idle`), outside it,
/// not idle, its order kept and its position fixed, counting `wait_ticks` up, until completion.
/// Returns the checksum at completion.
fn wait_beside(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut scene = scene(rotation, &[point(10.5, 12.5)], false)?;
    let waiter = scene.waiters[0];
    send(&mut scene.world, vec![waiter], GEYSER)?;
    let target = node_at(&scene.world, GEYSER)?;
    let shape = shape_of(&scene.world, scene.extractor)?;
    let mut stood: Option<(SimVec2, u16)> = None;
    while !scene.world.entities[&scene.extractor].is_completed {
        step(&mut scene.world, Vec::new());
        if scene.world.entities[&scene.extractor].is_completed {
            break;
        }
        let actor = &scene.world.entities[&waiter];
        assert_eq!(
            actor.order_queue.front(),
            Some(&UnitOrder::Harvest { target })
        );
        assert!(!actor.is_idle(), "a waiting worker is not idle (5.0.14)");
        assert_eq!(actor.housing(), None, "it waits outside");
        assert!(!gathering(&scene.world, waiter), "S-3");
        assert!(
            actor.is_mineral_walking,
            "a ghost while it walks and waits (D-4)"
        );
        if let Some((at, waited)) = stood {
            assert_eq!(actor.position, at, "it stands");
            assert_eq!(actor.task.wait_ticks, waited + 1, "it counts its wait");
            assert_eq!(actor.current_anim, AnimState::Idle);
            stood = Some((at, actor.task.wait_ticks));
        } else if touches(&scene.world, waiter, &shape)? && actor.task.wait_ticks > 0 {
            stood = Some((actor.position, actor.task.wait_ticks));
        }
    }
    assert!(
        stood.is_some(),
        "the worker reached the edge before completion"
    );
    Ok(scene.world.compute_checksum())
}

#[test]
fn a_worker_waits_beside_an_unfinished_extractor() -> TestResult {
    let checksums = ROTATIONS
        .iter()
        .map(|&rotation| wait_beside(rotation))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "P-11: {checksums:?}"
    );
    Ok(())
}

/// What [`grant`] observed.
struct GrantRun {
    /// The tick the extractor completed on.
    completed: u32,
    /// The tick a waiter was granted the node on.
    granted_on: u32,
    /// The granted waiter.
    granted: EntityId,
    /// The waiter that arrived first.
    near: EntityId,
    /// The checksum one tick after the grant.
    checksum: u64,
}

/// P-3: the grant tick and the granted waiter of a scene whose near waiter arrives first and far
/// waiter later, with the builder's and the waiters' `EntityId`s in the order given; and the
/// checksum one tick after the grant (P-11).
fn grant(rotation: u32, builder_last: bool, near_first: bool) -> Result<GrantRun, Box<dyn Error>> {
    let near = point(14.5, 9.5);
    let far = point(6.5, 16.5);
    let spots = if near_first { [near, far] } else { [far, near] };
    let mut scene = scene(rotation, &spots, builder_last)?;
    let (near_id, far_id) = if near_first {
        (scene.waiters[0], scene.waiters[1])
    } else {
        (scene.waiters[1], scene.waiters[0])
    };
    send(&mut scene.world, scene.waiters.clone(), GEYSER)?;
    let completed = until_completed(&mut scene)?;
    for &waiter in &scene.waiters {
        assert!(
            scene.world.entities[&waiter].task.wait_ticks > 0,
            "both wait"
        );
        assert!(
            !gathering(&scene.world, waiter),
            "no grant on the completion tick (D-2)"
        );
    }
    assert!(
        scene.world.entities[&near_id].task.wait_ticks
            > scene.world.entities[&far_id].task.wait_ticks,
        "the near waiter arrived first"
    );
    step(&mut scene.world, Vec::new());
    let granted: Vec<EntityId> = scene
        .waiters
        .iter()
        .copied()
        .filter(|&id| gathering(&scene.world, id))
        .collect();
    assert_eq!(granted.len(), 1, "one gatherer at a time");
    let hides = scene
        .world
        .catalog
        .get(scene.kinds.extractor)?
        .capabilities
        .hides_harvesters;
    let inside = scene.world.entities[&granted[0]].housing();
    assert_eq!(
        inside,
        hides.then_some(scene.extractor),
        "housed if it hides harvesters"
    );
    let other = if granted[0] == near_id {
        far_id
    } else {
        near_id
    };
    assert!(
        scene.world.entities[&other].task.wait_ticks > 0,
        "the other waits on"
    );
    step(&mut scene.world, Vec::new());
    Ok(GrantRun {
        completed,
        granted_on: scene.world.current_tick - 1,
        granted: granted[0],
        near: near_id,
        checksum: scene.world.compute_checksum(),
    })
}

#[test]
fn completion_grants_by_arrival_order() -> TestResult {
    for builder_last in [false, true] {
        for near_first in [false, true] {
            let mut checksums = Vec::new();
            for rotation in ROTATIONS {
                let run = grant(rotation, builder_last, near_first)?;
                assert_eq!(
                    run.granted_on,
                    run.completed + 1,
                    "every waiter claims the next tick"
                );
                assert_eq!(
                    run.granted, run.near,
                    "the longest wait wins, whatever the ids"
                );
                checksums.push(run.checksum);
            }
            assert!(
                checksums.windows(2).all(|pair| pair[0] == pair[1]),
                "P-11 {builder_last} {near_first}: {checksums:?}"
            );
        }
    }
    Ok(())
}

/// P-3: two waiters that waited equally long on the completion tick: the lower `EntityId` is
/// granted, whichever was spawned nearer.
#[test]
fn an_equal_wait_grants_the_lower_id() -> TestResult {
    let mut scene = scene(0, &[point(6.5, 16.5), point(14.5, 9.5)], true)?;
    send(&mut scene.world, scene.waiters.clone(), GEYSER)?;
    until_completed(&mut scene)?;
    for &waiter in &scene.waiters {
        scene
            .world
            .entities
            .get_mut(&waiter)
            .ok_or("waiter")?
            .task
            .wait_ticks = 40;
    }
    step(&mut scene.world, Vec::new());
    let lower = *scene.waiters.iter().min().ok_or("waiters")?;
    assert!(gathering(&scene.world, lower));
    assert!(scene
        .waiters
        .iter()
        .filter(|&&id| id != lower)
        .all(|&id| !gathering(&scene.world, id)));
    Ok(())
}

/// How P-4's extractor is lost.
#[derive(Clone, Copy, Debug)]
enum Loss {
    /// `CancelConstruction` by its owner.
    Cancelled,
    /// Killed by a rival's unit.
    Destroyed,
}

/// Loses `scene`'s extractor as `loss` says.
fn inflict(scene: &mut Scene, loss: Loss) -> TestResult {
    match loss {
        Loss::Cancelled => {
            step(
                &mut scene.world,
                vec![command(
                    ME,
                    vec![scene.extractor],
                    UnitOrder::CancelConstruction,
                )],
            );
        }
        Loss::Destroyed => {
            // The builder is called away, so the foundation's health no longer rises with its
            // work, and one shot kills it.
            let foundation = UnitOrder::Construct {
                foundation: scene.extractor,
            };
            let builders: Vec<EntityId> = scene
                .world
                .entities
                .values()
                .filter(|e| e.order_queue.front() == Some(&foundation))
                .map(|e| e.id)
                .collect();
            step(
                &mut scene.world,
                vec![command(ME, builders, UnitOrder::Stop)],
            );
            let rifle = soldier_kind(&scene.world)?;
            let enemy = scene.world.spawn_unit(rifle, RIVAL, point(24.5, 6.5))?;
            scene
                .world
                .entities
                .get_mut(&scene.extractor)
                .ok_or("extractor")?
                .hp = SimScalar::ONE;
            step(
                &mut scene.world,
                vec![command(
                    RIVAL,
                    vec![enemy],
                    UnitOrder::attack(scene.extractor),
                )],
            );
        }
    }
    Ok(())
}

/// P-4: the extractor lost while two workers wait: each `Harvest` ends with `ExtractorLost`, and
/// the queued order behind it runs. Returns the end checksum.
fn lose(rotation: u32, loss: Loss) -> Result<u64, Box<dyn Error>> {
    let mut scene = scene(rotation, &[point(14.5, 9.5), point(12.5, 11.5)], false)?;
    send(&mut scene.world, scene.waiters.clone(), GEYSER)?;
    let behind = UnitOrder::Move {
        target: point(4.5, 30.5),
    };
    step(
        &mut scene.world,
        vec![PlayerCommand {
            queue: true,
            ..command(ME, scene.waiters.clone(), behind.clone())
        }],
    );
    for _ in 0..120 {
        step(&mut scene.world, Vec::new());
    }
    for &waiter in &scene.waiters {
        assert!(scene.world.entities[&waiter].task.wait_ticks > 0, "waiting");
    }
    inflict(&mut scene, loss)?;
    // A cancelled foundation is dead from the command phase, so its waiters' orders may end on
    // the loss's own tick: the events of that tick count too.
    let mut ended = Vec::new();
    for _ in 0..200 {
        ended.extend(
            scene
                .world
                .task_events()
                .iter()
                .filter(|event| event.kind == TaskEventKind::ExtractorLost)
                .map(|event| event.entity),
        );
        if ended.len() == scene.waiters.len() {
            break;
        }
        step(&mut scene.world, Vec::new());
    }
    assert!(
        scene
            .world
            .entities
            .get(&scene.extractor)
            .is_none_or(|extractor| !extractor.is_alive()),
        "{loss:?}: the extractor is lost ({:?})",
        scene
            .world
            .entities
            .get(&scene.extractor)
            .map(|e| (e.hp, e.is_completed)),
    );
    ended.sort_unstable();
    let mut expected = scene.waiters.clone();
    expected.sort_unstable();
    assert_eq!(
        ended, expected,
        "{loss:?}: every waiter's order ends with ExtractorLost"
    );
    for &waiter in &scene.waiters {
        assert_eq!(
            scene.world.entities[&waiter].order_queue.front(),
            Some(&behind),
            "{loss:?}: the queue is kept"
        );
    }
    Ok(scene.world.compute_checksum())
}

#[test]
fn losing_the_extractor_ends_the_wait() -> TestResult {
    for loss in [Loss::Cancelled, Loss::Destroyed] {
        let checksums = ROTATIONS
            .iter()
            .map(|&rotation| lose(rotation, loss))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            checksums.windows(2).all(|pair| pair[0] == pair[1]),
            "P-11 {loss:?}: {checksums:?}"
        );
    }
    Ok(())
}

/// P-5: a new player order during the wait replaces the `Harvest`; when the extractor completes
/// nothing re-issues the gather.
#[test]
fn a_new_order_ends_the_wait() -> TestResult {
    let mut scene = scene(0, &[point(14.5, 9.5)], false)?;
    let waiter = scene.waiters[0];
    send(&mut scene.world, vec![waiter], GEYSER)?;
    for _ in 0..120 {
        step(&mut scene.world, Vec::new());
    }
    assert!(scene.world.entities[&waiter].task.wait_ticks > 0, "waiting");
    let elsewhere = point(12.5, 9.5);
    step(
        &mut scene.world,
        vec![command(
            ME,
            vec![waiter],
            UnitOrder::Move { target: elsewhere },
        )],
    );
    until_completed(&mut scene)?;
    for _ in 0..50 {
        step(&mut scene.world, Vec::new());
        let actor = &scene.world.entities[&waiter];
        assert!(!matches!(
            actor.order_queue.front(),
            Some(UnitOrder::Harvest { .. })
        ));
        assert!(!gathering(&scene.world, waiter));
    }
    Ok(())
}

/// Switches `world`'s contact phase to `pipeline`.
fn use_pipeline(world: &mut SimWorld, pipeline: MovementPipeline) -> TestResult {
    let rules = world.catalog.movement_rules();
    world
        .catalog
        .set_movement_rules(rules.with_contact(ContactRules {
            pipeline,
            ..rules.contact()
        })?);
    Ok(())
}

/// How P-6's waiting worker is left before a soldier walks through where it stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stand {
    /// Waiting at the extractor, as the harvest leaves it.
    Waiting,
    /// Stopped where it stood: an idle body, the control that the walk meets it.
    Stopped,
    /// Stopped and moved far away: the walk with no worker in its way.
    Away,
}

/// The positions of the worker and of a soldier of `ME` walking through where it stands, over 60
/// ticks under `Horizon`, with the worker left as `stand` says.
fn walk_through(stand: Stand) -> Result<Vec<(SimVec2, SimVec2)>, Box<dyn Error>> {
    let mut scene = scene(0, &[point(14.5, 9.5)], false)?;
    use_pipeline(&mut scene.world, MovementPipeline::Horizon)?;
    let waiter = scene.waiters[0];
    send(&mut scene.world, vec![waiter], GEYSER)?;
    for _ in 0..120 {
        step(&mut scene.world, Vec::new());
    }
    assert!(scene.world.entities[&waiter].task.wait_ticks > 0, "waiting");
    let at = scene.world.entities[&waiter].position;
    // Past the waiter along the extractor's side: perpendicular to the line from the geyser.
    let out = at - centre(GEYSER);
    let across = SimVec2::new(-out.y, out.x);
    let soldier = soldier_kind(&scene.world)?;
    let walker = scene
        .world
        .spawn_unit(soldier, ME, at + across * SimScalar::from_num(1.5))?;
    let target = at - across * SimScalar::from_num(1.5);
    let mut commands = vec![command(ME, vec![walker], UnitOrder::Move { target })];
    if stand != Stand::Waiting {
        commands.push(command(ME, vec![waiter], UnitOrder::Stop));
    }
    if stand == Stand::Away {
        scene
            .world
            .entities
            .get_mut(&waiter)
            .ok_or("waiter")?
            .position = point(4.5, 40.5);
    }
    step(&mut scene.world, commands);
    let mut trace = Vec::new();
    for _ in 0..60 {
        step(&mut scene.world, Vec::new());
        trace.push((
            scene.world.entities[&waiter].position,
            scene.world.entities[&walker].position,
        ));
    }
    if stand == Stand::Waiting {
        assert!(
            trace.iter().all(|(worker, _)| *worker == at),
            "the waiter is never moved"
        );
        assert!(
            !gathering(&scene.world, waiter) && scene.world.entities[&waiter].task.wait_ticks > 0
        );
    }
    Ok(trace)
}

/// P-6: under `Horizon`, a soldier walks through a waiting worker exactly as it walks where no
/// worker stands, and the worker is never moved; the same worker stopped there is met.
#[test]
fn a_waiting_worker_is_no_body() -> TestResult {
    let waiting = walk_through(Stand::Waiting)?;
    let away = walk_through(Stand::Away)?;
    let walker_of =
        |trace: &[(SimVec2, SimVec2)]| trace.iter().map(|(_, w)| *w).collect::<Vec<_>>();
    assert_eq!(
        walker_of(&waiting),
        walker_of(&away),
        "the waiter is no body to the walker"
    );
    let stopped = walk_through(Stand::Stopped)?;
    assert_ne!(stopped, waiting, "a stopped body there is met");
    Ok(())
}

/// P-7: a worker trained with its hall's rally on the geyser under `ME`'s unfinished extractor
/// takes `Harvest` and waits at the extractor.
#[test]
fn a_rally_to_an_unfinished_extractor_waits() -> TestResult {
    let mut scene = scene(0, &[], false)?;
    // A scratch train time, so the worker comes out while the extractor still rises.
    scene
        .world
        .catalog
        .get_mut(scene.kinds.worker)?
        .build_time_ticks = 20;
    let hall = structure_at(&scene.world, (3, 3)).ok_or("the hall")?;
    let geyser = node_at(&scene.world, GEYSER)?;
    issue(
        &mut scene.world,
        ME,
        vec![hall],
        UnitOrder::SetRally {
            target: RallyTarget::Node(geyser),
            slot: None,
        },
        false,
    )?;
    scene
        .world
        .try_queue_production(ME, &[hall], scene.kinds.worker)?;
    let next = scene.world.next_entity_id;
    let limit = scene
        .world
        .catalog
        .get(scene.kinds.worker)?
        .build_time_ticks
        + 2;
    for _ in 0..limit {
        step(&mut scene.world, Vec::new());
        if scene.world.next_entity_id > next {
            break;
        }
    }
    let child = EntityId(next);
    assert_eq!(
        scene.world.entities[&child].order_queue.front(),
        Some(&UnitOrder::Harvest { target: geyser })
    );
    let mut waited = false;
    while !scene.world.entities[&scene.extractor].is_completed {
        step(&mut scene.world, Vec::new());
        waited |=
            scene.world.entities[&child].task.wait_ticks > 0 && !gathering(&scene.world, child);
    }
    assert!(waited, "the rallied worker waited at the extractor");
    Ok(())
}

/// P-8: a worker carrying minerals ordered to the unfinished extractor delivers first, then walks
/// to the extractor and waits.
#[test]
fn cargo_is_delivered_before_the_wait() -> TestResult {
    let mut scene = scene(0, &[point(10.5, 10.5)], false)?;
    let waiter = scene.waiters[0];
    scene.world.entities.get_mut(&waiter).ok_or("waiter")?.cargo = Some(Cargo {
        kind: ResourceKind::Mineral,
        amount: 5,
    });
    let bank = scene.world.player_resources[PlayerSlot::ALL[0]].minerals;
    send(&mut scene.world, vec![waiter], GEYSER)?;
    let shape = shape_of(&scene.world, scene.extractor)?;
    let mut delivered_on = None;
    let mut waited_on = None;
    while !scene.world.entities[&scene.extractor].is_completed {
        step(&mut scene.world, Vec::new());
        let actor = &scene.world.entities[&waiter];
        if delivered_on.is_none() && actor.cargo.is_none() {
            assert_eq!(
                scene.world.player_resources[PlayerSlot::ALL[0]].minerals,
                bank + 5
            );
            delivered_on = Some(scene.world.current_tick);
        }
        if waited_on.is_none()
            && actor.task.wait_ticks > 0
            && touches(&scene.world, waiter, &shape)?
        {
            waited_on = Some(scene.world.current_tick);
        }
    }
    let (delivered, waited) = (delivered_on.ok_or("delivered")?, waited_on.ok_or("waited")?);
    assert!(
        delivered < waited,
        "delivery first ({delivered}), then the wait ({waited})"
    );
    Ok(())
}

/// Plan `2026-12-03-harvest-yields-to-queued-orders` P-9 (D-5, B-284): a `Move` queued behind a
/// worker waiting at its own unfinished extractor waits through the wait, the worker gathers once
/// the extractor completes, delivers, and only then moves. A builder with nothing queued behind
/// its work gathers from the extractor it finished; one with a `Move` queued walks it instead
/// (pinned: plan `2026-12-03-worker-to-unfinished-extractor` D-5).
#[test]
fn a_queued_order_behind_the_wait_runs_after_one_trip() -> TestResult {
    let mut scene = scene(0, &[point(14.5, 9.5)], false)?;
    let waiter = scene.waiters[0];
    let geyser = node_at(&scene.world, GEYSER)?;
    let builder = scene
        .world
        .entities
        .values()
        .find(|e| {
            e.order_queue.front()
                == Some(&UnitOrder::Construct {
                    foundation: scene.extractor,
                })
        })
        .map(|e| e.id)
        .ok_or("the builder")?;
    send(&mut scene.world, vec![waiter], GEYSER)?;
    let away = UnitOrder::Move {
        target: point(4.5, 30.5),
    };
    step(
        &mut scene.world,
        vec![PlayerCommand {
            queue: true,
            ..command(ME, vec![waiter], away.clone())
        }],
    );
    until_completed(&mut scene)?;
    assert_eq!(
        scene.world.entities[&waiter].order_queue.front(),
        Some(&UnitOrder::Harvest { target: geyser }),
        "the wait kept the harvest"
    );
    let (mut gathered, mut carried) = (false, false);
    for _ in 0..2_000 {
        step(&mut scene.world, Vec::new());
        let entity = &scene.world.entities[&waiter];
        gathered |= entity.task.gather_ticks > 0;
        let carrying = entity.cargo.is_some();
        if carried && !carrying {
            assert!(gathered, "it gathered once");
            let queue: Vec<_> = entity.order_queue.iter().cloned().collect();
            assert_eq!(
                queue,
                std::slice::from_ref(&away),
                "it yields at the delivery"
            );
            break;
        }
        if !carrying {
            assert!(
                matches!(entity.order_queue.front(), Some(UnitOrder::Harvest { .. })),
                "no yield before the delivery"
            );
        }
        carried = carrying;
    }
    assert!(gathered && carried, "the waiter never delivered");
    assert!(
        scene.world.entities[&builder]
            .order_queue
            .front()
            .is_some_and(
                |order| matches!(order, UnitOrder::Harvest { target } if *target == geyser)
            ),
        "the builder with nothing queued gathers"
    );

    // A builder with a `Move` queued behind its `Build` walks it once the extractor completes.
    let (mut world, kinds) = world(0)?;
    let builder = worker(&mut world, kinds, point(15.5, 6.5))?;
    step(&mut world, Vec::new());
    let build = UnitOrder::Build {
        structure_type: kinds.extractor,
        cell_x: GEYSER.0 - 1,
        cell_y: GEYSER.1 - 1,
    };
    issue(&mut world, ME, vec![builder], build, false)?;
    step(
        &mut world,
        vec![PlayerCommand {
            queue: true,
            ..command(ME, vec![builder], away.clone())
        }],
    );
    assert_eq!(world.entities[&builder].order_queue.len(), 2, "queued");
    for _ in 0..(4 * BUILD_TICKS) {
        step(&mut world, Vec::new());
        if structure_at(&world, GEYSER).is_some_and(|id| world.entities[&id].is_completed) {
            step(&mut world, Vec::new());
            let queue: Vec<_> = world.entities[&builder]
                .order_queue
                .iter()
                .cloned()
                .collect();
            assert_eq!(queue, [away], "the builder with a queue follows it");
            return Ok(());
        }
    }
    Err("the extractor never completed".into())
}
