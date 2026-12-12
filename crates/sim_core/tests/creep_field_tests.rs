//! CR-2 to CR-6 and CR-12 of plan `2026-12-02-creep` (WP2): the simulation's creep field
//! through the public tick API.
//!
//! # Responsibility
//! Proves on real worlds and the shipped catalogs that a creep source grows nearest first by
//! exactly one cell per period (`creep_rules.ron`), applies its build mask while under
//! construction and its birth mask on completion, that overlapping sources fill faster and keep
//! support equal to a rebuild from the sources, that a dead source's creep recedes one cell per
//! decay step farthest first while cells another source supports stay, that a start town hall
//! has its full creep at tick 0, and that creep is hashed and deterministic.
//!
//! # How it fits
//! WP2 is latent: no shipped archetype names a creep source. Each test therefore names the
//! first creep rule on a structure archetype chosen by its shape (an odd square footprint),
//! never by identity, as a later data change will (charter §3.3). Every rate and mask is read
//! from the loaded rules, so a calibration of `creep_rules.ron` (Q0166) changes no test.
//!
//! # Invariants
//! - Behaviour is reached through `step` and `PlayerCommand`; setup may spawn, set money, lift
//!   prerequisites, edit the catalog or kill an entity, never while a test measures.
//! - Every step must leave no diagnostic.

use sim_core::catalog::CreepSourceRule;
use sim_core::creep::CreepPhase;
use sim_core::scenario::{build_world_with_catalogs, PlayerSetup};
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, MapFile, ResourceKind, ResourceNode};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, ShapeKind, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;
const MAP: &str = include_str!("../../../assets/maps/default_arena.scmap.ron");

fn centre(cell: (u32, u32)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::HALF,
    )
}

/// A `SIDE`-cell world with `nodes`, prerequisites lifted and money that never decides: flat,
/// or with every column from `plateau` on one cliff level up (no ramp).
fn world_on(nodes: Vec<ResourceNode>, plateau: Option<u32>) -> Result<SimWorld, Box<dyn Error>> {
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    if let Some(from) = plateau {
        for (index, cell) in (0_u32..).zip(cells.iter_mut()) {
            if index % SIDE >= from {
                cell.cliff_level = CliffLevel(1);
            }
        }
    }
    let map = GameMap::from_cells(SIDE, SIDE, cells, nodes, Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 5)?;
    let ids: Vec<UnitTypeId> = world.catalog.archetypes().map(|a| a.unit_type_id).collect();
    for id in ids {
        world.catalog.get_mut(id)?.requires_structures.clear();
    }
    world.player_resources[PlayerSlot::ALL[0]].minerals = 1_000_000;
    world.player_resources[PlayerSlot::ALL[0]].gas = 1_000_000;
    Ok(world)
}

/// A flat [`world_on`] with `nodes`.
fn flat_world(nodes: Vec<ResourceNode>) -> Result<SimWorld, Box<dyn Error>> {
    world_on(nodes, None)
}

/// The first structure archetype with an odd square footprint that is no gas extractor, and
/// its side in cells.
fn odd_structure(world: &SimWorld) -> Result<(UnitTypeId, u32), Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find_map(|archetype| match archetype.shape {
            ShapeKind::BuildingDome {
                footprint_w,
                footprint_h,
                ..
            } if footprint_w == footprint_h
                && footprint_w % 2 == 1
                && !archetype.capabilities.is_gas_extractor =>
            {
                Some((archetype.unit_type_id, u32::from(footprint_w)))
            }
            _ => None,
        })
        .ok_or_else(|| "no structure with an odd square footprint".into())
}

/// The first creep rule with a build mask (the town hall analogues' `makeCreep8x6`).
fn rule_with_build(world: &SimWorld) -> Result<CreepSourceRule, Box<dyn Error>> {
    world
        .catalog
        .creep_rules()
        .sources()
        .iter()
        .find(|rule| rule.build.is_some())
        .cloned()
        .ok_or_else(|| "no creep rule with a build mask".into())
}

