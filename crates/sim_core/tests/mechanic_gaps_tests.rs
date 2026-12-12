//! # Integration Test: `StarCraft` II 5.0.14 mechanic gaps (plan `2026-12-12-sc2-mechanic-gaps`)
//!
//! Proves, through `SimWorld::step` and `PlayerCommand` on the shipped catalog, the properties
//! of plan §7 that the latent work packages build:
//!
//! - P-10 (WP1, D-5): an interruptible mode channel (a burrow-down, either Thor switch) ends on
//!   `UnitOrder::CancelChannel` on the tick of the command, leaving the unit in the stance it was
//!   leaving, mobile and pushable as that stance is; a channel that is not interruptible (the
//!   Ultralisk analogue's burrow, any unburrow) refuses it with `NoCancelableChannel`. A
//!   non-queued switch back ends the channel the same way (evidence F-W1).
//! - P-11 (WP1, D-5, Q0216 U-40): a non-queued move ends a burrow-down and the unit moves on the
//!   same tick; a queued move waits for the burrow.
//! - P-20 (WP1 part): the derived faction's twins carry the same mode channel flags.
//!
//! # How it fits
//! Worlds come from the shipped catalogs on a flat map. Rows are found by their data (the
//! research that unlocks a burrow, an interruptible mode, a mode with a weapon override) and,
//! where a property names a 5.0.14 unit, by its `sc2_analogue` text within the source faction;
//! charter §3.3 governs production code, which names none.
//!
//! # Invariants
//! - Every tick stepped must leave no diagnostic.
//! - No test reads a held-out set or a pinned world.

#[path = "support/twin_map.rs"]
mod support;

use sim_core::economy::GameCommandError;
use sim_core::{SimCoreError, SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, EntityId, ModeDirection, PlayerCommand, PlayerId,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UpgradeEffect,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const BLUE: PlayerId = PlayerId(0);

/// A 64 × 64 flat world on the shipped catalogs, drawing its random extras from `seed`.
fn world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let (catalogs, _) = support::shipped()?;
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

fn order(unit: EntityId, order: UnitOrder, queue: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: BLUE,
        entities: vec![unit],
        order,
        queue,
    }
}

fn switch(unit: EntityId, ability: u8, direction: ModeDirection) -> PlayerCommand {
    order(
        unit,
        UnitOrder::SwitchMode {
            ability_index: ability,
            direction,
            target: None,
        },
        false,
    )
}

/// The result of the last game command admitted on the last tick, if any was.
fn last_game_outcome(world: &SimWorld) -> Option<Result<(), GameCommandError>> {
    world
        .game_command_outcomes()
        .last()
        .map(|outcome| outcome.result.clone().map(|_| ()))
}

/// The analogue of a row: its `sc2_analogue` up to the first " (".
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The source faction's row whose analogue is `name`, and the index of its mode switch.
fn row(world: &SimWorld, name: &str) -> Result<(UnitArchetype, u8), Box<dyn Error>> {
    let (catalogs, derivation) = support::shipped()?;
    let (_, source) = support::faction_ids(&catalogs, &derivation)?;
    let found = world
        .catalog
        .archetypes()
        .filter(|arch| analogue(arch) == name)
        .min_by_key(|arch| (arch.faction != source, arch.unit_type_id))
        .ok_or_else(|| format!("no row with the analogue {name}"))?;
    let index = found
        .abilities
        .iter()
        .zip(0_u8..)
        .find_map(|(ability, index)| {
            (ability.target_kind == AbilityTargetKind::ToggleMode
                && matches!(ability.effect, AbilityEffectSpec::SwitchMode { .. }))
            .then_some(index)
        })
        .ok_or_else(|| format!("{name} has no mode switch"))?;
    Ok((found.clone(), index))
}

