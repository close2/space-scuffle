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
//! - P-6 (WP2, D-3): Explode bursts a Baneling analogue, idle, moving or burrowed, with the
//!   attack's damage, and kills it.
//! - P-8 (WP2, D-3, on a scratch row with the death burst on): a chain of death bursts resolves
//!   in one tick, whatever the `EntityId` order; an attack's suicide is the only burst.
//! - P-9 (WP3, D-4): the unburrow autocast, off at creation; switched on, it leaves the burrow
//!   for a visible enemy its rule admits within its range, edge to edge.
//! - P-14 to P-16 (WP4, D-7): a unit under Neural Parasite builds and morphs as its controller;
//!   a structure it lays stays the controller's, a Drone analogue returned by a cancel is its
//!   original owner's, and a morph's supply goes to the supply owner.
//! - P-1 to P-4 (WP5, D-1): Salvage removes a Bunker or Sensor Tower analogue after its
//!   duration with 75 % of its cost, rounded half up (Q0216 U-37 (b)); it is refused with cargo
//!   aboard, under construction, for another player and while one runs; the salvaging structure
//!   takes no order and nobody boards it; damage that lands ends it with no refund.
//! - P-20 (WP1, WP2 parts): the derived faction's twins carry the same mode channel flags,
//!   detonation and abilities.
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
    step(
        &mut world,
        vec![switch(zergling, burrow, ModeDirection::Enter)],
    )?;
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
    step(
        &mut world,
        vec![switch(zergling, burrow, ModeDirection::Enter)],
    )?;
    finish_channel(&mut world, zergling, 60)?;
    assert!(world.entities[&zergling].active_mode.is_some());
    step(
        &mut world,
        vec![switch(zergling, burrow, ModeDirection::Leave)],
    )?;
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
    step(
        &mut world,
        vec![switch(ultralisk, dig, ModeDirection::Enter)],
    )?;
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
    let arch = world
        .catalog
        .get(world.entities[&thor].unit_type_id)?
        .clone();
    let mode = arch.modes.first().ok_or("the Thor analogue's mode")?;
    assert!(mode.interruptible_enter && mode.interruptible_leave);
    step(
        &mut world,
        vec![switch(thor, payload, ModeDirection::Enter)],
    )?;
    run(&mut world, 2)?;
    step(
        &mut world,
        vec![order(thor, UnitOrder::CancelChannel, false)],
    )?;
    assert_eq!(last_game_outcome(&world), Some(Ok(())));
    assert!(settled_default(&world, thor));

    step(
        &mut world,
        vec![switch(thor, payload, ModeDirection::Enter)],
    )?;
    finish_channel(&mut world, thor, 100)?;
    assert_eq!(
        world.entities[&thor].active_mode.as_deref(),
        Some(mode.mode_name.as_str())
    );
    step(
        &mut world,
        vec![switch(thor, payload, ModeDirection::Leave)],
    )?;
    run(&mut world, 2)?;
    assert!(world.entities[&thor].channeling_remaining_ticks > 0);
    step(
        &mut world,
        vec![order(thor, UnitOrder::CancelChannel, false)],
    )?;
    assert_eq!(last_game_outcome(&world), Some(Ok(())));
    let entity = &world.entities[&thor];
    assert_eq!(entity.active_mode.as_deref(), Some(mode.mode_name.as_str()));
    assert_eq!(entity.channeling_remaining_ticks, 0);
    assert_eq!(entity.is_immobile, mode.is_immobile);
    let weapons = entity.stance_weapons(&arch);
    assert_eq!(
        weapons
            .air
            .map(|weapon| weapon.map(|spec| spec.name.clone())),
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
    step(
        &mut world,
        vec![switch(zergling, burrow, ModeDirection::Enter)],
    )?;
    step(
        &mut world,
        vec![switch(zergling, burrow, ModeDirection::Enter)],
    )?;
    assert!(
        matches!(
            last_game_outcome(&world),
            Some(Err(GameCommandError::ModeSwitch(_)))
        ),
        "a second Burrow is refused"
    );
    assert!(world.entities[&zergling].channeling_remaining_ticks > 0);
    step(
        &mut world,
        vec![switch(zergling, burrow, ModeDirection::Leave)],
    )?;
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
    step(
        &mut world,
        vec![switch(roach, burrow, ModeDirection::Enter)],
    )?;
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
    step(
        &mut world,
        vec![switch(roach, burrow, ModeDirection::Enter)],
    )?;
    run(&mut world, 2)?;
    Ok((world, roach))
}

// ---------------------------------------------------------------------------------------------
// P-20: the derived twins.
// ---------------------------------------------------------------------------------------------

/// P-20 (WP1, WP2): every derived row's modes carry its source row's interruptible flags, and
/// its detonation and abilities are its source row's; the source faction has interruptible
/// modes and a detonation to carry.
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
        // WP2: the detonation and the abilities (Explode) are the source's.
        assert_eq!(
            source.capabilities.detonation, derived.capabilities.detonation,
            "{}",
            twin.slug
        );
        let kinds = |arch: &UnitArchetype| -> Vec<(String, AbilityTargetKind, bool)> {
            arch.abilities
                .iter()
                .map(|ability| {
                    (
                        ability.name.clone(),
                        ability.target_kind,
                        matches!(ability.effect, AbilityEffectSpec::Detonate),
                    )
                })
                .collect()
        };
        assert_eq!(kinds(source), kinds(derived), "{}", twin.slug);
        carried += source
            .modes
            .iter()
            .filter(|mode| mode.interruptible_enter)
            .count();
    }
    assert!(
        carried >= 8,
        "the source faction's burrows are interruptible"
    );
    assert!(
        derivation
            .units
            .iter()
            .any(|twin| support::slug_row(&catalogs, &twin.slug)
                .is_ok_and(|row| row.capabilities.detonation.is_some())),
        "a twin detonates"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-6, P-8: detonation (WP2, D-3).
// ---------------------------------------------------------------------------------------------

const RED: PlayerId = PlayerId(1);

/// The index of `arch`'s `Detonate` ability.
fn explode_index(arch: &UnitArchetype) -> Result<u8, Box<dyn Error>> {
    arch.abilities
        .iter()
        .zip(0_u8..)
        .find_map(|(ability, index)| {
            matches!(ability.effect, AbilityEffectSpec::Detonate).then_some(index)
        })
        .ok_or_else(|| format!("{} has no Detonate ability", arch.slug).into())
}

fn explode(unit: EntityId, index: u8) -> PlayerCommand {
    order(
        unit,
        UnitOrder::CastAbility {
            ability_index: index,
            target_pos: None,
            target_entity: None,
        },
        false,
    )
}

/// The row of any faction whose structure analogue is `name` (structures carry their
/// inspiration in the same field).
fn type_of(world: &SimWorld, name: &str) -> Result<sim_types::UnitTypeId, Box<dyn Error>> {
    Ok(row_any(world, name)?.unit_type_id)
}

/// The lowest-id row whose analogue is `name`.
fn row_any(world: &SimWorld, name: &str) -> Result<UnitArchetype, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .filter(|arch| analogue(arch) == name)
        .min_by_key(|arch| arch.unit_type_id)
        .cloned()
        .ok_or_else(|| format!("no row with the analogue {name}").into())
}

