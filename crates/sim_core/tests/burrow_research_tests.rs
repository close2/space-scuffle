//! # Integration Test: the Burrow research and the shipped burrow rows (plan `2026-12-08-zerg-burrow` WP3)
//!
//! `StarCraft` II 5.0.14 gates every Zerg burrow but the Lurker's behind the Burrow research
//! (`UseBurrow`, plan §2.1 S1 to S3), times each burrow and unburrow by its morph's sections and
//! a random extra (§2.3), and lets two burrowed types move: the Roach once Tunneling Claws is
//! researched (faster again with Glial Reconstitution) and the Infestor at once (S6 to S9). WP3
//! authors that as data (`units.ron`, `upgrades.ron`, `structures.ron`); these tests prove the
//! shipped rows through the runtime catalog the game loads:
//!
//! - P-14: each burrow row's channel lasts its authored ticks plus a draw in `[0, max]` in each
//!   direction; the Lurker analogue's burrow is never locked. (The lock before the research and
//!   the admission after it, view and order, are `research_unlocks_tests.rs`' P-13, which runs
//!   over every shipped `UnlockAbility`, these nine included.)
//! - P-15: the burrowed Roach analogue regenerates 0.28 per tick and 0.01531 unburrowed;
//!   Tunneling Claws does not change it.
//! - P-16: the burrowed Roach analogue cannot move without Tunneling Claws; with it, it moves at
//!   0.078747 per tick, 0.125787 with Glial Reconstitution too, × 1.3 on creep; its class is
//!   the built-in burrowed one, then the authored `RoachBurrow` analogue.
//! - P-17: the burrowed Infestor analogue moves at 0.112 per tick with only Burrow researched
//!   and cannot cast Fungal Growth.
//! - P-21: P-16's world ends on one checksum under movement order rotations 0, 1 and 7.
//!
//! # How it fits
//! Rows are found by property, never by slug: the burrowing rows are the targets of the research
//! that unlocks an ability named as a `ToggleMode` switch into a burrowed mode; the Roach analogue
//! is the row whose burrowed stance authors a locomotion at speed 0, the Infestor analogue the row
//! whose burrowed stance moves at once; Tunneling Claws is the stance motion research that sets a
//! class, Glial Reconstitution the one that does not. Speeds are world units per tick, life per
//! tick, durations simulation ticks.

#![allow(clippy::expect_used, clippy::too_many_lines)]

use sim_core::catalog::RuntimeCatalogs;
use sim_core::checksum::compute_simulation_checksum;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, CollisionClass, EntityId, FactionId, ModeDirection,
    PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
    UnitTypeId, UpgradeEffect,
};
use std::collections::BTreeSet;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const BLUE: PlayerId = PlayerId(0);

/// The shipped catalogs, loaded through the runtime path the binaries use.
fn catalogs() -> RuntimeCatalogs {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
    RuntimeCatalogs::load_from_directory(directory).expect("the shipped catalogs load")
}

/// A 64 × 64 flat world on the shipped catalogs, drawing its random extras from `seed`.
fn world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let catalogs = catalogs();
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    Ok(SimWorld::with_catalogs(
        map,
        seed,
        catalogs.units,
        catalogs.upgrades,
    )?)
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn f(value: SimScalar) -> f64 {
    f64::from(value.to_f32())
}

fn distance(a: SimVec2, b: SimVec2) -> f64 {
    f64::from((a - b).length().to_f32())
}

/// One shipped row that burrows: its archetype, the index of its burrow switch and the burrowed
/// mode's name.
struct Burrower {
    arch: UnitArchetype,
    ability: u8,
    mode: String,
}

/// The index and mode of `arch`'s `ToggleMode` switch into a burrowed mode, if it has one.
fn burrow_switch(arch: &UnitArchetype) -> Option<(u8, String)> {
    arch.abilities
        .iter()
        .zip(0_u8..)
        .find_map(|(ability, index)| match &ability.effect {
            AbilityEffectSpec::SwitchMode { mode_name }
                if ability.target_kind == AbilityTargetKind::ToggleMode
                    && arch.get_mode(mode_name).is_some_and(|mode| mode.burrowed) =>
            {
                Some((index, mode_name.clone()))
            }
            _ => None,
        })
}