/// Makes `structure` a creep source of `rule`: the data change a Swarm row will carry.
fn name_source(world: &mut SimWorld, structure: UnitTypeId, rule: &CreepSourceRule) -> TestResult {
    world.catalog.get_mut(structure)?.capabilities.creep_source = Some(rule.name.clone());
    Ok(())
}

fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    };
    world.step(&bundle);
    assert_eq!(world.diagnostics(), []);
}

fn step(world: &mut SimWorld) {
    step_with(world, Vec::new());
}

fn count(world: &SimWorld) -> u32 {
    world.creep().field().count()
}

/// The ticks after the activation at which the k-th growth step (k = 1, 2, …) of period
/// `period` falls, up to `limit`: `⌈k · period⌉`, computed in the exact fixed-point raw form.
fn step_ticks(period: SimScalar, limit: u32) -> Vec<u32> {
    let raw = i128::from(period.raw());
    let one = 1_i128 << 32;
    (1_i128..=i128::from(limit) + 1)
        .map(|k| (k * raw + one - 1) / one)
        .take_while(|&tick| tick <= i128::from(limit))
        .filter_map(|tick| u32::try_from(tick).ok())
        .collect()
}

/// The anchor cell of a structure spawned at `cell` with an odd footprint of side `side`.
fn anchor(cell: (u32, u32), side: u32) -> (u32, u32) {
    (cell.0 + side / 2, cell.1 + side / 2)
}

/// CR-3: under construction the build mask; on completion the birth mask; then exactly one
/// new cell every period (an exact fractional period, checked over 1,000 ticks) until the
/// grown mask is full at the predicted tick.
#[test]
fn a_source_builds_births_and_grows_one_cell_per_exact_period() -> TestResult {
    let mut world = flat_world(Vec::new())?;
    let (structure, side) = odd_structure(&world)?;
    let rule = rule_with_build(&world)?;
    name_source(&mut world, structure, &rule)?;
    let builder = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.can_construct())
        .map(|a| a.unit_type_id)
        .ok_or("no builder")?;
    // Beside the site, so it is in sight at admission (a row may refuse `Fogged` cells), after
    // one tick has computed vision.
    let worker = world.spawn_unit(builder, ME, centre((28, 32)))?;
    let site = (30, 30);
    step(&mut world);
    step_with(
        &mut world,
        vec![PlayerCommand {
            player_id: ME,
            entities: vec![worker],
            order: UnitOrder::Build {
                structure_type: structure,
                cell_x: site.0,
                cell_y: site.1,
            },
            queue: false,
        }],
    );
    let mut foundation = None;
    for _ in 0..600 {
        foundation = world
            .entities
            .values()
            .find(|e| e.unit_type_id == structure)
            .map(|e| e.id);
        if foundation.is_some() {
            break;
        }
        step(&mut world);
    }
    let foundation = foundation.ok_or("the builder never laid the foundation")?;
    // The foundation was laid after this tick's creep phase; the next tick applies the build mask.
    step(&mut world);
    let build = rule.build.as_ref().ok_or("no build mask")?;
    let source = world.creep().source_of(foundation).ok_or("no source")?;
    assert_eq!(source.phase(), CreepPhase::Build);
    assert_eq!(source.anchor(), anchor(site, side));
    assert_eq!(count(&world), u32::try_from(build.len())?);
    // Construction: the build mask holds, nothing grows.
    let mut completed = None;
    for _ in 0..10_000 {
        step(&mut world);
        let source = world.creep().source_of(foundation).ok_or("no source")?;
        if source.phase() != CreepPhase::Build {
            completed = Some(world.current_tick);
            break;
        }
        assert_eq!(count(&world), u32::try_from(build.len())?);
    }
    let completed = completed.ok_or("construction never completed")?;
    assert!(world.entities[&foundation].construction.is_none());
    assert_eq!(count(&world), u32::try_from(rule.birth.len())?);
    // Growth: one claim per period, at ⌈k · period⌉ ticks after the birth.
    let mut claims = Vec::new();
    let mut last = count(&world);
    while world
        .creep()
        .source_of(foundation)
        .map(sim_core::creep::CreepSourceState::phase)
        == Some(CreepPhase::Growing)
    {
        step(&mut world);
        let now = count(&world);
        assert!(now - last <= 1, "one cell per period");
        if now > last {
            claims.push(world.current_tick - completed);
        }
        last = now;
        assert!(
            world.current_tick - completed < 20_000,
            "growth never ended"
        );
    }
    let first_thousand: Vec<u32> = claims.iter().copied().filter(|&t| t <= 1_000).collect();
    assert_eq!(first_thousand, step_ticks(rule.period_ticks, 1_000));
    // Open ground: the whole grown mask, full at the tick of the last predicted step.
    assert_eq!(count(&world), u32::try_from(rule.grown.len())?);
    let steps = rule.grown.len() - rule.birth.len();
    let predicted = step_ticks(rule.period_ticks, 100_000);
    assert_eq!(claims.len(), steps);
    assert_eq!(claims.last(), predicted.get(steps - 1));
    Ok(())
}