fn life(world: &SimWorld, unit: EntityId) -> f64 {
    f64::from(world.entities[&unit].hp.to_f32())
}

/// The targets a burst at (32, 32) reaches: a Marine analogue (Light), a Supply Depot analogue
/// and a Viking analogue in the air, all `RED`'s.
struct Targets {
    marine: EntityId,
    depot: EntityId,
    viking: EntityId,
}

fn targets(world: &mut SimWorld, marine_at: SimVec2) -> Result<Targets, Box<dyn Error>> {
    let marine = world.spawn_unit(type_of(world, "Marine")?, RED, marine_at)?;
    let depot = world.spawn_structure(type_of(world, "Supply Depot")?, RED, 33, 31)?;
    let viking = world.spawn_unit(type_of(world, "Viking")?, RED, at(32.0, 33.0))?;
    Ok(Targets {
        marine,
        depot,
        viking,
    })
}

/// Asserts the burst's damage (P-6): the Marine analogue loses 16 + 19 (Light), the depot 80
/// (the structure strike, armour ignored), the Viking analogue nothing; `before` holds their
/// lives before the burst.
fn assert_burst(world: &SimWorld, hit: &Targets, before: [f64; 3]) {
    let after = [
        life(world, hit.marine),
        life(world, hit.depot),
        life(world, hit.viking),
    ];
    assert!(
        (before[0] - after[0] - 35.0).abs() < 1e-3,
        "{before:?} {after:?}"
    );
    assert!(
        (before[1] - after[1] - 80.0).abs() < 1e-3,
        "{before:?} {after:?}"
    );
    assert!((before[2] - after[2]).abs() < 1e-6, "{before:?} {after:?}");
}

fn lives(world: &SimWorld, hit: &Targets) -> [f64; 3] {
    [
        life(world, hit.marine),
        life(world, hit.depot),
        life(world, hit.viking),
    ]
}

/// P-6: a Baneling analogue, idle, moving or burrowed, bursts at its position on the tick of
/// its Explode with the attack's damage to units and structures and none to air, and is dead.
#[test]
fn explode_command_bursts() -> TestResult {
    // Idle.
    let mut world = world(23)?;
    let baneling_arch = row_any(&world, "Baneling")?;
    let index = explode_index(&baneling_arch)?;
    let baneling = world.spawn_unit(baneling_arch.unit_type_id, BLUE, at(32.0, 32.0))?;
    let hit = targets(&mut world, at(31.0, 32.0))?;
    let before = lives(&world, &hit);
    step(&mut world, vec![explode(baneling, index)])?;
    assert!(
        !world.entities.contains_key(&baneling),
        "the Baneling is reaped"
    );
    assert_burst(&world, &hit, before);

    // Moving: ordered away, it bursts where it stands on the Explode's tick.
    let mut world = crate::world(29)?;
    let baneling = world.spawn_unit(baneling_arch.unit_type_id, BLUE, at(28.0, 32.0))?;
    step(
        &mut world,
        vec![order(
            baneling,
            UnitOrder::Move {
                target: at(40.0, 32.0),
            },
            false,
        )],
    )?;
    while world.entities[&baneling].position.x < SimScalar::from_num(32) {
        step(&mut world, Vec::new())?;
    }
    assert!(world.entities[&baneling].velocity.length() > SimScalar::ZERO);
    let position = world.entities[&baneling].position;
    let hit = targets(&mut world, position - at(1.0, 0.0))?;
    let before = lives(&world, &hit);
    step(&mut world, vec![explode(baneling, index)])?;
    assert!(!world.entities.contains_key(&baneling));
    assert_burst(&world, &hit, before);

    // Burrowed.
    let mut world = crate::world(31)?;
    let (baneling, burrow) = spawn(&mut world, "Baneling")?;
    step(
        &mut world,
        vec![switch(baneling, burrow, ModeDirection::Enter)],
    )?;
    finish_channel(&mut world, baneling, 60)?;
    assert!(world.entities[&baneling].active_mode.is_some());
    let position = world.entities[&baneling].position;
    let hit = targets(&mut world, position - at(1.0, 0.0))?;
    let before = lives(&world, &hit);
    step(&mut world, vec![explode(baneling, index)])?;
    assert!(!world.entities.contains_key(&baneling));
    assert_burst(&world, &hit, before);
    Ok(())
}

/// The world of the chain test: the Baneling analogue's row given a death burst and 10 life
/// (a scratch row: the shipped row's burst on death comes at WP7), and the units of
/// `order` spawned in that order: `BLUE`'s A at x 20, `RED`'s B at x 22, `BLUE`'s C at x 24,
/// with `RED`'s Supply Depot analogue beside C. Returns the world, [A, B, C] and the depot.
fn chain_world(order: [usize; 3]) -> Result<(SimWorld, [EntityId; 3], EntityId), Box<dyn Error>> {
    let (mut world, id) = bursting_world(37)?;
    let places = [(BLUE, 20.0), (RED, 22.0), (BLUE, 24.0)];
    let mut units = [EntityId(0); 3];
    for index in order {
        let (owner, x) = places[index];
        units[index] = world.spawn_unit(id, owner, at(x, 32.0))?;
    }
    let depot = world.spawn_structure(type_of(&world, "Supply Depot")?, RED, 25, 31)?;
    Ok((world, units, depot))
}

/// A world drawing from `seed` whose Baneling analogue row bursts on death and has 10 life (a
/// scratch row: the shipped row's burst on death comes at WP7); and that row's id.
fn bursting_world(seed: u64) -> Result<(SimWorld, sim_types::UnitTypeId), Box<dyn Error>> {
    let mut world = world(seed)?;
    let mut arch = row_any(&world, "Baneling")?;
    arch.max_hp = SimScalar::from_num(10);
    if let Some(spec) = arch.capabilities.detonation.as_mut() {
        spec.on_death = true;
    }
    let id = arch.unit_type_id;
    world.catalog.register(arch);
    Ok((world, id))
}

