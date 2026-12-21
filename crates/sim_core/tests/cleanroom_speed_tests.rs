//! The clean-room pipeline reads the effective speed (plan `2026-12-20-cleanroom-movement`
//! Amendment 17, B-415).
//!
//! # Responsibility
//! Pins that a speed upgrade (`ModifyUnitStat`'s speed delta), a buff (`ActiveBuff`'s speed
//! multiplier), creep (`creep_speed_multiplier`) and a slow (a status's `move_speed_factor`)
//! each change a walker's top speed under `MovementPipeline::Cleanroom` exactly as they change
//! it under the shipped `Horizon` pipeline: both read `SimWorld::effective_move_speed`. A
//! walker's top speed is the displacement of one tick of a long straight move once two
//! successive ticks agree.
//!
//! # How it fits
//! The world is `creep_speed_tests.rs`'s: a flat map with the town hall analogue that accepts
//! creep standing complete as a creep source, so the creep lane south of it has creep and the
//! bare lane far from it has none. Rows, the upgrade and the slow are chosen from the loaded
//! catalogs by their data, never named (charter §3.3).
//!
//! # Invariants
//! - Orders go through `PlayerCommand` only; setup researches, applies a buff or runs an
//!   effect, as a hit or a finished research would, ten ticks before the measured ticks.
//! - Every step leaves no diagnostic.

use sim_core::catalog::{ContactRules, MovementPipeline, UnitArchetype};
use sim_core::entity::ActiveBuff;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilitySource, EffectContext, EffectTarget, EntityId, MoverType, PlacementFlag, PlayerCommand,
    PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
    UpgradeEffect,
};
use std::error::Error;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;
/// The minimum corner of the creep source's 5×5 footprint.
const SOURCE_SITE: (u32, u32) = (26, 26);
/// A straight lane through the source's start creep, south of the source.
const CREEP_LANE: (u32, u32) = (16, 23);
/// The same lane far from any creep.
const BARE_LANE: (u32, u32) = (16, 56);
/// Ticks of the move before the measured ticks; the modifier is applied ten ticks before.
const WARM_UP: u32 = 40;
/// Ticks between applying the modifier and the measured ticks: enough for any deceleration or
/// acceleration to settle, shorter than the shortest slow.
const SETTLE: u32 = 10;

/// What changes the walker's speed.
#[derive(Debug, Clone)]
enum Modifier {
    /// Nothing.
    None,
    /// The owner researches the upgrade of this slug.
    Research(String),
    /// A buff with this speed multiplier.
    Buff(SimScalar),
    /// The effect of this slug runs on the walker, as a weapon hit would run it.
    Effect(String),
}

fn centre(cell: (u32, u32)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::HALF,
    )
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    };
    world.step(&bundle);
    assert_eq!(world.diagnostics(), []);
}

/// The flat world with the creep source standing, under `pipeline`.
fn creeped_world(pipeline: MovementPipeline) -> TestResult<SimWorld> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 0x00C1_EA17)?;
    let rules = world.catalog.movement_rules();
    world
        .catalog
        .set_movement_rules(rules.with_contact(ContactRules {
            pipeline,
            ..rules.contact()
        })?);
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

/// Applies `modifier` to `id`.
fn apply(world: &mut SimWorld, id: EntityId, modifier: &Modifier) -> TestResult {
    match modifier {
        Modifier::None => {}
        Modifier::Research(slug) => world.research_upgrade(ME, slug)?,
        Modifier::Buff(multiplier) => world
            .entities
            .get_mut(&id)
            .ok_or("the walker is gone")?
            .active_buffs
            .push(ActiveBuff {
                buff_id: 1,
                remaining_ticks: 1_000,
                speed_multiplier: *multiplier,
                attack_rate_multiplier: SimScalar::ONE,
            }),
        Modifier::Effect(slug) => {
            let effect = world
                .catalog
                .spells()
                .effect_id(slug)
                .ok_or("the effect is not in the catalog")?;
            let position = world
                .entities
                .get(&id)
                .ok_or("the walker is gone")?
                .position;
            world.run_effect(
                effect,
                EffectContext {
                    owner: PlayerId(1),
                    caster: None,
                    ability: AbilitySource::default(),
                    origin: position,
                    source_point: position,
                    target: EffectTarget::Unit(id),
                    cast_point: None,
                },
            );
        }
    }
    Ok(())
}