/// Researches, for `BLUE`, every upgrade that unlocks the ability at `index` of `arch`.
fn unlock(world: &mut SimWorld, arch: &UnitArchetype, index: u8) -> TestResult {
    let name = arch.abilities[usize::from(index)].name.clone();
    let slugs: Vec<String> = world
        .upgrade_catalog
        .upgrades()
        .filter(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(effect, UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                    if *target_slug == arch.slug && *ability_slug == name)
            })
        })
        .map(|upgrade| upgrade.slug.clone())
        .collect();
    for slug in slugs {
        match world.research_upgrade(BLUE, &slug) {
            Ok(()) | Err(SimCoreError::UpgradeAlreadyResearched(_)) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// A unit of `name`'s row for `BLUE` at the map's centre, its switch unlocked; and the switch.
fn spawn(world: &mut SimWorld, name: &str) -> Result<(EntityId, u8), Box<dyn Error>> {
    let (arch, index) = row(world, name)?;
    unlock(world, &arch, index)?;
    let unit = world.spawn_unit(arch.unit_type_id, BLUE, at(32.0, 32.0))?;
    Ok((unit, index))
}

/// Whether `unit` is in its default stance, not channelling, mobile and pushable.
fn settled_default(world: &SimWorld, unit: EntityId) -> bool {
    let entity = &world.entities[&unit];
    entity.active_mode.is_none()
        && entity.channeling_remaining_ticks == 0
        && entity.pending_ability.is_none()
        && !entity.is_immobile
        && !entity.unpushable
}

/// Steps until `unit`'s channel ends; fails past `limit` ticks.
fn finish_channel(world: &mut SimWorld, unit: EntityId, limit: u32) -> TestResult {
    for _ in 0..limit {
        if world.entities[&unit].channeling_remaining_ticks == 0 {
            return Ok(());
        }
        step(world, Vec::new())?;
    }
    Err(format!("{unit:?}: the channel did not end within {limit} ticks").into())
}

// ---------------------------------------------------------------------------------------------
// P-10: Cancel ends an interruptible mode channel; other channels refuse it.
// ---------------------------------------------------------------------------------------------

/// P-10: a Zergling analogue burrowing takes `CancelChannel` on tick k and is unburrowed,
/// mobile and pushable at the end of tick k; burrowed, its unburrow refuses the command; an
/// Ultralisk analogue's burrow refuses it too and runs on.
#[test]
fn cancel_mode_channel() -> TestResult {
    let mut world = world(7)?;
    let (zergling, burrow) = spawn(&mut world, "Zergling")?;
    step(&mut world, vec![switch(zergling, burrow, ModeDirection::Enter)])?;
    run(&mut world, 3)?;
    assert!(world.entities[&zergling].channeling_remaining_ticks > 0);
    assert!(world.channel_is_cancelable(zergling));
    step(
        &mut world,
        vec![order(zergling, UnitOrder::CancelChannel, false)],
    )?;
    assert_eq!(last_game_outcome(&world), Some(Ok(())));
    assert!(settled_default(&world, zergling), "cancelled burrow");
    run(&mut world, 40)?;
    assert!(world.entities[&zergling].active_mode.is_none(), "stays up");

    // Burrowed, then unburrowing: the burrow-up is not interruptible (M3).
    step(&mut world, vec![switch(zergling, burrow, ModeDirection::Enter)])?;
    finish_channel(&mut world, zergling, 60)?;
    assert!(world.entities[&zergling].active_mode.is_some());
    step(&mut world, vec![switch(zergling, burrow, ModeDirection::Leave)])?;
    assert!(world.entities[&zergling].channeling_remaining_ticks > 0);
    assert!(!world.channel_is_cancelable(zergling));
    step(
        &mut world,
        vec![order(zergling, UnitOrder::CancelChannel, false)],
    )?;
    assert_eq!(
        last_game_outcome(&world),
        Some(Err(GameCommandError::NoCancelableChannel))
    );
    assert!(world.entities[&zergling].channeling_remaining_ticks > 0);

    // The Ultralisk analogue's burrow-down is not interruptible (M2).
    let (ultralisk, dig) = spawn(&mut world, "Ultralisk")?;
    step(&mut world, vec![switch(ultralisk, dig, ModeDirection::Enter)])?;
    step(
        &mut world,
        vec![order(ultralisk, UnitOrder::CancelChannel, false)],
    )?;
    assert_eq!(
        last_game_outcome(&world),
        Some(Err(GameCommandError::NoCancelableChannel))
    );
    finish_channel(&mut world, ultralisk, 60)?;
    assert!(world.entities[&ultralisk].active_mode.is_some());
    Ok(())
}

/// P-10: a Thor analogue's switch is cancellable both ways (M4): cancelled while entering, it
/// stays in its default stance; cancelled while leaving, it stays in its mode, with the mode's
/// air weapon.
#[test]
fn cancel_thor_switch_both_ways() -> TestResult {
    let mut world = world(11)?;
    let (thor, payload) = spawn(&mut world, "Thor")?;
    let arch = world.catalog.get(world.entities[&thor].unit_type_id)?.clone();
    let mode = arch.modes.first().ok_or("the Thor analogue's mode")?;
    assert!(mode.interruptible_enter && mode.interruptible_leave);
    step(&mut world, vec![switch(thor, payload, ModeDirection::Enter)])?;
    run(&mut world, 2)?;
    step(&mut world, vec![order(thor, UnitOrder::CancelChannel, false)])?;
    assert_eq!(last_game_outcome(&world), Some(Ok(())));
    assert!(settled_default(&world, thor));

    step(&mut world, vec![switch(thor, payload, ModeDirection::Enter)])?;
    finish_channel(&mut world, thor, 100)?;
    assert_eq!(
        world.entities[&thor].active_mode.as_deref(),
        Some(mode.mode_name.as_str())
    );
    step(&mut world, vec![switch(thor, payload, ModeDirection::Leave)])?;
    run(&mut world, 2)?;
    assert!(world.entities[&thor].channeling_remaining_ticks > 0);
    step(&mut world, vec![order(thor, UnitOrder::CancelChannel, false)])?;
    assert_eq!(last_game_outcome(&world), Some(Ok(())));
    let entity = &world.entities[&thor];
    assert_eq!(entity.active_mode.as_deref(), Some(mode.mode_name.as_str()));
    assert_eq!(entity.channeling_remaining_ticks, 0);
    assert_eq!(entity.is_immobile, mode.is_immobile);
    let weapons = entity.stance_weapons(&arch);
    assert_eq!(
        weapons.air.map(|weapon| weapon.map(|spec| spec.name.clone())),
        mode.air_weapon_override
            .as_ref()
            .map(|weapon| weapon.as_ref().map(|spec| spec.name.clone())),
        "the mode's air weapon is kept"
    );
    Ok(())
}

/// Evidence F-W1: a non-queued Unburrow given while burrowing ends the channel as Cancel does,
/// and is not refused; a second Burrow in the channel's own direction is refused and the
/// channel runs on.
#[test]
fn a_switch_back_ends_an_interruptible_channel() -> TestResult {
    let mut world = world(13)?;
    let (zergling, burrow) = spawn(&mut world, "Zergling")?;
    step(&mut world, vec![switch(zergling, burrow, ModeDirection::Enter)])?;
    step(&mut world, vec![switch(zergling, burrow, ModeDirection::Enter)])?;
    assert!(
        matches!(
            last_game_outcome(&world),
            Some(Err(GameCommandError::ModeSwitch(_)))
        ),
        "a second Burrow is refused"
    );
    assert!(world.entities[&zergling].channeling_remaining_ticks > 0);
    step(&mut world, vec![switch(zergling, burrow, ModeDirection::Leave)])?;
    assert_eq!(last_game_outcome(&world), None, "the switch back is taken");
    assert!(settled_default(&world, zergling));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-11: a non-queued order interrupts; a queued one waits.
// ---------------------------------------------------------------------------------------------

/// P-11: a non-queued move to a burrowing Roach analogue ends the burrow and the Roach moves on
/// the same tick; a queued move waits for the burrow, which completes.
#[test]
fn interrupt_mode_channel() -> TestResult {
    let mut world = world(17)?;
    let (roach, burrow) = spawn(&mut world, "Roach")?;
    step(&mut world, vec![switch(roach, burrow, ModeDirection::Enter)])?;
    run(&mut world, 2)?;
    assert!(world.entities[&roach].channeling_remaining_ticks > 0);
    let before = world.entities[&roach].position;
    step(
        &mut world,
        vec![order(
            roach,
            UnitOrder::Move {
                target: at(50.0, 32.0),
            },
            false,
        )],
    )?;
    let entity = &world.entities[&roach];
    assert_eq!(entity.channeling_remaining_ticks, 0);
    assert!(entity.active_mode.is_none());
    assert!(entity.position.x > before.x, "it moves on the order's tick");

    // A queued move waits behind the channel.
    let (mut world, roach) = world_with_roach_burrowing(19, burrow)?;
    step(
        &mut world,
        vec![order(
            roach,
            UnitOrder::Move {
                target: at(50.0, 32.0),
            },
            true,
        )],
    )?;
    assert!(world.entities[&roach].channeling_remaining_ticks > 0);
    finish_channel(&mut world, roach, 60)?;
    assert!(world.entities[&roach].active_mode.is_some(), "it burrowed");
    Ok(())
}

/// A world with a Roach analogue two ticks into its burrow, drawing from `seed`.
fn world_with_roach_burrowing(
    seed: u64,
    burrow: u8,
) -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let mut world = world(seed)?;
    let (roach, index) = spawn(&mut world, "Roach")?;
    assert_eq!(index, burrow);
    step(&mut world, vec![switch(roach, burrow, ModeDirection::Enter)])?;
    run(&mut world, 2)?;
    Ok((world, roach))
}

// ---------------------------------------------------------------------------------------------
// P-20: the derived twins.
// ---------------------------------------------------------------------------------------------

/// P-20 (WP1): every derived row's modes carry its source row's interruptible flags, and the
/// source faction has interruptible modes to carry.
#[test]
fn twins_carry_the_mode_channel_flags() -> TestResult {
    let (catalogs, derivation) = support::shipped()?;
    let mut carried = 0;
    for twin in &derivation.units {
        let source = support::slug_row(&catalogs, &twin.from)?;
        let derived = support::slug_row(&catalogs, &twin.slug)?;
        let flags = |arch: &UnitArchetype| -> Vec<(String, bool, bool)> {
            arch.modes
                .iter()
                .map(|mode| {
                    (
                        mode.mode_name.clone(),
                        mode.interruptible_enter,
                        mode.interruptible_leave,
                    )
                })
                .collect()
        };
        assert_eq!(flags(source), flags(derived), "{}", twin.slug);
        carried += source
            .modes
            .iter()
            .filter(|mode| mode.interruptible_enter)
            .count();
    }
    assert!(carried >= 8, "the source faction's burrows are interruptible");
    Ok(())
}