/// P-8: A explodes; its burst kills B, whose death burst kills C, whose death burst strikes the
/// depot: all on the Explode's tick, with the same result for every spawn order (so every
/// `EntityId` order of the three).
#[test]
fn death_burst_chain_is_deterministic() -> TestResult {
    let mut outcomes = Vec::new();
    for order_of_spawn in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let (mut world, [a, b, c], depot) = chain_world(order_of_spawn)?;
        let index = explode_index(world.catalog.get(world.entities[&a].unit_type_id)?)?;
        let full = life(&world, depot);
        step(&mut world, vec![explode(a, index)])?;
        for unit in [a, b, c] {
            assert!(
                !world.entities.contains_key(&unit),
                "{order_of_spawn:?}: {unit:?}"
            );
        }
        let lost = full - life(&world, depot);
        assert!(
            (lost - 80.0).abs() < 1e-3,
            "{order_of_spawn:?}: C's burst struck {lost}"
        );
        outcomes.push(lost.to_bits());
    }
    assert!(outcomes.windows(2).all(|pair| pair[0] == pair[1]));
    Ok(())
}

/// D-3: a Baneling analogue that attacks does not burst again on death; with the death burst
/// on, its attack's suicide marks it detonated, so only the attack's area lands (one 35 on the
/// Marine analogue, not two).
#[test]
fn an_attack_is_the_only_burst() -> TestResult {
    let (mut world, id) = bursting_world(41)?;
    let baneling = world.spawn_unit(id, BLUE, at(40.0, 40.0))?;
    let marine = world.spawn_unit(type_of(&world, "Marine")?, RED, at(40.8, 40.0))?;
    let before = life(&world, marine);
    for _ in 0..40 {
        if !world.entities.contains_key(&baneling) {
            break;
        }
        step(&mut world, Vec::new())?;
    }
    assert!(
        !world.entities.contains_key(&baneling),
        "the Baneling attacked"
    );
    let lost = before
        - world
            .entities
            .get(&marine)
            .map_or(0.0, |m| f64::from(m.hp.to_f32()));
    assert!((lost - 35.0).abs() < 1e-3, "one burst: {lost}");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-9: the unburrow autocast (WP3, D-4).
// ---------------------------------------------------------------------------------------------

/// What a burrowed unit of `name`'s row does within `ticks` ticks after `place` spawns the
/// units around it (given the world, the unit's position and collision radius): `true` if it
/// started to leave its burrow. Its switch is turned on first unless `switch_off`.
fn unburrows(
    name: &str,
    switch_off: bool,
    place: impl Fn(&mut SimWorld, SimVec2, f64) -> TestResult,
) -> Result<bool, Box<dyn Error>> {
    let mut world = world(43)?;
    let (unit, burrow) = spawn(&mut world, name)?;
    step(&mut world, vec![switch(unit, burrow, ModeDirection::Enter)])?;
    finish_channel(&mut world, unit, 80)?;
    assert!(
        world.entities[&unit].active_mode.is_some(),
        "{name} burrowed"
    );
    let arch = world
        .catalog
        .get(world.entities[&unit].unit_type_id)?
        .clone();
    let spec = arch
        .capabilities
        .autocasts
        .iter()
        .find(|spec| matches!(spec.source, sim_types::AutocastSource::LeaveMode(_)))
        .ok_or("an unburrow autocast")?;
    assert!(!spec.on_at_creation);
    let key = world
        .catalog
        .autocast_key(&arch, spec)
        .ok_or("the unburrow key")?;
    if !switch_off {
        step(
            &mut world,
            vec![order(
                unit,
                UnitOrder::SetAutocast {
                    ability: key,
                    on: true,
                },
                false,
            )],
        )?;
    }
    let radius = f64::from(arch.collision_radius.to_f32());
    let centre = world.entities[&unit].position;
    place(&mut world, centre, radius)?;
    for _ in 0..3 {
        step(&mut world, Vec::new())?;
        let entity = &world.entities[&unit];
        if entity.channeling_remaining_ticks > 0 || entity.active_mode.is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Spawns a unit of `name`'s row for `owner` east of `centre`, its edge `gap` from the edge of
/// a body of radius `radius` at `centre`.
fn east_of(
    world: &mut SimWorld,
    (name, owner): (&str, PlayerId),
    (centre, radius): (SimVec2, f64),
    gap: f64,
) -> TestResult {
    let arch = row_any(world, name)?;
    let other = f64::from(arch.collision_radius.to_f32());
    let x = f64::from(centre.x.to_f32()) + radius + other + gap;
    world.spawn_unit(
        arch.unit_type_id,
        owner,
        at(x, f64::from(centre.y.to_f32())),
    )?;
    Ok(())
}

/// P-9: off at creation; switched on, a burrowed Zergling analogue unburrows when a visible
/// enemy ground unit comes within 2 edge to edge, not at 2.01, not for an air unit, an ally or
/// an undetected cloaked enemy.
#[test]
fn unburrow_autocast() -> TestResult {
    let marine = |gap: f64, owner: PlayerId| {
        move |world: &mut SimWorld, centre: SimVec2, radius: f64| {
            east_of(world, ("Marine", owner), (centre, radius), gap)
        }
    };
    assert!(
        unburrows("Zergling", false, marine(1.99, RED))?,
        "an enemy within 2"
    );
    assert!(
        !unburrows("Zergling", false, marine(2.01, RED))?,
        "not at 2.01"
    );
    assert!(
        !unburrows("Zergling", true, marine(0.5, RED))?,
        "the switch is off"
    );
    assert!(!unburrows("Zergling", false, marine(0.5, BLUE))?, "an ally");
    assert!(
        !unburrows("Zergling", false, |world, centre, radius| {
            east_of(world, ("Viking", RED), (centre, radius), 0.5)
        })?,
        "an air unit"
    );
    assert!(
        !unburrows("Zergling", false, |world, centre, radius| {
            east_of(world, ("Dark Templar", RED), (centre, radius), 0.5)
        })?,
        "an undetected cloaked enemy"
    );
    Ok(())
}

/// P-9: a structure counts for the Hydralisk analogue's rule (range 5, ground and air,
/// structures) and not for the Zergling analogue's; an air unit counts for the Hydralisk's.
#[test]
fn unburrow_autocast_filters() -> TestResult {
    let depot = |world: &mut SimWorld, centre: SimVec2, _radius: f64| -> TestResult {
        let x = u32::try_from((centre.x.raw() >> 32) + 2)?;
        let y = u32::try_from((centre.y.raw() >> 32) - 1)?;
        world.spawn_structure(type_of(world, "Supply Depot")?, RED, x, y)?;
        Ok(())
    };
    assert!(unburrows("Hydralisk", false, depot)?, "a structure counts");
    assert!(
        !unburrows("Zergling", false, depot)?,
        "a structure does not count"
    );
    assert!(
        unburrows("Hydralisk", false, |world, centre, radius| {
            east_of(world, ("Viking", RED), (centre, radius), 4.5)
        })?,
        "an air unit within 5 counts"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-14 to P-16: a unit under Neural Parasite builds and morphs (WP4, D-7).
// ---------------------------------------------------------------------------------------------

/// A world with one tick of vision computed, `BLUE` and `RED` rich enough to pay anything.
fn rich_world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let mut world = world(seed)?;
    for slot in sim_types::PlayerSlot::ALL.into_iter().take(2) {
        world.player_resources[slot].minerals = 5_000;
        world.player_resources[slot].gas = 5_000;
    }
    step(&mut world, Vec::new())?;
    Ok(world)
}

/// An Infestor analogue for `BLUE` at `position` with full energy, Neural Parasite researched.
fn infestor(world: &mut SimWorld, position: SimVec2) -> Result<EntityId, Box<dyn Error>> {
    let arch = row_any(world, "Infestor")?;
    let caster = world.spawn_unit(arch.unit_type_id, BLUE, position)?;
    if let Some(entity) = world.entities.get_mut(&caster) {
        entity.energy = arch.max_energy;
    }
    match world.research_upgrade(BLUE, "neural_parasite") {
        Ok(()) | Err(SimCoreError::UpgradeAlreadyResearched(_)) => Ok(caster),
        Err(error) => Err(error.into()),
    }
}

/// Casts Neural Parasite from `caster` on `target` and steps until `BLUE` controls it.
fn take(world: &mut SimWorld, caster: EntityId, target: EntityId) -> TestResult {
    // Vision first: a cast on an enemy needs its owner to see it.
    run(world, 2)?;
    let arch = world.catalog.get(world.entities[&caster].unit_type_id)?;
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == "Neural Parasite")
        .ok_or("Neural Parasite")?;
    assert!(world.execute_ability(caster, u8::try_from(index)?, None, Some(target)));
    for _ in 0..60 {
        step(world, Vec::new())?;
        if world.entities[&target].owner == BLUE {
            return Ok(());
        }
    }
    Err("the tentacle lands within 60 ticks".into())
}

fn minerals_and_gas(world: &SimWorld, player: PlayerId) -> (u32, u32) {
    let resources = world.player_resources[sim_types::PlayerSlot::ALL[usize::from(player.0)]];
    (resources.minerals, resources.gas)
}

fn supply_used(world: &SimWorld, player: PlayerId) -> sim_types::Supply {
    world.player_resources[sim_types::PlayerSlot::ALL[usize::from(player.0)]].supply_used
}

/// The entities of type `kind`.
fn of_type(world: &SimWorld, kind: sim_types::UnitTypeId) -> Vec<EntityId> {
    world
        .entities
        .values()
        .filter(|entity| entity.unit_type_id == kind)
        .map(|entity| entity.id)
        .collect()
}

/// P-14: a controlled SCV analogue builds a Supply Depot analogue paid by its controller; the
/// depot is the controller's, and stays so when the parasite ends.
#[test]
fn neural_parasite_builds() -> TestResult {
    let mut world = rich_world(47)?;
    let caster = infestor(&mut world, at(10.0, 20.0))?;
    let scv = world.spawn_unit(type_of(&world, "SCV")?, RED, at(16.0, 20.0))?;
    take(&mut world, caster, scv)?;
    let depot_type = type_of(&world, "Supply Depot")?;
    let before = minerals_and_gas(&world, BLUE);
    let red_before = minerals_and_gas(&world, RED);
    step(
        &mut world,
        vec![order(
            scv,
            UnitOrder::Build {
                structure_type: depot_type,
                cell_x: 18,
                cell_y: 22,
            },
            false,
        )],
    )?;
    let mut depot = None;
    for _ in 0..120 {
        step(&mut world, Vec::new())?;
        depot = of_type(&world, depot_type).first().copied();
        if depot.is_some() {
            break;
        }
    }
    let depot = depot.ok_or("the depot's foundation is laid")?;
    assert_eq!(world.entities[&depot].owner, BLUE, "the controller's");
    let cost = world.catalog.get(depot_type)?.mineral_cost;
    assert_eq!(
        minerals_and_gas(&world, BLUE).0,
        before.0 - cost,
        "paid by the controller"
    );
    assert_eq!(minerals_and_gas(&world, RED), red_before);
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: vec![caster],
            order: UnitOrder::CancelChannel,
            queue: false,
        }],
    )?;
    step(&mut world, Vec::new())?;
    assert_eq!(world.entities[&scv].owner, RED, "the SCV returns");
    assert_eq!(
        world.entities[&depot].owner, BLUE,
        "the depot stays the controller's"
    );
    Ok(())
}