/// The top speed of a fresh `kind` walking east along `lane` under `pipeline` with `modifier`
/// applied [`SETTLE`] ticks before the measured ticks, world units per tick; and whether it
/// stood on creep at both ends of the measured ticks.
fn top_speed(
    pipeline: MovementPipeline,
    kind: UnitTypeId,
    lane: (u32, u32),
    modifier: &Modifier,
) -> TestResult<(SimScalar, bool)> {
    let mut world = creeped_world(pipeline)?;
    let id = world.spawn_unit(kind, ME, centre(lane))?;
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: ME,
            entities: vec![id],
            order: UnitOrder::Move {
                target: centre((lane.0 + 44, lane.1)),
            },
            queue: false,
        }],
    );
    for tick in 1..WARM_UP {
        if tick == WARM_UP - SETTLE {
            apply(&mut world, id, modifier)?;
        }
        step(&mut world, Vec::new());
    }
    let position = |world: &SimWorld| -> TestResult<SimVec2> {
        Ok(world
            .entities
            .get(&id)
            .ok_or("the walker is gone")?
            .position)
    };
    let creep = |world: &SimWorld| -> TestResult<bool> {
        Ok(world.creep().field().has_creep_at(position(world)?))
    };
    let start = position(&world)?;
    let on_before = creep(&world)?;
    step(&mut world, Vec::new());
    let middle = position(&world)?;
    step(&mut world, Vec::new());
    let end = position(&world)?;
    let (first, second) = ((middle - start).length(), (end - middle).length());
    assert!(
        close(first, second),
        "{pipeline:?} {kind:?} {modifier:?}: speed still changes, {first} then {second}"
    );
    Ok((second, on_before && creep(&world)?))
}

/// Whether `a` and `b` agree within the fixed-point rounding of a displacement's length.
fn close(a: SimScalar, b: SimScalar) -> bool {
    (a - b).abs() <= SimScalar::from_num(0.000_01)
}

/// Asserts that `modifier` (on `lane`, against the unmodified walker on `base_lane`) changes
/// `kind`'s top speed, and that it does so under `Cleanroom` exactly as under `Horizon`.
fn assert_same_change(
    kind: UnitTypeId,
    base_lane: (u32, u32),
    lane: (u32, u32),
    modifier: &Modifier,
) -> TestResult {
    let mut speeds = Vec::new();
    for pipeline in [MovementPipeline::Horizon, MovementPipeline::Cleanroom] {
        let (base, _) = top_speed(pipeline, kind, base_lane, &Modifier::None)?;
        let (modified, _) = top_speed(pipeline, kind, lane, modifier)?;
        assert!(
            !close(base, modified),
            "{pipeline:?} {kind:?}: {modifier:?} leaves the top speed at {base}"
        );
        speeds.push((pipeline, base, modified));
    }
    let (_, horizon_base, horizon_modified) = speeds[0];
    let (_, clean_base, clean_modified) = speeds[1];
    assert!(
        close(clean_base, horizon_base) && close(clean_modified, horizon_modified),
        "{kind:?} {modifier:?}: Horizon {horizon_base} -> {horizon_modified}, \
         Cleanroom {clean_base} -> {clean_modified}"
    );
    Ok(())
}

/// Whether `arch` is a ground walker of its default stance at a usable speed.
fn walks(arch: &UnitArchetype) -> bool {
    arch.default_locomotion.mover_type == MoverType::Ground
        && arch.default_locomotion.max_speed >= SimScalar::from_num(0.1)
        && matches!(arch.shape, ShapeKind::UnitSphere)
}