/// The slug of the research that unlocks the burrow switches, and the rows it unlocks.
fn burrow_research(world: &SimWorld) -> Result<(String, Vec<Burrower>), Box<dyn Error>> {
    for upgrade in world.upgrade_catalog.upgrades() {
        let mut rows = Vec::new();
        for effect in &upgrade.effects {
            let UpgradeEffect::UnlockAbility {
                target_slug,
                ability_slug,
            } = effect
            else {
                continue;
            };
            let arch = world
                .catalog
                .get_by_slug(target_slug)
                .ok_or("an unlock names a shipped archetype")?;
            if let Some((ability, mode)) = burrow_switch(arch)
                .filter(|(index, _)| arch.abilities[usize::from(*index)].name == *ability_slug)
            {
                rows.push(Burrower {
                    arch: arch.clone(),
                    ability,
                    mode,
                });
            }
        }
        if !rows.is_empty() {
            return Ok((upgrade.slug.clone(), rows));
        }
    }
    Err("a research that unlocks the burrows".into())
}

/// The burrowing row whose burrowed stance authors a locomotion at `speed_zero` speed 0 (the
/// Roach analogue) or a positive one (the Infestor analogue).
fn mobile_burrower(rows: Vec<Burrower>, speed_zero: bool) -> Result<Burrower, Box<dyn Error>> {
    rows.into_iter()
        .find(|row| {
            row.arch
                .get_mode(&row.mode)
                .and_then(|mode| mode.locomotion.as_ref())
                .is_some_and(|motion| (motion.max_speed == SimScalar::ZERO) == speed_zero)
        })
        .ok_or_else(|| "a burrow row whose stance authors a locomotion".into())
}

/// The slug of the research with a stance motion effect on `target` that does (`sets_class`)
/// or does not set a collision class: Tunneling Claws and Glial Reconstitution.
fn mode_motion_research(
    world: &SimWorld,
    target: &str,
    sets_class: bool,
) -> Result<String, Box<dyn Error>> {
    world
        .upgrade_catalog
        .upgrades()
        .find(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(effect, UpgradeEffect::ModifyModeMotion { target_slug, collision_class, .. }
                    if target_slug == target && collision_class.is_some() == sets_class)
            })
        })
        .map(|upgrade| upgrade.slug.clone())
        .ok_or_else(|| format!("a stance motion research on {target}").into())
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) -> TestResult {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
    if world.diagnostics().is_empty() {
        Ok(())
    } else {
        Err(format!("tick {tick}: {:?}", world.diagnostics()).into())
    }
}

fn run(world: &mut SimWorld, ticks: u32) -> TestResult {
    for _ in 0..ticks {
        step(world, Vec::new())?;
    }
    Ok(())
}

fn command(unit: EntityId, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: BLUE,
        entities: vec![unit],
        order,
        queue: false,
    }
}

fn switch(unit: EntityId, ability: u8, direction: ModeDirection) -> PlayerCommand {
    command(
        unit,
        UnitOrder::SwitchMode {
            ability_index: ability,
            direction,
            target: None,
        },
    )
}

/// Orders `unit`'s switch `direction` and returns the ticks stepped until its stance is
/// `burrowed` (entering) or the default (leaving), counting the tick of the order; fails past
/// `limit` ticks.
fn channel(
    world: &mut SimWorld,
    unit: EntityId,
    row: &Burrower,
    direction: ModeDirection,
    limit: u32,
) -> Result<u32, Box<dyn Error>> {
    let entering = direction == ModeDirection::Enter;
    step(world, vec![switch(unit, row.ability, direction)])?;
    for ticks in 1..=limit {
        if world.entities[&unit].active_mode.is_some() == entering {
            return Ok(ticks);
        }
        step(world, Vec::new())?;
    }
    Err(format!("{}: no switch within {limit} ticks", row.arch.slug).into())
}