/// The world for CR-4 and CR-5: `structures` at the given cells, each naming no source until
/// [`name_source`] is called.
fn world_with_structures(
    cells: &[(u32, u32)],
) -> Result<(SimWorld, Vec<EntityId>), Box<dyn Error>> {
    let mut world = flat_world(Vec::new())?;
    let (structure, _) = odd_structure(&world)?;
    let mut ids = Vec::new();
    for &(x, y) in cells {
        ids.push(world.spawn_structure(structure, ME, x, y)?);
    }
    Ok((world, ids))
}

/// The first tick (after naming the source) at which every cell of `cells` has creep.
fn ticks_to_cover(world: &mut SimWorld, cells: &[u32], limit: u32) -> Result<u32, Box<dyn Error>> {
    for tick in 1..=limit {
        step(world);
        assert_eq!(
            world.creep().rebuilt_support(),
            world.creep().field().support()
        );
        if cells
            .iter()
            .all(|&cell| world.creep().field().has_creep_index(cell))
        {
            return Ok(tick);
        }
    }
    Err("the cells were never covered".into())
}

/// CR-4: two overlapping sources fill their overlap sooner than one alone, and the support
/// counts always equal a rebuild from the sources.
#[test]
fn overlapping_sources_fill_faster_and_support_equals_a_rebuild() -> TestResult {
    let cells = [(18, 30), (28, 30)];
    let (mut both, ids) = world_with_structures(&cells)?;
    let (mut alone, _) = world_with_structures(&cells[..1])?;
    let (structure, _) = odd_structure(&both)?;
    let rule = rule_with_build(&both)?;
    name_source(&mut both, structure, &rule)?;
    name_source(&mut alone, structure, &rule)?;
    // Completed structures that come to name a source take their birth mask, as on completion.
    step(&mut both);
    step(&mut alone);
    assert_eq!(count(&both), 2 * u32::try_from(rule.birth.len())?);
    let order = |world: &SimWorld, id: EntityId| -> Result<Vec<u32>, Box<dyn Error>> {
        Ok(world
            .creep()
            .source_of(id)
            .ok_or("no source")?
            .order()
            .to_vec())
    };
    let (first, second) = (order(&both, ids[0])?, order(&both, ids[1])?);
    let overlap: Vec<u32> = first
        .iter()
        .copied()
        .filter(|c| second.contains(c))
        .collect();
    assert_ne!(overlap.len(), 0);
    let with_two = ticks_to_cover(&mut both, &overlap, 10_000)?;
    let with_one = ticks_to_cover(&mut alone, &overlap, 10_000)?;
    assert!(
        with_two < with_one,
        "two sources {with_two} ticks, one {with_one}"
    );
    Ok(())
}