/// A finished speed research changes the researched walker's speed under `Cleanroom` as under
/// `Horizon` (the upgrade with a positive `ModifyUnitStat` speed delta on a walker that comes
/// first in the upgrade catalog).
#[test]
fn a_speed_research_acts_as_in_the_shipped_pipeline() -> TestResult {
    let world = creeped_world(MovementPipeline::Horizon)?;
    let (slug, kind) = world
        .upgrade_catalog
        .upgrades()
        .find_map(|upgrade| {
            upgrade.effects.iter().find_map(|effect| match effect {
                UpgradeEffect::ModifyUnitStat {
                    target_slug,
                    move_speed_delta,
                    ..
                } if *move_speed_delta > SimScalar::ZERO => world
                    .catalog
                    .get_by_slug(target_slug)
                    .filter(|arch| walks(arch))
                    .map(|arch| (upgrade.slug.clone(), arch.unit_type_id)),
                _ => None,
            })
        })
        .ok_or("no speed research for a walker")?;
    assert_same_change(kind, BARE_LANE, BARE_LANE, &Modifier::Research(slug))
}

/// A speed buff changes a walker's speed under `Cleanroom` as under `Horizon`.
#[test]
fn a_speed_buff_acts_as_in_the_shipped_pipeline() -> TestResult {
    let world = creeped_world(MovementPipeline::Horizon)?;
    let kind = world
        .catalog
        .archetypes()
        .filter(|arch| walks(arch))
        .map(|arch| arch.unit_type_id)
        .min()
        .ok_or("no walker")?;
    let buff = Modifier::Buff(SimScalar::from_num(1.5));
    assert_same_change(kind, BARE_LANE, BARE_LANE, &buff)
}

/// Creep speeds up a walker whose row sets a creep multiplier under `Cleanroom` as under
/// `Horizon`.
#[test]
fn creep_acts_as_in_the_shipped_pipeline() -> TestResult {
    let world = creeped_world(MovementPipeline::Horizon)?;
    let factions = world.catalog.factions();
    let kind = world
        .catalog
        .archetypes()
        .filter(|arch| walks(arch) && !factions.is_derived(arch.faction))
        .filter(|arch| arch.creep_speed_multiplier > SimScalar::ONE)
        .map(|arch| arch.unit_type_id)
        .min()
        .ok_or("no walker faster on creep")?;
    let (_, on_creep) = top_speed(
        MovementPipeline::Cleanroom,
        kind,
        CREEP_LANE,
        &Modifier::None,
    )?;
    assert!(on_creep, "the creep lane has no creep under the walker");
    assert_same_change(kind, BARE_LANE, CREEP_LANE, &Modifier::None)
}

/// A slowing status (applied by a weapon-hit effect of the upgrade catalog whose status has a
/// `move_speed_factor` below 1) slows a walker under `Cleanroom` as under `Horizon`.
#[test]
fn a_slow_acts_as_in_the_shipped_pipeline() -> TestResult {
    let world = creeped_world(MovementPipeline::Horizon)?;
    let spells = world.catalog.spells();
    let slug = world
        .upgrade_catalog
        .upgrades()
        .flat_map(|upgrade| upgrade.effects.iter())
        .find_map(|effect| match effect {
            UpgradeEffect::WeaponHitEffect { effect, .. } => spells
                .status_id(effect)
                .and_then(|id| spells.status(id))
                .filter(|status| status.spec.move_speed_factor < SimScalar::ONE)
                .map(|_| effect.clone()),
            _ => None,
        })
        .ok_or("no slowing weapon-hit effect")?;
    let slow = Modifier::Effect(slug);
    // The first walker by identity the slow acts on (a slow may skip some bodies by their
    // attributes).
    let mut candidates: Vec<UnitTypeId> = world
        .catalog
        .archetypes()
        .filter(|arch| walks(arch))
        .map(|arch| arch.unit_type_id)
        .collect();
    candidates.sort_unstable();
    for kind in candidates {
        let mut probe = creeped_world(MovementPipeline::Horizon)?;
        let id = probe.spawn_unit(kind, ME, centre(BARE_LANE))?;
        apply(&mut probe, id, &slow)?;
        let slowed = probe
            .entities
            .get(&id)
            .is_some_and(|e| e.status_modifiers().move_speed_factor < SimScalar::ONE);
        if slowed {
            return assert_same_change(kind, BARE_LANE, BARE_LANE, &slow);
        }
    }
    Err("the slow acts on no walker".into())
}