/// P-15: a controlled Drone analogue lays a Hatchery analogue's foundation, paid by its
/// controller, and hides inside; the parasite ends (its bearer is hidden), the foundation stays
/// the controller's; cancelled, the Drone comes out as its original owner's.
#[test]
fn neural_parasite_drone_build_and_cancel() -> TestResult {
    let mut world = rich_world(53)?;
    let caster = infestor(&mut world, at(10.0, 20.0))?;
    let drone = world.spawn_unit(type_of(&world, "Drone")?, RED, at(16.0, 20.0))?;
    take(&mut world, caster, drone)?;
    let hatchery = type_of(&world, "Hatchery")?;
    let before = minerals_and_gas(&world, BLUE);
    step(
        &mut world,
        vec![order(
            drone,
            UnitOrder::Build {
                structure_type: hatchery,
                cell_x: 18,
                cell_y: 24,
            },
            false,
        )],
    )?;
    let mut foundation = None;
    for _ in 0..200 {
        step(&mut world, Vec::new())?;
        foundation = of_type(&world, hatchery).first().copied();
        if foundation.is_some() {
            break;
        }
    }
    let foundation = foundation.ok_or("the foundation is laid")?;
    let cost = world.catalog.get(hatchery)?.mineral_cost;
    assert_eq!(minerals_and_gas(&world, BLUE).0, before.0 - cost);
    assert!(
        world.entities[&drone].is_inside_foundation(),
        "the Drone hides"
    );
    run(&mut world, 2)?;
    assert!(
        world.entities[&caster].channel.is_none(),
        "the parasite ends"
    );
    assert_eq!(
        world.entities[&foundation].owner, BLUE,
        "the controller's foundation"
    );
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: vec![foundation],
            order: UnitOrder::CancelConstruction,
            queue: false,
        }],
    )?;
    run(&mut world, 2)?;
    let entity = world.entities.get(&drone).ok_or("the Drone comes out")?;
    assert!(!entity.is_inside_foundation());
    assert!(entity.is_alive());
    assert_eq!(entity.owner, RED, "its original owner's");
    assert_eq!(entity.controlled_from, None);
    Ok(())
}