/// Burrows `unit` and steps until its stance applies.
fn burrow(world: &mut SimWorld, unit: EntityId, row: &Burrower) -> TestResult {
    channel(world, unit, row, ModeDirection::Enter, 200).map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// P-14: the channels, and the Lurker analogue's free burrow.
// ---------------------------------------------------------------------------------------------

/// Seeds of the channel draws.
const SEEDS: std::ops::RangeInclusive<u64> = 1..=12;

/// P-14: on each of the nine rows, the burrow lasts `cast_ticks` plus a whole draw in
/// `[0, round(cast_random_delay_max_ticks)]` and the unburrow `leave_cast_ticks` plus one in
/// `[0, round(leave_random_delay_max_ticks)]`; over the seeds the shortest channel is the
/// authored one (counting the order's tick, the stance applies on the channel's last tick) and
/// the draws vary.
#[test]
fn p14_each_burrow_channel_is_its_ticks_plus_a_draw_in_each_direction() -> TestResult {
    let (research, rows) = burrow_research(&world(1)?)?;
    assert_eq!(rows.len(), 9, "the nine burrowing rows of plan D-6");
    for row in &rows {
        let mode = row
            .arch
            .get_mode(&row.mode)
            .ok_or("the burrowed mode")?
            .clone();
        let mut lengths = [Vec::new(), Vec::new()];
        for seed in SEEDS {
            let mut world = world(seed)?;
            world.research_upgrade(BLUE, &research)?;
            let unit = world.spawn_unit(row.arch.unit_type_id, BLUE, at(32.0, 32.0))?;
            lengths[0].push(channel(&mut world, unit, row, ModeDirection::Enter, 200)?);
            lengths[1].push(channel(&mut world, unit, row, ModeDirection::Leave, 200)?);
        }
        for (drawn, base, max) in [
            (
                &lengths[0],
                mode.cast_ticks,
                mode.cast_random_delay_max_ticks,
            ),
            (
                &lengths[1],
                mode.leave_cast_ticks,
                mode.leave_random_delay_max_ticks,
            ),
        ] {
            let base = u32::from(base);
            let max = u32::try_from((max + SimScalar::HALF).raw() >> 32)?;
            let (low, high) = (
                drawn.iter().min().copied().unwrap_or(0),
                drawn.iter().max().copied().unwrap_or(0),
            );
            assert!(
                low >= base && high <= base + max,
                "{}: {drawn:?} within {base}..={}",
                row.arch.slug,
                base + max
            );
            assert!(low < high, "{}: the draws vary, {drawn:?}", row.arch.slug);
        }
    }
    Ok(())
}

/// P-14: the one mobile row per faction that burrows without being unlocked by any research (the
/// Lurker analogue, whose 5.0.14 morph has no `UseBurrow`, S3, and its Nocturne Coven twin,
/// derived from it) burrows with nothing researched.
#[test]
fn p14_the_lurker_analogue_burrow_is_never_locked() -> TestResult {
    let mut world = world(1)?;
    let free: Vec<(UnitArchetype, u8)> = world
        .catalog
        .archetypes()
        .filter(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
        .filter_map(|arch| {
            let (index, _) = burrow_switch(arch)?;
            let name = &arch.abilities[usize::from(index)].name;
            (!world.upgrade_catalog.unlocks_ability(&arch.slug, name))
                .then(|| (arch.clone(), index))
        })
        .collect();
    assert!(!free.is_empty(), "the Lurker analogue burrows freely");
    let factions: BTreeSet<FactionId> = free.iter().map(|(arch, _)| arch.faction).collect();
    assert_eq!(
        factions.len(),
        free.len(),
        "only the Lurker analogue (and its twin) burrows freely, one per faction"
    );
    for (offset, (arch, ability)) in (0_u8..).zip(&free) {
        // Each faction's row on its own spot, eight cells apart, so the burrows do not meet.
        let x = 32.0 + 8.0 * f64::from(offset);
        let unit = world.spawn_unit(arch.unit_type_id, BLUE, at(x, 32.0))?;
        assert_eq!(
            world.switch_order_admission(unit, *ability, ModeDirection::Enter, None, false),
            Ok(true),
            "{}",
            arch.slug
        );
        step(
            &mut world,
            vec![switch(unit, *ability, ModeDirection::Enter)],
        )?;
        run(&mut world, 60)?;
        assert!(
            world.entities[&unit].active_mode.is_some(),
            "{} burrowed",
            arch.slug
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-15: the burrowed Roach analogue's regeneration.
// ---------------------------------------------------------------------------------------------

/// Life regained per tick by `unit` over `ticks` ticks from 50 below its full life.
fn regeneration(world: &mut SimWorld, unit: EntityId, ticks: u32) -> Result<f64, Box<dyn Error>> {
    let entity = world.entities.get_mut(&unit).ok_or("the unit")?;
    entity.hp = entity.max_hp - SimScalar::from_num(50);
    let before = entity.hp;
    run(world, ticks)?;
    Ok(f(world.entities[&unit].hp - before) / f64::from(ticks))
}

/// P-15: 0.01531 per tick unburrowed, 0.28 burrowed (`RoachBurrowed` `LifeRegenRate` 5 per
/// Normal second, S12), still 0.28 with Tunneling Claws (its +0, S6).
#[test]
fn p15_the_burrowed_roach_analogue_regenerates_0_28_per_tick() -> TestResult {
    let mut world = world(1)?;
    let (research, rows) = burrow_research(&world)?;
    let roach = mobile_burrower(rows, true)?;
    let claws = mode_motion_research(&world, &roach.arch.slug, true)?;
    world.research_upgrade(BLUE, &research)?;
    let unit = world.spawn_unit(roach.arch.unit_type_id, BLUE, at(32.0, 32.0))?;
    let up = regeneration(&mut world, unit, 20)?;
    assert!((up - 0.01531).abs() < 1e-5, "unburrowed {up}");
    burrow(&mut world, unit, &roach)?;
    let down = regeneration(&mut world, unit, 20)?;
    assert!((down - 0.28).abs() < 1e-5, "burrowed {down}");
    world.research_upgrade(BLUE, &claws)?;
    let clawed = regeneration(&mut world, unit, 20)?;
    assert!(
        (clawed - 0.28).abs() < 1e-5,
        "with Tunneling Claws {clawed}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-16, P-17 and P-21: the stances that move.
// ---------------------------------------------------------------------------------------------

/// The distance `unit` covers on the first tick of a move to `goal`.
fn first_step(world: &mut SimWorld, unit: EntityId, goal: SimVec2) -> Result<f64, Box<dyn Error>> {
    let start = world.entities[&unit].position;
    step(world, vec![command(unit, UnitOrder::Move { target: goal })])?;
    Ok(distance(world.entities[&unit].position, start))
}

/// P-16: the burrowed Roach analogue at speed 0 does not move and is in the built-in burrowed
/// class; with Tunneling Claws it moves at 0.078747 per tick in the authored mover class
/// (`RoachBurrow`); with Glial Reconstitution too at 0.125787; on creep × 1.3.
#[test]
fn p16_the_burrowed_roach_analogue_moves_only_with_tunneling_claws() -> TestResult {
    let mut world = world(1)?;
    let (research, rows) = burrow_research(&world)?;
    let roach = mobile_burrower(rows, true)?;
    let claws = mode_motion_research(&world, &roach.arch.slug, true)?;
    let glial = mode_motion_research(&world, &roach.arch.slug, false)?;
    world.research_upgrade(BLUE, &research)?;
    let unit = world.spawn_unit(roach.arch.unit_type_id, BLUE, at(20.0, 20.0))?;
    burrow(&mut world, unit, &roach)?;
    assert_eq!(world.collision_class(unit), Some(CollisionClass::BURROWED));
    let arch = world.catalog.get(roach.arch.unit_type_id)?;
    assert!(
        world.stance_cannot_move(&world.entities[&unit], arch),
        "rule M"
    );
    let held = world.entities[&unit].position;
    step(
        &mut world,
        vec![command(
            unit,
            UnitOrder::Move {
                target: at(40.0, 20.0),
            },
        )],
    )?;
    run(&mut world, 10)?;
    assert_eq!(
        world.entities[&unit].position, held,
        "immobile without the claws"
    );

    world.research_upgrade(BLUE, &claws)?;
    let mover = world.catalog.collision_class_named("burrow_mover");
    assert!(mover.is_some(), "the authored RoachBurrow analogue");
    assert_eq!(world.collision_class(unit), mover);
    let clawed = first_step(&mut world, unit, at(40.0, 20.0))?;
    assert!(
        (clawed - 0.078_747).abs() < 1e-5,
        "with Tunneling Claws {clawed}"
    );
    run(&mut world, 5)?;
    world.research_upgrade(BLUE, &glial)?;
    let both = first_step(&mut world, unit, at(40.0, 40.0))?;
    assert!((both - 0.125_787).abs() < 1e-5, "with Glial too {both}");

    // On creep: the stance speed times the archetype's creep multiplier (1.3).
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.creep_source.is_some()
                && matches!(arch.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("a shipped creep source")?
        .unit_type_id;
    world.spawn_structure(hall, BLUE, 44, 44)?;
    let creep = world.creep();
    let point = (0..40)
        .map(|offset| (44.0 + 0.25 * f64::from(offset), 52.0))
        .find(|p| creep.field().has_creep_at(at(p.0, p.1)))
        .ok_or("creep near the source")?;
    let crept = world.spawn_unit(roach.arch.unit_type_id, BLUE, at(point.0, point.1))?;
    burrow(&mut world, crept, &roach)?;
    let on_creep = first_step(&mut world, crept, at(point.0, point.1 + 6.0))?;
    assert!(
        (on_creep - 0.125_787 * 1.3).abs() < 1e-5,
        "on creep {on_creep}"
    );
    Ok(())
}

/// P-17: with only Burrow researched the burrowed Infestor analogue moves at 0.112 per tick
/// (`InfestorBurrowed` `Speed` 2, S9) and casts only what its burrowed stance lists (no
/// `FungalGrowth`, S9; Neural Parasite, plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-4);
/// unburrowed, every cast is admitted once every research that unlocks one of its abilities is
/// done. A cast at a unit aims at a seen enemy of the same archetype, any other at a point.
#[test]
fn p17_the_burrowed_infestor_analogue_moves_at_once_and_casts_its_stance_list() -> TestResult {
    let mut world = world(1)?;
    let (research, rows) = burrow_research(&world)?;
    let infestor = mobile_burrower(rows, false)?;
    world.research_upgrade(BLUE, &research)?;
    let unlocks: Vec<String> = world
        .upgrade_catalog
        .upgrades()
        .filter(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(effect, UpgradeEffect::UnlockAbility { target_slug, .. }
                    if *target_slug == infestor.arch.slug)
            })
        })
        .map(|upgrade| upgrade.slug.clone())
        .filter(|slug| *slug != research)
        .collect();
    for slug in &unlocks {
        world.research_upgrade(BLUE, slug)?;
    }
    let unit = world.spawn_unit(infestor.arch.unit_type_id, BLUE, at(20.0, 20.0))?;
    let enemy = world.spawn_unit(infestor.arch.unit_type_id, PlayerId(1), at(24.0, 20.0))?;
    // One tick computes vision, which a cast on an enemy needs (control-spells D-7.7).
    step(&mut world, Vec::new())?;
    let energy = infestor.arch.max_energy;
    world.entities.get_mut(&unit).ok_or("the unit")?.energy = energy;
    let point = Some(at(24.0, 20.0));
    let casts: Vec<(u8, Option<SimVec2>, Option<EntityId>)> = (0_u8..)
        .zip(&infestor.arch.abilities)
        .filter(|(index, _)| *index != infestor.ability)
        .map(|(index, ability)| match ability.target_kind {
            AbilityTargetKind::TargetEntity => (index, None, Some(enemy)),
            _ => (index, point, None),
        })
        .collect();
    assert!(!casts.is_empty(), "Fungal Growth");
    for &(index, at_point, at_unit) in &casts {
        assert!(
            world.would_accept_cast_order(unit, index, at_point, at_unit),
            "unburrowed, ability {index} is admitted"
        );
    }
    burrow(&mut world, unit, &infestor)?;
    world.entities.get_mut(&unit).ok_or("the unit")?.energy = energy;
    let stance = &infestor
        .arch
        .get_mode(&infestor.mode)
        .ok_or("the burrowed mode")?
        .abilities;
    let sim_types::StanceAbilities::Only(listed) = stance else {
        return Err("the burrowed stance lists its abilities".into());
    };
    assert!(
        !listed.is_empty() && listed.len() < casts.len(),
        "{listed:?}"
    );
    for &(index, at_point, at_unit) in &casts {
        let name = &infestor.arch.abilities[usize::from(index)].name;
        assert_eq!(
            world.would_accept_cast_order(unit, index, at_point, at_unit),
            listed.contains(name),
            "burrowed, ability {name}"
        );
    }
    let moved = first_step(&mut world, unit, at(40.0, 20.0))?;
    assert!((moved - 0.112).abs() < 1e-5, "burrowed speed {moved}");
    Ok(())
}

/// P-21: a burrowed Roach analogue with Tunneling Claws crossing under a walking ground column
/// (P-16's stance) ends on one checksum under movement order rotations 0, 1 and 7.
#[test]
fn p21_order_rotation_leaves_the_burrowed_roach_world_unchanged() -> TestResult {
    let checksums = [0, 1, 7]
        .into_iter()
        .map(|rotation| -> Result<u64, Box<dyn Error>> {
            let mut world = world(5)?;
            world.set_movement_order_rotation(rotation);
            let (research, rows) = burrow_research(&world)?;
            let roach = mobile_burrower(rows, true)?;
            let claws = mode_motion_research(&world, &roach.arch.slug, true)?;
            world.research_upgrade(BLUE, &research)?;
            world.research_upgrade(BLUE, &claws)?;
            let kind: UnitTypeId = roach.arch.unit_type_id;
            let diggers: Vec<EntityId> = (0..4)
                .map(|index| world.spawn_unit(kind, BLUE, at(24.0 + 2.0 * f64::from(index), 12.0)))
                .collect::<Result<_, _>>()?;
            let walkers: Vec<EntityId> = (0..8)
                .map(|index| {
                    world.spawn_unit(
                        kind,
                        BLUE,
                        at(
                            10.0 + 2.0 * f64::from(index / 4),
                            28.0 + f64::from(index % 4),
                        ),
                    )
                })
                .collect::<Result<_, _>>()?;
            for &unit in &diggers {
                step(
                    &mut world,
                    vec![switch(unit, roach.ability, ModeDirection::Enter)],
                )?;
            }
            run(&mut world, 30)?;
            let mut commands: Vec<PlayerCommand> = diggers
                .iter()
                .map(|&unit| {
                    command(
                        unit,
                        UnitOrder::Move {
                            target: at(30.0, 52.0),
                        },
                    )
                })
                .collect();
            commands.extend(walkers.iter().map(|&unit| {
                command(
                    unit,
                    UnitOrder::Move {
                        target: at(54.0, 30.0),
                    },
                )
            }));
            step(&mut world, commands)?;
            run(&mut world, 400)?;
            Ok(compute_simulation_checksum(&world))
        })
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(checksums[0], checksums[1]);
    assert_eq!(checksums[0], checksums[2]);
    Ok(())
}
