//! CR-10 of plan `2026-12-02-creep` (WP5): damage to structures standing off creep, through the
//! public tick API.
//!
//! # Responsibility
//! Proves D-9: a structure whose row carries `off_creep_damage` (5.0.14's
//! `ZergBuildingNotOnCreep`) loses the amount once per period while its cell has no creep, with
//! no attacker (no kill credit, no retaliation, no attack reveal), and never while its cell has
//! creep; a row without it (the Hatchery analogue) never does. The shipped rows carry the game's values.
//!
//! # How it fits
//! Creep is latent on `main`, so each world names the first creep rule with a build mask on the
//! town hall analogue that accepts creep, chosen by its data, and spawns it complete: its start
//! creep is grown at tick 0 (plan AB-9). Killing it lets the creep recede (D-5). The period is
//! counted on the world's clock (plan AB-17), so the expected hit ticks are those where
//! `⌊t / p⌋` steps up. Rows are chosen by their data, never named (charter §3.3).
//!
//! # Invariants
//! - Behaviour is reached through `step`; setup may spawn, edit the catalog or kill an entity,
//!   never while a test measures.
//! - Every step must leave no diagnostic.

use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttributeFlags, EntityId, PlacementFlag, PlayerId, ShapeKind, SimScalar, Tick, TickBundle,
    UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;
/// The minimum corner of the creep source's 5×5 footprint; its anchor cell is (28, 28).
const SOURCE_SITE: (u32, u32) = (26, 26);
/// A 3×3 site inside the source's start creep, clear of the source.
const ON_CREEP: (u32, u32) = (20, 27);
/// A site far outside every creep mask.
const OFF_CREEP: (u32, u32) = (52, 52);

fn step(world: &mut SimWorld) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    };
    world.step(&bundle);
    assert_eq!(world.diagnostics(), []);
}

/// The town hall analogue that accepts creep.
fn creep_hall(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.placement_excludes.has(PlacementFlag::NearResources)
                && !arch.placement_excludes.has(PlacementFlag::Creep)
        })
        .ok_or("no town hall analogue accepts creep")?
        .unit_type_id)
}

/// The first row that takes off-creep damage.
fn damaged_row(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.off_creep_damage.is_some())
        .ok_or("no row takes off-creep damage")?
        .unit_type_id)
}

/// A flat `SIDE`-cell world with the shipped catalogs and the creep hall analogue named as a
/// source and standing complete at [`SOURCE_SITE`] with its start creep. Returns the source.
fn creeped_world() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 29)?;
    let hall = creep_hall(&world)?;
    let rule = world
        .catalog
        .creep_rules()
        .sources()
        .iter()
        .find(|rule| rule.build.is_some())
        .ok_or("no creep rule with a build mask")?
        .name
        .clone();
    world.catalog.get_mut(hall)?.capabilities.creep_source = Some(rule);
    let source = world.spawn_structure(hall, ME, SOURCE_SITE.0, SOURCE_SITE.1)?;
    Ok((world, source))
}

/// Whether tick `tick` ends a period of `period` ticks counted from tick 0.
fn ends_period(tick: u32, period: SimScalar) -> bool {
    let raw = i128::from(period.raw());
    let whole = |t: u32| (i128::from(t) << 32) / raw;
    tick > 0 && whole(tick) > whole(tick - 1)
}

/// Steps `world` `ticks` times and returns the ticks on which `id` was struck (its
/// `ticks_since_last_damage` reset), named by the world's `current_tick` after the step (the
/// tick the phase ran on), with its life after each.
fn struck_ticks(
    world: &mut SimWorld,
    id: EntityId,
    ticks: u32,
) -> Result<Vec<(u32, SimScalar)>, Box<dyn Error>> {
    let mut struck = Vec::new();
    for _ in 0..ticks {
        step(world);
        let tick = world.current_tick;
        let entity = world.entities.get(&id).ok_or("the structure is gone")?;
        if entity.ticks_since_last_damage == 0 {
            struck.push((tick, entity.hp));
        }
    }
    Ok(struck)
}