/// P-16: a controlled Roach analogue morphs into its Ravager analogue: the increment is paid by
/// the controller (who meets the requirement), the supply increment is charged to the supply
/// owner (the original owner); when the parasite ends the unit returns to its owner, and the
/// ledger holds on every tick.
#[test]
fn neural_parasite_morph() -> TestResult {
    let mut world = rich_world(59)?;
    let caster = infestor(&mut world, at(10.0, 20.0))?;
    let roach_arch = row_any(&world, "Roach")?;
    let roach = world.spawn_unit(roach_arch.unit_type_id, RED, at(16.0, 20.0))?;
    let morph = roach_arch
        .capabilities
        .morphs
        .first()
        .ok_or("the Roach morphs")?
        .clone();
    for slug in &morph.requires_structures {
        let kind = world.catalog.id_by_slug(slug).ok_or("the requirement")?;
        world.spawn_structure(kind, BLUE, 40, 40)?;
    }
    // The supply owner needs room for the increment; the controller has none to give.
    world.spawn_unit(type_of(&world, "Overlord")?, RED, at(55.0, 55.0))?;
    take(&mut world, caster, roach)?;
    let into = world.catalog.id_by_slug(&morph.into).ok_or("the target")?;
    let target = world.catalog.get(into)?.clone();
    let (blue, red) = (
        minerals_and_gas(&world, BLUE),
        minerals_and_gas(&world, RED),
    );
    let (blue_supply, red_supply) = (supply_used(&world, BLUE), supply_used(&world, RED));
    step(
        &mut world,
        vec![order(roach, UnitOrder::Morph { into }, false)],
    )?;
    assert!(
        world.entities[&roach].is_morphing(),
        "it morphs: {:?}",
        last_game_outcome(&world)
    );
    let paid = (
        target.mineral_cost - roach_arch.mineral_cost,
        target.gas_cost - roach_arch.gas_cost,
    );
    assert_eq!(
        minerals_and_gas(&world, BLUE),
        (blue.0 - paid.0, blue.1 - paid.1)
    );
    assert_eq!(minerals_and_gas(&world, RED), red, "the owner pays nothing");
    assert_eq!(
        supply_used(&world, BLUE),
        blue_supply,
        "the controller's supply"
    );
    assert!(supply_used(&world, RED) > red_supply, "the supply owner's");
    world.validate_supply_ledger()?;
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: vec![caster],
            order: UnitOrder::CancelChannel,
            queue: false,
        }],
    )?;
    step(&mut world, Vec::new())?;
    assert_eq!(world.entities[&roach].owner, RED, "it returns mid-morph");
    for _ in 0..400 {
        step(&mut world, Vec::new())?;
        world.validate_supply_ledger()?;
        if !world.entities[&roach].is_morphing() {
            break;
        }
    }
    assert_eq!(
        world.entities[&roach].unit_type_id, into,
        "the morph completes"
    );
    assert_eq!(world.entities[&roach].owner, RED);
    Ok(())
}

/// The index of `arch`'s `Salvage` ability.
fn salvage_index(arch: &UnitArchetype) -> Result<u8, Box<dyn Error>> {
    arch.abilities
        .iter()
        .zip(0_u8..)
        .find_map(|(ability, index)| {
            matches!(ability.effect, AbilityEffectSpec::Salvage(_)).then_some(index)
        })
        .ok_or_else(|| format!("{} has no Salvage ability", arch.slug).into())
}

/// `player`'s order to cast the ability `index` of `structure` (an untargeted cast).
fn cast_by(player: PlayerId, structure: EntityId, index: u8) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities: vec![structure],
        order: UnitOrder::CastAbility {
            ability_index: index,
            target_pos: None,
            target_entity: None,
        },
        queue: false,
    }
}

/// A world with `BLUE`'s completed structure of analogue `name` at cell (30, 30), no resources,
/// and the index of its Salvage ability.
fn salvage_world(seed: u64, name: &str) -> Result<(SimWorld, EntityId, u8), Box<dyn Error>> {
    let mut world = world(seed)?;
    let arch = row_any(&world, name)?;
    let index = salvage_index(&arch)?;
    let structure = world.spawn_structure(arch.unit_type_id, BLUE, 30, 30)?;
    for slot in sim_types::PlayerSlot::ALL.into_iter().take(2) {
        world.player_resources[slot].minerals = 0;
        world.player_resources[slot].gas = 0;
    }
    step(&mut world, Vec::new())?;
    Ok((world, structure, index))
}

/// P-1 (D-1, G5, G8; Q0216 U-37 (b)): a Bunker analogue with no cargo salvages for 89 ticks, the
/// command's tick counted, is then removed, and its owner gains 75 minerals; a Sensor Tower
/// analogue gains 75 minerals and 38 gas (37.5 rounded half up).
#[test]
fn salvage_removes_and_refunds() -> TestResult {
    for (name, refund) in [("Bunker", [75, 0]), ("Sensor Tower", [75, 38])] {
        let (mut world, structure, index) = salvage_world(61, name)?;
        step(&mut world, vec![cast_by(BLUE, structure, index)])?;
        assert_eq!(
            world.entities[&structure].salvage_remaining_ticks, 88,
            "{name}: the command's tick counts"
        );
        run(&mut world, 87)?;
        assert!(
            world.entities.contains_key(&structure),
            "{name}: still there"
        );
        assert_eq!(world.entities[&structure].salvage_remaining_ticks, 1);
        assert_eq!(
            minerals_and_gas(&world, BLUE),
            (0, 0),
            "{name}: nothing yet"
        );
        step(&mut world, Vec::new())?;
        assert!(
            !world.entities.contains_key(&structure),
            "{name}: removed on the 89th tick"
        );
        assert_eq!(
            minerals_and_gas(&world, BLUE),
            (refund[0], refund[1]),
            "{name}: refund"
        );
        let records = world.salvages();
        assert_eq!(records.len(), 1, "{name}: one record");
        assert_eq!(
            (records[0].entity, records[0].player, records[0].refund),
            (structure, BLUE, refund)
        );
        step(&mut world, Vec::new())?;
        assert!(world.salvages().is_empty(), "records last one tick");
        assert_eq!(minerals_and_gas(&world, BLUE), (refund[0], refund[1]));
    }
    Ok(())
}