/// CR-5: a dead source's creep recedes one cell per decay step, farthest from it first, and
/// the cells another source supports keep their creep.
#[test]
fn a_dead_sources_creep_recedes_farthest_first_and_shared_cells_stay() -> TestResult {
    let cells = [(18, 30), (28, 30)];
    let mut world = flat_world(Vec::new())?;
    let (structure, _) = odd_structure(&world)?;
    let rule = rule_with_build(&world)?;
    name_source(&mut world, structure, &rule)?;
    let mut ids = Vec::new();
    for &(x, y) in &cells {
        ids.push(world.spawn_structure(structure, ME, x, y)?);
    }
    let first = world
        .creep()
        .source_of(ids[0])
        .ok_or("no source")?
        .order()
        .to_vec();
    let second = world
        .creep()
        .source_of(ids[1])
        .ok_or("no source")?
        .order()
        .to_vec();
    let lost: Vec<u32> = first
        .iter()
        .copied()
        .filter(|c| !second.contains(c))
        .collect();
    world.entities.get_mut(&ids[0]).ok_or("no structure")?.hp = SimScalar::ZERO;
    let mut stopped = None;
    for _ in 0..10 {
        step(&mut world);
        if world.creep().source_of(ids[0]).is_none() {
            stopped = Some(world.current_tick);
            break;
        }
    }
    let stopped = stopped.ok_or("the dead source never stopped")?;
    assert_eq!(world.creep().patches().len(), 1);
    let decay = world.catalog.creep_rules().decay().ok_or("no decay rule")?;
    assert_eq!(world.creep().patches()[0].cells().len(), lost.len());
    let mut removals = Vec::new();
    let mut removed_cells = Vec::new();
    let mut before: Vec<bool> = (0..SIDE * SIDE)
        .map(|cell| world.creep().field().has_creep_index(cell))
        .collect();
    while !world.creep().patches().is_empty() {
        step(&mut world);
        for (cell, had) in (0_u32..).zip(before.iter_mut()) {
            let has = world.creep().field().has_creep_index(cell);
            if *had && !has {
                removals.push(world.current_tick - stopped);
                removed_cells.push(cell);
            }
            *had = has;
        }
        assert!(
            world.current_tick - stopped < 50_000,
            "recession never ended"
        );
    }
    let mut sorted_lost = lost.clone();
    sorted_lost.sort_unstable();
    let mut sorted_removed = removed_cells.clone();
    sorted_removed.sort_unstable();
    assert_eq!(sorted_removed, sorted_lost, "exactly the unshared cells");
    assert_eq!(
        removals,
        step_ticks(decay.step_ticks, *removals.last().ok_or("none")?)
    );
    // Farthest first: the reverse of the dead source's growth order.
    let place = |cell: &u32| first.iter().position(|c| c == cell);
    let places: Vec<Option<usize>> = removed_cells.iter().map(place).collect();
    assert!(
        places.windows(2).all(|pair| pair[0] > pair[1]),
        "farthest first: {places:?}"
    );
    assert!(second
        .iter()
        .all(|&cell| world.creep().field().has_creep_index(cell)));
    assert_eq!(count(&world), u32::try_from(second.len())?);
    Ok(())
}

