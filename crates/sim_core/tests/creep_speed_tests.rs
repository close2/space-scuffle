//! CR-9 of plan `2026-12-02-creep` (WP4): the creep speed factor through the public tick API.
//!
//! # Responsibility
//! Proves D-7: a ground unit whose row sets `creep_speed_multiplier` moves that much faster while
//! the cell under it has creep, whoever owns the unit (creep has no owner); an air unit and a
//! ground unit without a multiplier move as they do off creep; and the factor multiplies with
//! Overclock's. The shipped rows carry 5.0.14's `SpeedMultiplierCreep` values.
//!
//! # How it fits
//! Creep is latent on `main`, so each world names the first creep rule with a build mask on the
//! town hall analogue that accepts creep, chosen by its data, and spawns it complete: its start
//! creep is grown at tick 0 (plan AB-9). Speeds are measured as the displacement of one tick of
//! a straight move at top speed, under the shipped movement pipeline (Horizon, D-8). Rows are
//! chosen by their data, never named (charter §3.3).
//!
//! # Invariants
//! - Behaviour is reached through `step` and `PlayerCommand`; setup may spawn, edit the catalog
//!   or apply a buff, never while a test measures.
//! - Every step must leave no diagnostic.

use sim_core::catalog::UnitArchetype;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FactionId, MoverType, OverclockSpec, PlacementFlag, PlayerCommand, PlayerId,
    ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The minimum corner of the creep source's 5×5 footprint; its anchor cell is (28, 28).
const SOURCE_SITE: (u32, u32) = (26, 26);
/// A straight lane through the source's start creep, south of the source.
const CREEP_LANE: (u32, u32) = (16, 23);
/// The same lane far from any creep.
const BARE_LANE: (u32, u32) = (16, 56);
/// Ticks of the move before the measured tick: enough to reach top speed, too few to leave
/// the creep.
const WARM_UP: u32 = 40;

fn centre(cell: (u32, u32)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::HALF,
    )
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

/// The faction whose structure rows require creep.
fn creep_faction(world: &SimWorld) -> Result<FactionId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| arch.placement_requires.has(PlacementFlag::Creep))
        .ok_or("no row requires creep")?
        .faction)
}

/// A flat `SIDE`-cell world with the shipped catalogs and the town hall analogue that accepts
/// creep named as a source and standing complete at [`SOURCE_SITE`] with its start creep.
fn creeped_world() -> Result<SimWorld, Box<dyn Error>> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 23)?;
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.placement_excludes.has(PlacementFlag::NearResources)
                && !arch.placement_excludes.has(PlacementFlag::Creep)
        })
        .ok_or("no town hall analogue accepts creep")?
        .unit_type_id;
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
    world.spawn_structure(hall, ME, SOURCE_SITE.0, SOURCE_SITE.1)?;
    Ok(world)
}

/// How far a fresh `kind` of `owner` moves in one tick at top speed along the lane starting
/// at `lane`, after `prepare` has run on it (two measured ticks must agree, so the unit no
/// longer accelerates); also whether it stood on creep at both ends of the measured ticks.
fn lane_speed(
    kind: UnitTypeId,
    owner: PlayerId,
    lane: (u32, u32),
    prepare: impl Fn(&mut SimWorld, EntityId) -> TestResult,
) -> Result<(SimScalar, bool), Box<dyn Error>> {
    let mut world = creeped_world()?;
    let id = world.spawn_unit(kind, owner, centre(lane))?;
    prepare(&mut world, id)?;
    step_with(
        &mut world,
        vec![PlayerCommand {
            player_id: owner,
            entities: vec![id],
            order: UnitOrder::Move {
                target: centre((lane.0 + 40, lane.1)),
            },
            queue: false,
        }],
    );
    for _ in 0..WARM_UP {
        step_with(&mut world, Vec::new());
    }
    let creep = |world: &SimWorld| -> Result<bool, Box<dyn Error>> {
        let position = world.entities.get(&id).ok_or("the unit is gone")?.position;
        Ok(world.creep().field().has_creep_at(position))
    };
    let position = |world: &SimWorld| -> Result<SimVec2, Box<dyn Error>> {
        Ok(world.entities.get(&id).ok_or("the unit is gone")?.position)
    };
    let start = position(&world)?;
    let on_before = creep(&world)?;
    step_with(&mut world, Vec::new());
    let middle = position(&world)?;
    step_with(&mut world, Vec::new());
    let end = position(&world)?;
    let on_after = creep(&world)?;
    let (first, second) = ((middle - start).length(), (end - middle).length());
    assert!(
        close(first, second),
        "{kind:?} still accelerates: {first} then {second}"
    );
    Ok((second, on_before && on_after))
}

/// A preparation that leaves the unit as spawned.
fn no_preparation() -> impl Fn(&mut SimWorld, EntityId) -> TestResult + Copy {
    |_, _| Ok(())
}

/// Whether `a` and `b` agree within the fixed-point rounding of the speed product and the
/// displacement's length.
fn close(a: SimScalar, b: SimScalar) -> bool {
    (a - b).abs() <= SimScalar::from_num(0.000_01)
}