/// P-2 (D-1, G3, G4): Salvage is refused with a passenger aboard (`CarrierOccupied`), for a
/// foundation, for another player's structure, and while a salvage runs.
#[test]
fn salvage_admission() -> TestResult {
    // Occupied.
    let (mut world, bunker, index) = salvage_world(62, "Bunker")?;
    let marine = world.spawn_unit(type_of(&world, "Marine")?, BLUE, at(31.5, 27.0))?;
    world.try_load_unit_into_transport(marine, bunker)?;
    step(&mut world, vec![cast_by(BLUE, bunker, index)])?;
    assert_eq!(
        last_game_outcome(&world),
        Some(Err(GameCommandError::CarrierOccupied(bunker)))
    );
    assert_eq!(world.entities[&bunker].salvage_remaining_ticks, 0);

    // Another player's.
    let (mut world, bunker, index) = salvage_world(63, "Bunker")?;
    step(&mut world, vec![cast_by(RED, bunker, index)])?;
    assert_eq!(
        world.entities[&bunker].salvage_remaining_ticks, 0,
        "RED's order"
    );

    // While one runs.
    step(&mut world, vec![cast_by(BLUE, bunker, index)])?;
    let running = world.entities[&bunker].salvage_remaining_ticks;
    assert_eq!(running, 88);
    step(&mut world, vec![cast_by(BLUE, bunker, index)])?;
    assert_eq!(
        last_game_outcome(&world),
        Some(Err(GameCommandError::Salvaging(bunker)))
    );
    assert_eq!(
        world.entities[&bunker].salvage_remaining_ticks,
        running - 1,
        "not restarted"
    );

    // A foundation.
    let mut world = rich_world(64)?;
    let bunker_type = type_of(&world, "Bunker")?;
    let barracks_type = type_of(&world, "Barracks")?;
    world.spawn_structure(barracks_type, BLUE, 10, 10)?;
    let scv = world.spawn_unit(type_of(&world, "SCV")?, BLUE, at(28.0, 28.0))?;
    step(
        &mut world,
        vec![order(
            scv,
            UnitOrder::Build {
                structure_type: bunker_type,
                cell_x: 30,
                cell_y: 30,
            },
            false,
        )],
    )?;
    let mut foundation = None;
    for _ in 0..120 {
        step(&mut world, Vec::new())?;
        foundation = of_type(&world, bunker_type).first().copied();
        if foundation.is_some() {
            break;
        }
    }
    let foundation = foundation.ok_or("the Bunker's foundation is laid")?;
    assert!(world.entities[&foundation].construction.is_some());
    let index = salvage_index(world.catalog.get(bunker_type)?)?;
    step(&mut world, vec![cast_by(BLUE, foundation, index)])?;
    assert_eq!(
        world.entities[&foundation].salvage_remaining_ticks, 0,
        "a foundation does not salvage"
    );
    Ok(())
}

/// P-3 (D-1, G5): a salvaging Bunker analogue takes no order (Set Rally, Unload All, Load All,
/// a second Salvage: `Salvaging`), a unit's Load into it is refused, and nobody boards it.
#[test]
fn salvaging_structure_is_inert() -> TestResult {
    let (mut world, bunker, index) = salvage_world(65, "Bunker")?;
    let marine = world.spawn_unit(type_of(&world, "Marine")?, BLUE, at(31.5, 27.0))?;
    step(&mut world, vec![cast_by(BLUE, bunker, index)])?;
    assert!(world.entities[&bunker].is_salvaging());
    for refused in [
        UnitOrder::SetRally {
            target: sim_types::RallyTarget::Point(at(20.5, 20.5)),
            slot: None,
        },
        UnitOrder::UnloadAll,
        UnitOrder::LoadAll,
        UnitOrder::CastAbility {
            ability_index: index,
            target_pos: None,
            target_entity: None,
        },
    ] {
        step(&mut world, vec![order(bunker, refused.clone(), false)])?;
        assert_eq!(
            last_game_outcome(&world),
            Some(Err(GameCommandError::Salvaging(bunker))),
            "{refused:?}"
        );
    }
    assert!(world.entities[&bunker].rallies.is_empty(), "no rally set");
    step(
        &mut world,
        vec![order(marine, UnitOrder::Load { carrier: bunker }, false)],
    )?;
    assert_eq!(
        last_game_outcome(&world),
        Some(Err(GameCommandError::Salvaging(bunker)))
    );
    assert!(
        world.try_load_unit_into_transport(marine, bunker).is_err(),
        "nobody boards"
    );
    assert!(world.entities[&bunker].is_salvaging(), "still salvaging");
    Ok(())
}

/// P-4 (D-1, G6; Q0216 U-38): a strike that lands on a salvaging Bunker analogue, armour
/// mitigated, ends the salvage with no refund; the structure stays, and a later Salvage starts
/// afresh with its whole duration.
#[test]
fn damage_ends_salvage() -> TestResult {
    let (mut world, bunker, index) = salvage_world(66, "Bunker")?;
    step(&mut world, vec![cast_by(BLUE, bunker, index)])?;
    let foe = world.spawn_unit(type_of(&world, "Marine")?, RED, at(31.5, 36.0))?;
    let full = world.entities[&bunker].hp;
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: RED,
            entities: vec![foe],
            order: UnitOrder::AttackTarget {
                target: bunker,
                origin: sim_types::AttackOrigin::Explicit,
            },
            queue: false,
        }],
    )?;
    let mut struck = false;
    for _ in 0..80 {
        if world.entities[&bunker].hp < full {
            struck = true;
            break;
        }
        step(&mut world, Vec::new())?;
    }
    assert!(struck, "the Marine analogue strikes the Bunker analogue");
    assert_eq!(
        world.entities[&bunker].salvage_remaining_ticks, 0,
        "the strike ends it"
    );
    // The Marine analogue dies and is reaped, so nothing strikes the later salvage.
    world.entities.get_mut(&foe).ok_or("the foe")?.hp = SimScalar::ZERO;
    run(&mut world, 100)?;
    assert!(world.entities.contains_key(&bunker), "the structure stays");
    assert_eq!(minerals_and_gas(&world, BLUE), (0, 0), "no refund");
    step(&mut world, vec![cast_by(BLUE, bunker, index)])?;
    assert_eq!(
        world.entities[&bunker].salvage_remaining_ticks, 88,
        "a later salvage starts afresh"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// WP6: battle movers I (D-6 glide, D-8 foundation armour, D-9 Abduct's plane).
// ---------------------------------------------------------------------------------------------

/// The length of `unit`'s own motion last tick, world units per tick.
fn own_speed(world: &SimWorld, unit: EntityId) -> f64 {
    let velocity = world.entities[&unit].own_velocity;
    f64::from(velocity.length().to_f32())
}

/// P-12 (D-6, M8, Q0216 U-44): an Observer analogue at full speed ordered into Surveillance Mode
/// keeps moving, its speed falling by its deceleration each tick, and is at rest before the
/// channel ends; a Siege Tank analogue's switch still stops it at once.
#[test]
fn glide_into_mode() -> TestResult {
    let mut world = world(71)?;
    let (unit, index) = spawn(&mut world, "Observer")?;
    let arch = world
        .catalog
        .get(world.entities[&unit].unit_type_id)?
        .clone();
    let deceleration = f64::from(arch.default_locomotion().deceleration.to_f32());
    step(
        &mut world,
        vec![order(
            unit,
            UnitOrder::Move {
                target: at(62.0, 32.0),
            },
            false,
        )],
    )?;
    run(&mut world, 40)?;
    let full = own_speed(&world, unit);
    assert!(full > 0.0, "the Observer analogue moves");
    let start = world.entities[&unit].position;
    step(&mut world, vec![switch(unit, index, ModeDirection::Enter)])?;
    assert!(
        world.entities[&unit].channeling_remaining_ticks > 0,
        "the channel runs"
    );
    let mut speeds = vec![own_speed(&world, unit)];
    while world.entities[&unit].channeling_remaining_ticks > 0 {
        step(&mut world, Vec::new())?;
        speeds.push(own_speed(&world, unit));
    }
    assert!(
        (full - speeds[0] - deceleration).abs() < 1e-3,
        "the first channel tick loses one deceleration: {full} -> {}",
        speeds[0]
    );
    for pair in speeds.windows(2) {
        assert!(
            pair[1] <= pair[0] + 1e-9,
            "the speed never grows: {speeds:?}"
        );
    }
    assert_eq!(
        speeds.last().copied(),
        Some(0.0),
        "at rest by the channel's end"
    );
    assert!(
        world.entities[&unit].position.distance(start) > SimScalar::ZERO,
        "it coasted"
    );

    let mut world = self::world(72)?;
    let (tank, tank_index) = spawn(&mut world, "Siege Tank")?;
    step(
        &mut world,
        vec![order(
            tank,
            UnitOrder::Move {
                target: at(62.0, 32.0),
            },
            false,
        )],
    )?;
    run(&mut world, 30)?;
    assert!(own_speed(&world, tank) > 0.0);
    step(
        &mut world,
        vec![switch(tank, tank_index, ModeDirection::Enter)],
    )?;
    assert_eq!(
        world.entities[&tank].velocity,
        SimVec2::ZERO,
        "the tank stops at once"
    );
    step(&mut world, Vec::new())?;
    assert_eq!(own_speed(&world, tank), 0.0);
    Ok(())
}

/// A Viper analogue for `BLUE` at `position` with full energy, and its Abduct's index.
fn viper(world: &mut SimWorld, position: SimVec2) -> Result<(EntityId, u8), Box<dyn Error>> {
    let arch = row_any(world, "Viper")?;
    let caster = world.spawn_unit(arch.unit_type_id, BLUE, position)?;
    if let Some(entity) = world.entities.get_mut(&caster) {
        entity.energy = arch.max_energy;
    }
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == "Abduct")
        .ok_or("Abduct")?;
    Ok((caster, u8::try_from(index)?))
}