/// The shipped rows are S8's: 13 authored structures of the faction that builds on creep, the
/// ones that require creep, each losing 1 life every 0.3332 Normal s = 5.95 ticks; no mobile unit
/// and no town hall or gas building carries it. A derived faction's rows are their sources'
/// (`coven_catalog_tests.rs`), so only authored rows are counted.
#[test]
fn the_shipped_rows_are_the_game_values() -> TestResult {
    let (world, _) = creeped_world()?;
    let factions = world.catalog.factions();
    let rows: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|arch| !factions.is_derived(arch.faction))
        .filter(|arch| arch.capabilities.off_creep_damage.is_some())
        .collect();
    assert_eq!(rows.len(), 13);
    for arch in rows {
        let spec = arch.capabilities.off_creep_damage.ok_or("no spec")?;
        assert_eq!(spec.amount, SimScalar::ONE, "{}", arch.slug);
        assert_eq!(
            spec.period_ticks,
            SimScalar::from_num(5.95),
            "{}",
            arch.slug
        );
        assert!(
            arch.attributes.contains(AttributeFlags::STRUCTURE),
            "{}",
            arch.slug
        );
        assert!(
            arch.placement_requires.has(PlacementFlag::Creep),
            "{}",
            arch.slug
        );
    }
    Ok(())
}

/// D-9: a structure that takes off-creep damage, standing on creep, is never struck; once its
/// creep has receded after the source died, it is struck on exactly the ticks that end a period,
/// losing the amount each time (less what it regenerates between hits).
#[test]
fn a_structure_loses_life_once_its_creep_recedes() -> TestResult {
    let (mut world, source) = creeped_world()?;
    let row = damaged_row(&world)?;
    let spec = world
        .catalog
        .get(row)?
        .capabilities
        .off_creep_damage
        .ok_or("no spec")?;
    let regen = world.catalog.get(row)?.hp_regen_per_tick;
    let id = world.spawn_structure(row, ME, ON_CREEP.0, ON_CREEP.1)?;
    let position = world.entities.get(&id).ok_or("no structure")?.position;
    assert!(world.creep().field().has_creep_at(position));
    assert_eq!(struck_ticks(&mut world, id, 300)?, []);
    world.entities.get_mut(&source).ok_or("no source")?.hp = SimScalar::ZERO;
    let mut bare_since = None;
    for _ in 0..20_000 {
        step(&mut world);
        if !world.creep().field().has_creep_at(position) {
            bare_since = Some(world.current_tick);
            break;
        }
    }
    let bare_since = bare_since.ok_or("the creep under the structure never receded")?;
    let before = world.entities.get(&id).ok_or("no structure")?.hp;
    let measured = 600;
    let struck = struck_ticks(&mut world, id, measured)?;
    let expected: Vec<u32> = (bare_since + 1..=bare_since + measured)
        .filter(|&tick| ends_period(tick, spec.period_ticks))
        .collect();
    let ticks: Vec<u32> = struck.iter().map(|&(tick, _)| tick).collect();
    assert_eq!(ticks, expected);
    assert!(
        ticks.len() >= 100,
        "{} hits in {measured} ticks",
        ticks.len()
    );
    let mut last = before;
    let mut last_tick = bare_since;
    for &(tick, hp) in &struck {
        let healed = regen.saturating_mul(SimScalar::from_num(tick - last_tick));
        assert!(hp <= last + healed - spec.amount + regen, "tick {tick}");
        assert!(hp >= last - spec.amount, "tick {tick}");
        last = hp;
        last_tick = tick;
    }
    let after = world.entities.get(&id).ok_or("no structure")?;
    assert!(after.hp < before);
    Ok(())
}

/// D-9: the town hall analogue, which carries no off-creep damage, never loses life off creep;
/// a structure that does carry it is struck off creep from the first period.
#[test]
fn only_the_rows_that_carry_it_are_struck() -> TestResult {
    let (mut world, _) = creeped_world()?;
    let hall = creep_hall(&world)?;
    let row = damaged_row(&world)?;
    let bare_hall = world.spawn_structure(hall, ME, OFF_CREEP.0, OFF_CREEP.1)?;
    let bare_row = world.spawn_structure(row, ME, OFF_CREEP.0 - 6, OFF_CREEP.1)?;
    let hall_hp = world.entities.get(&bare_hall).ok_or("no hall")?.hp;
    assert_eq!(struck_ticks(&mut world, bare_hall, 300)?, []);
    assert_eq!(world.entities.get(&bare_hall).ok_or("no hall")?.hp, hall_hp);
    let mut probe = creeped_world()?.0;
    let id = probe.spawn_structure(row, ME, OFF_CREEP.0, OFF_CREEP.1)?;
    assert_ne!(struck_ticks(&mut probe, id, 10)?.len(), 0);
    assert!(world.entities.contains_key(&bare_row));
    Ok(())
}