/// Asserts that `kind` of `owner` moves `factor` times as fast on creep as off it.
fn assert_factor(
    kind: UnitTypeId,
    owner: PlayerId,
    factor: SimScalar,
    prepare: impl Fn(&mut SimWorld, EntityId) -> TestResult + Copy,
) -> TestResult {
    let (bare, bare_on_creep) = lane_speed(kind, owner, BARE_LANE, prepare)?;
    let (creeped, on_creep) = lane_speed(kind, owner, CREEP_LANE, prepare)?;
    assert!(!bare_on_creep, "{kind:?}: the bare lane has creep");
    assert!(on_creep, "{kind:?}: the creep lane has none under the unit");
    assert!(bare > SimScalar::ZERO, "{kind:?} did not move");
    let expected = bare.saturating_mul(factor);
    assert!(
        close(creeped, expected),
        "{kind:?} of {owner:?}: {creeped} on creep, {bare} off it, factor {factor}"
    );
    Ok(())
}

/// The authored mobile rows that set a creep speed multiplier (a derived faction's rows are
/// their sources', `coven_catalog_tests.rs`).
fn fast_on_creep(world: &SimWorld) -> Vec<&UnitArchetype> {
    let factions = world.catalog.factions();
    world
        .catalog
        .archetypes()
        .filter(|arch| !factions.is_derived(arch.faction))
        .filter(|arch| arch.creep_speed_multiplier != SimScalar::ONE)
        .collect()
}

/// The shipped multipliers are 5.0.14's `SpeedMultiplierCreep` (plan §2.1 S9, D-7): nine
/// ground rows of the faction that builds on creep, eight at 1.3 and the Queen analogue at
/// 2.6665; every other row moves at 1.
#[test]
fn the_shipped_multipliers_are_the_game_values() -> TestResult {
    let world = creeped_world()?;
    let faction = creep_faction(&world)?;
    let rows = fast_on_creep(&world);
    assert_eq!(rows.len(), 9);
    let mut values: Vec<SimScalar> = rows
        .iter()
        .map(|arch| arch.creep_speed_multiplier)
        .collect();
    values.sort_unstable();
    let low = SimScalar::from_num(1.3);
    let queen = SimScalar::from_num(2.6665);
    assert_eq!(values, [vec![low; 8], vec![queen]].concat());
    for arch in rows {
        assert_eq!(
            arch.default_locomotion.mover_type,
            MoverType::Ground,
            "{}",
            arch.slug
        );
        assert_eq!(arch.faction, faction, "{}", arch.slug);
        assert!(matches!(arch.shape, ShapeKind::UnitSphere), "{}", arch.slug);
    }
    Ok(())
}

/// D-7: every row with a multiplier moves that much faster on creep, for the source's owner
/// and for an enemy alike (creep has no owner).
#[test]
fn ground_units_are_faster_on_anyones_creep() -> TestResult {
    let world = creeped_world()?;
    let rows: Vec<(UnitTypeId, SimScalar)> = fast_on_creep(&world)
        .iter()
        .map(|arch| (arch.unit_type_id, arch.creep_speed_multiplier))
        .collect();
    assert_ne!(rows.len(), 0);
    for (index, &(kind, factor)) in rows.iter().enumerate() {
        assert_factor(kind, ENEMY, factor, no_preparation())?;
        if index == 0 {
            assert_factor(kind, ME, factor, no_preparation())?;
        }
    }
    Ok(())
}

/// D-7: a ground unit of the creep faction without a multiplier (the Drone analogue among
/// them) is unchanged on creep, and so is an air unit even with a multiplier edited onto its
/// row: the factor applies to ground bodies only.
#[test]
fn air_units_and_rows_without_a_multiplier_are_unchanged() -> TestResult {
    let world = creeped_world()?;
    let faction = creep_faction(&world)?;
    let plain_ground = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.faction == faction
                && arch.default_locomotion.mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.creep_speed_multiplier == SimScalar::ONE
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .ok_or("no plain ground unit of the creep faction")?
        .unit_type_id;
    assert_factor(plain_ground, ME, SimScalar::ONE, no_preparation())?;
    let air = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Air
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .ok_or("no air unit")?
        .unit_type_id;
    let faster_air = |world: &mut SimWorld, _: EntityId| -> TestResult {
        world.catalog.get_mut(air)?.creep_speed_multiplier = SimScalar::from_num(1.3);
        Ok(())
    };
    assert_factor(air, ME, SimScalar::ONE, faster_air)?;
    Ok(())
}

/// D-7: Overclock's factor and the creep factor multiply. A ground row given a creep
/// multiplier and overclocked moves the product faster than the plain row, and the creep
/// factor faster than the overclocked row off creep.
#[test]
fn overclock_and_creep_multiply() -> TestResult {
    let world = creeped_world()?;
    let kind = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .ok_or("no ground unit")?
        .unit_type_id;
    let creep = SimScalar::from_num(1.3);
    let stim = SimScalar::from_num(1.5);
    let overclocked = move |world: &mut SimWorld, id: EntityId| -> TestResult {
        world.catalog.get_mut(kind)?.creep_speed_multiplier = creep;
        let entity = world.entities.get_mut(&id).ok_or("no unit")?;
        let applied = entity.apply_overclock(OverclockSpec {
            hp_cost: SimScalar::ZERO,
            duration_ticks: 200,
            speed_multiplier: stim,
            attack_rate_multiplier: SimScalar::ONE,
        })?;
        assert!(applied);
        Ok(())
    };
    let creep_only = move |world: &mut SimWorld, _: EntityId| -> TestResult {
        world.catalog.get_mut(kind)?.creep_speed_multiplier = creep;
        Ok(())
    };
    assert_factor(kind, ME, creep, overclocked)?;
    let (plain, _) = lane_speed(kind, ME, CREEP_LANE, creep_only)?;
    let (both, _) = lane_speed(kind, ME, CREEP_LANE, overclocked)?;
    assert!(
        close(both, plain.saturating_mul(stim)),
        "{both} against {plain}"
    );
    Ok(())
}