/// Casts Abduct from `caster` on `target` once both are seen, and steps until the target is
/// abducted (its orders cancelled at contact).
fn abduct(world: &mut SimWorld, caster: EntityId, index: u8, target: EntityId) -> TestResult {
    assert!(
        world.execute_ability(caster, index, None, Some(target)),
        "Abduct admitted"
    );
    let abducted = world
        .catalog
        .spells()
        .status_id("abducted")
        .ok_or("the abducted status")?;
    for _ in 0..40 {
        step(world, Vec::new())?;
        if world.effects().has_status(target, abducted) {
            return Ok(());
        }
    }
    Err("the tentacle lands within 40 ticks".into())
}

/// P-13 (D-9, Y1–Y5, Q0216 U-42): an air Viking analogue abducted while it lands finishes the
/// landing, then takes off, ending in the air; a settled air Viking analogue gets no order; a
/// Siege Tank analogue abducted mid-siege is left to finish its siege (control-spells D-8).
#[test]
fn abduct_restores_plane() -> TestResult {
    let mut world = world(73)?;
    let (viking_arch, viking_index) = row(&world, "Viking")?;
    let viking = world.spawn_unit(viking_arch.unit_type_id, RED, at(30.0, 32.0))?;
    let (caster, abduct_index) = viper(&mut world, at(25.0, 32.0))?;
    run(&mut world, 2)?;
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: RED,
            entities: vec![viking],
            order: UnitOrder::SwitchMode {
                ability_index: viking_index,
                direction: ModeDirection::Enter,
                target: None,
            },
            queue: false,
        }],
    )?;
    assert!(
        world.entities[&viking].channeling_remaining_ticks > 0,
        "the Viking analogue lands"
    );
    abduct(&mut world, caster, abduct_index, viking)?;
    assert_eq!(
        world.entities[&viking].order_queue.front(),
        Some(&UnitOrder::SwitchMode {
            ability_index: viking_index,
            direction: ModeDirection::Leave,
            target: None,
        }),
        "ordered back to the air behind the landing"
    );
    for _ in 0..200 {
        step(&mut world, Vec::new())?;
        let entity = &world.entities[&viking];
        if entity.active_mode.is_none()
            && entity.channeling_remaining_ticks == 0
            && entity.order_queue.is_empty()
        {
            break;
        }
    }
    let entity = &world.entities[&viking];
    assert!(
        entity.active_mode.is_none() && entity.channeling_remaining_ticks == 0,
        "it ends in the air: {:?}",
        entity.active_mode
    );

    // A settled air Viking analogue.
    let mut world = self::world(74)?;
    let viking = world.spawn_unit(viking_arch.unit_type_id, RED, at(30.0, 32.0))?;
    let (caster, abduct_index) = viper(&mut world, at(25.0, 32.0))?;
    run(&mut world, 2)?;
    abduct(&mut world, caster, abduct_index, viking)?;
    assert!(
        world.entities[&viking].order_queue.is_empty(),
        "no order to a settled Viking"
    );

    // A Siege Tank analogue mid-siege.
    let mut world = self::world(75)?;
    let (tank_arch, tank_index) = row(&world, "Siege Tank")?;
    let tank = world.spawn_unit(tank_arch.unit_type_id, RED, at(30.0, 32.0))?;
    let (caster, abduct_index) = viper(&mut world, at(25.0, 32.0))?;
    run(&mut world, 2)?;
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: RED,
            entities: vec![tank],
            order: UnitOrder::SwitchMode {
                ability_index: tank_index,
                direction: ModeDirection::Enter,
                target: None,
            },
            queue: false,
        }],
    )?;
    assert!(
        world.entities[&tank].channeling_remaining_ticks > 0,
        "the tank sieges"
    );
    abduct(&mut world, caster, abduct_index, tank)?;
    assert!(
        world.entities[&tank].order_queue.is_empty(),
        "a tank's modes keep its plane: no order"
    );
    Ok(())
}

/// The life `unit` loses to one strike of a `RED` Marine analogue standing south of it.
fn marine_strike(
    world: &mut SimWorld,
    target: EntityId,
    from: SimVec2,
) -> Result<f64, Box<dyn Error>> {
    let marine = world.spawn_unit(type_of(world, "Marine")?, RED, from)?;
    step(
        world,
        vec![PlayerCommand {
            player_id: RED,
            entities: vec![marine],
            order: UnitOrder::AttackTarget {
                target,
                origin: sim_types::AttackOrigin::Explicit,
            },
            queue: false,
        }],
    )?;
    for _ in 0..80 {
        let before = life(world, target);
        step(world, Vec::new())?;
        let lost = before - life(world, target);
        if lost > 1e-6 {
            world.entities.get_mut(&marine).ok_or("the Marine")?.hp = SimScalar::ZERO;
            step(world, Vec::new())?;
            return Ok(lost);
        }
    }
    Err("the Marine analogue strikes within 80 ticks".into())
}