/// CR-2 on a world: growth never covers a resource node's footprint, never climbs a cliff
/// without a ramp, and the same world grows the same order twice.
#[test]
fn growth_skips_nodes_and_cliffs_and_is_reproducible() -> TestResult {
    let build = || -> Result<(SimWorld, EntityId), Box<dyn Error>> {
        let mut world = world_on(
            vec![ResourceNode {
                pos: centre((36, 30)),
                kind: ResourceKind::Mineral,
                remaining: 1_500,
                cell: (36, 30),
                placed: None,
            }],
            Some(22),
        )?;
        let (structure, _) = odd_structure(&world)?;
        let rule = rule_with_build(&world)?;
        name_source(&mut world, structure, &rule)?;
        let id = world.spawn_structure(structure, ME, 26, 28)?;
        Ok((world, id))
    };
    let (mut world, id) = build()?;
    let (twin, twin_id) = build()?;
    let order = world
        .creep()
        .source_of(id)
        .ok_or("no source")?
        .order()
        .to_vec();
    assert_eq!(
        twin.creep().source_of(twin_id).ok_or("no source")?.order(),
        order.as_slice()
    );
    for _ in 0..4_000 {
        step(&mut world);
    }
    for cell in 0..SIDE * SIDE {
        let (x, y) = (cell % SIDE, cell / SIDE);
        let map_cell = world.map.cell(x, y)?;
        if map_cell.flags.contains(CellFlags::OCCUPIED_BY_RESOURCE) {
            assert!(
                !world.creep().field().has_creep(x, y),
                "node cell ({x}, {y})"
            );
        }
        if x < 22 {
            assert!(
                !world.creep().field().has_creep(x, y),
                "low ground ({x}, {y})"
            );
        }
    }
    assert!(count(&world) > 0);
    Ok(())
}

/// CR-6: a start loadout's town hall that is a creep source has its full start creep at tick 0.
#[test]
fn a_start_town_hall_has_its_full_creep_at_tick_zero() -> TestResult {
    let doc = MapFile::from_ron_str(MAP)?.decode()?;
    let loadouts = sim_fixtures::shipped_loadouts();
    let loadout = loadouts.editor_default()?;
    let mut catalogs = sim_fixtures::shipped_catalogs();
    let hall = catalogs
        .units
        .id_by_slug(&loadout.town_hall)
        .ok_or("the loadout's town hall is not in the catalog")?;
    let rule = catalogs
        .units
        .creep_rules()
        .sources()
        .iter()
        .find(|rule| rule.build.is_some())
        .cloned()
        .ok_or("no creep rule with a build mask")?;
    catalogs.units.get_mut(hall)?.capabilities.creep_source = Some(rule.name.clone());
    let players: Vec<PlayerSetup> = (0..2)
        .map(|slot| PlayerSetup {
            player_slot: slot,
            loadout_slug: loadout.slug.clone(),
        })
        .collect();
    let world = build_world_with_catalogs(
        &doc,
        &loadouts,
        &players,
        9,
        catalogs.units,
        catalogs.upgrades,
    )?;
    assert_eq!(world.current_tick, 0);
    assert_eq!(world.diagnostics(), []);
    let sources = world.creep().sources();
    assert_eq!(sources.len(), 2);
    for source in sources {
        assert_eq!(source.phase(), CreepPhase::Grown);
        assert_eq!(source.cursor() as usize, source.order().len());
        // Every start cell growth would reach has creep: the whole order.
        assert!(source
            .order()
            .iter()
            .all(|&cell| world.creep().field().has_creep_index(cell)));
        assert!(source.order().len() > rule.birth.len());
    }
    Ok(())
}

/// CR-12: creep is hashed and deterministic: two identical growing worlds agree at every tick,
/// and the same world without the source differs once the creep differs.
#[test]
fn creep_is_hashed_and_deterministic() -> TestResult {
    let build = |named: bool| -> Result<SimWorld, Box<dyn Error>> {
        let (mut world, _) = world_with_structures(&[(18, 30), (28, 30)])?;
        if named {
            let (structure, _) = odd_structure(&world)?;
            let rule = rule_with_build(&world)?;
            name_source(&mut world, structure, &rule)?;
        }
        Ok(world)
    };
    let (mut one, mut two, mut bare) = (build(true)?, build(true)?, build(false)?);
    assert_eq!(one.last_checksum(), bare.last_checksum());
    for _ in 0..300 {
        step(&mut one);
        step(&mut two);
        step(&mut bare);
        assert_eq!(one.last_checksum(), two.last_checksum());
        assert_ne!(one.last_checksum(), bare.last_checksum());
    }
    assert_eq!(count(&bare), 0);
    assert_eq!(bare.creep().sources().len(), 0);
    Ok(())
}