/// P-18 (D-8, R1, Q0216 U-43): a Barracks analogue's foundation (armour 1) takes a Marine
/// analogue's 6 whole while under construction, its owner's armour upgrade researched; the
/// completed Barracks analogue takes 6 − 1 − the upgrade's armour.
#[test]
fn foundation_armor() -> TestResult {
    let mut world = rich_world(76)?;
    let barracks_type = type_of(&world, "Barracks")?;
    // Neosteel Armor's analogue: structure armour +2, a per-row stat modifier.
    world.research_upgrade(BLUE, "neosteel_armor")?;
    let slug = world.catalog.get(barracks_type)?.slug.clone();
    let upgrade_armor = world.player_upgrades[sim_types::PlayerSlot::ALL[0]]
        .unit_stat_modifiers
        .get(&slug)
        .map_or(0.0, |modifier| f64::from(modifier.armor_delta.to_f32()));
    assert!(
        upgrade_armor > 0.0,
        "the upgrade raises the Barracks analogue's armour"
    );
    world.spawn_structure(type_of(&world, "Command Center")?, BLUE, 4, 4)?;
    let scv = world.spawn_unit(type_of(&world, "SCV")?, BLUE, at(28.0, 28.0))?;
    step(
        &mut world,
        vec![order(
            scv,
            UnitOrder::Build {
                structure_type: barracks_type,
                cell_x: 30,
                cell_y: 30,
            },
            false,
        )],
    )?;
    let mut foundation = None;
    for _ in 0..120 {
        step(&mut world, Vec::new())?;
        foundation = of_type(&world, barracks_type).first().copied();
        if foundation.is_some() {
            break;
        }
    }
    let foundation = foundation.ok_or("the Barracks analogue's foundation is laid")?;
    // The builder leaves, so the foundation's life stands still between strikes.
    world.entities.get_mut(&scv).ok_or("the SCV")?.hp = SimScalar::ZERO;
    step(&mut world, Vec::new())?;
    assert!(world.entities[&foundation].construction.is_some());
    let lost = marine_strike(&mut world, foundation, at(31.5, 37.0))?;
    assert!((lost - 6.0).abs() < 1e-3, "no armour while built: {lost}");

    let completed = world.spawn_structure(barracks_type, BLUE, 40, 10)?;
    let lost = marine_strike(&mut world, completed, at(41.5, 17.0))?;
    assert!(
        (lost - (6.0 - 1.0 - upgrade_armor)).abs() < 1e-3,
        "armour 1 + the upgrade's: {lost}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// WP7: the death burst on the shipped row (D-3, B-361).
// ---------------------------------------------------------------------------------------------

/// P-7 (D-3, E3, E4): on the shipped Baneling analogue, a Baneling killed by a Marine analogue
/// bursts once where it died (a depot beside it loses the structure strike, 80, once); one that
/// attacked bursts once (its target loses 16 + 19); one killed inside an Overlord transport
/// analogue does not burst.
#[test]
fn death_burst_once() -> TestResult {
    // Killed by a Marine analogue, holding position beside a depot it does not attack.
    let mut world = world(81)?;
    let baneling_type = type_of(&world, "Baneling")?;
    let depot = world.spawn_structure(type_of(&world, "Supply Depot")?, BLUE, 40, 38)?;
    let baneling = world.spawn_unit(baneling_type, RED, at(41.0, 41.0))?;
    world
        .entities
        .get_mut(&baneling)
        .ok_or("the Baneling")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    let marine = world.spawn_unit(type_of(&world, "Marine")?, BLUE, at(41.0, 46.0))?;
    world
        .entities
        .get_mut(&marine)
        .ok_or("the Marine")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    let depot_life = life(&world, depot);
    for _ in 0..200 {
        if !world.entities.contains_key(&baneling) {
            break;
        }
        step(&mut world, Vec::new())?;
    }
    assert!(
        !world.entities.contains_key(&baneling),
        "the Marine kills it"
    );
    assert!(
        (depot_life - life(&world, depot) - 80.0).abs() < 1e-3,
        "one burst strikes the depot: {} -> {}",
        depot_life,
        life(&world, depot)
    );
    run(&mut world, 5)?;
    assert!(
        (depot_life - life(&world, depot) - 80.0).abs() < 1e-3,
        "only one"
    );

    // An attack is its only burst.
    let mut world = self::world(82)?;
    let baneling = world.spawn_unit(baneling_type, BLUE, at(40.0, 40.0))?;
    let target = world.spawn_unit(type_of(&world, "Marine")?, RED, at(40.8, 40.0))?;
    let before = life(&world, target);
    for _ in 0..40 {
        if !world.entities.contains_key(&baneling) {
            break;
        }
        step(&mut world, Vec::new())?;
    }
    assert!(
        !world.entities.contains_key(&baneling),
        "the Baneling attacked"
    );
    let lost = before
        - world
            .entities
            .get(&target)
            .map_or(0.0, |m| f64::from(m.hp.to_f32()));
    assert!((lost - 35.0).abs() < 1e-3, "one burst: {lost}");

    // Killed inside an Overlord transport analogue.
    let mut world = self::world(83)?;
    let overlord_arch = world
        .catalog
        .archetypes()
        .filter(|arch| {
            analogue(arch) == "Overlord Transport" && arch.capabilities.transport.is_some()
        })
        .min_by_key(|arch| arch.unit_type_id)
        .cloned();
    let Some(overlord_arch) = overlord_arch else {
        return Err("an Overlord analogue that transports".into());
    };
    let overlord = world.spawn_unit(overlord_arch.unit_type_id, BLUE, at(30.0, 30.0))?;
    let baneling = world.spawn_unit(baneling_type, BLUE, at(30.0, 31.0))?;
    let foe = world.spawn_unit(type_of(&world, "Zergling")?, RED, at(30.5, 30.0))?;
    world.try_load_unit_into_transport(baneling, overlord)?;
    let foe_life = life(&world, foe);
    world.entities.get_mut(&baneling).ok_or("the Baneling")?.hp = SimScalar::ZERO;
    step(&mut world, Vec::new())?;
    assert!(!world.entities.contains_key(&baneling), "reaped");
    assert!(
        world
            .entities
            .get(&foe)
            .is_some_and(|z| (life(&world, foe) - foe_life).abs() < 1e-6 && z.is_alive()),
        "a hidden Baneling does not burst"
    );
    Ok(())
}
