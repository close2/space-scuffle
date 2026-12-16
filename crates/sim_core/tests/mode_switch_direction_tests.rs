//! Directional mode switches through the public tick (plan
//! `2026-12-08-liberator-defender-viking-landing` D-1, §7 P-1 to P-6; B-95).
//!
//! `StarCraft` II 5.0.14 gives each direction of a morph its own ability, so a unit can only
//! use the switch of the stance it is in: a queued second "enter" is refused when it comes up,
//! and the next order runs. These tests drive a scratch archetype cloned from a shipped mobile
//! ground unit and granted a mobile mode, so no rule here names a unit, and check the order's
//! admission, queueing, channels, refusals and the scenario switch.

use sim_core::economy::GameCommandError;
use sim_core::world::mode_switch::ModeRejection;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, EntityId, ModeDirection, MoverType,
    PlayerCommand, PlayerId, SimScalar, SimVec2, StanceOrders, Tick, TickBundle, UnitModeSpec,
    UnitOrder, UnitTypeId,
};
use std::error::Error;
use std::path::Path;

type TestResult = Result<(), Box<dyn Error>>;

/// Ticks of the scratch mode's entering channel.
const ENTER_TICKS: u16 = 5;
/// Ticks of the scratch mode's leaving channel.
const LEAVE_TICKS: u16 = 7;
/// Name of the scratch mode.
const MODE: &str = "scratch_stance";

/// A flat 40 × 40 world with one scratch unit of player 0 at (10, 16) whose archetype (a shipped
/// mobile armed ground unit without modes) has gained a mobile mode switched by ability 0.
fn scratch_world(seed: u64) -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, seed);
    let kind = mobile_ground_kind(&world)?;
    let arch = world.catalog.get_mut(kind)?;
    arch.modes = vec![UnitModeSpec {
        mode_name: MODE.to_owned(),
        cast_ticks: ENTER_TICKS,
        leave_cast_ticks: LEAVE_TICKS,
        cast_random_delay_max_ticks: SimScalar::ZERO,
        leave_random_delay_max_ticks: SimScalar::ZERO,
        is_immobile: false,
        unpushable: false,
        is_cloaked: false,
        burrowed: false,
        collision_class: None,
        sight_radius_override: None,
        detection_radius_override: None,
        ground_weapon_override: None,
        air_weapon_override: None,
        zone: None,
        locomotion: None,
        landing: None,
        scan_range_override: None,
        energy_cost_per_second: SimScalar::ZERO,
        orders: StanceOrders::ALL,
        abilities: sim_types::StanceAbilities::All,
        hp_regen_per_tick: None,
        interruptible_enter: false,
        interruptible_leave: false,
        glides_to_rest: false,
        collide_ticks: None,
        leave_collide_ticks: None,
        auto_leave: None,
        footprint: None,
        footprint_ticks: None,
    }];
    arch.abilities = vec![AbilitySpec {
        name: "Scratch Stance".to_owned(),
        target_kind: AbilityTargetKind::ToggleMode,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: SimScalar::ZERO,
        effect: AbilityEffectSpec::SwitchMode {
            mode_name: MODE.to_owned(),
        },
        leave_name: Some("Scratch Default".to_owned()),
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::ZERO,
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    }];
    let unit = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(10, 16))?;
    Ok((world, unit))
}

/// The first shipped archetype, by id, that walks on the ground, has no mode and no ability.
fn mobile_ground_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && !arch.is_immobile_by_default()
                && arch.modes.is_empty()
                && arch.abilities.is_empty()
                && arch.capabilities.harvester.is_none()
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "a mobile ground unit without modes".into())
}

/// The switch of ability 0 in `direction`.
fn switch(direction: ModeDirection) -> UnitOrder {
    UnitOrder::SwitchMode {
        ability_index: 0,
        direction,
        target: None,
    }
}

/// Steps `world` once with `orders` from player 0 to `unit`, each with its Shift flag.
fn step(world: &mut SimWorld, unit: EntityId, orders: &[(UnitOrder, bool)]) {
    let commands = orders
        .iter()
        .map(|(order, queue)| PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![unit],
            order: order.clone(),
            queue: *queue,
        })
        .collect();
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

/// Steps `world` `ticks` times without commands.
fn run(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }
}

/// Steps until `unit` channels nothing and is in `mode` (`None` the default stance); fails after
/// 200 ticks.
fn settle_in(world: &mut SimWorld, unit: EntityId, mode: Option<&str>) -> TestResult {
    for _ in 0..200 {
        let entity = &world.entities[&unit];
        if entity.channeling_remaining_ticks == 0 && entity.active_mode.as_deref() == mode {
            return Ok(());
        }
        run(world, 1);
    }
    Err(format!("the unit never settled in {mode:?}").into())
}

/// Whether the queue of `unit` holds a mode switch.
fn queues_a_switch(world: &SimWorld, unit: EntityId) -> bool {
    world.entities[&unit]
        .order_queue
        .iter()
        .any(|order| matches!(order, UnitOrder::SwitchMode { .. }))
}

/// P-1 (B-95): Move, then Shift Enter, Enter and Move. The first Enter channels and enters; the
/// second is refused when it reaches the front, and the Move behind it runs on that tick; the
/// unit ends in the mode, at the second Move's point.
#[test]
fn a_second_queued_enter_is_refused() -> TestResult {
    for rotation in [0, 1, 7] {
        let (mut world, unit) = scratch_world(3)?;
        world.set_movement_order_rotation(rotation);
        let first = SimVec2::from_i32(13, 16);
        let last = SimVec2::from_i32(13, 20);
        step(
            &mut world,
            unit,
            &[
                (UnitOrder::Move { target: first }, false),
                (switch(ModeDirection::Enter), true),
                (switch(ModeDirection::Enter), true),
                (UnitOrder::Move { target: last }, true),
            ],
        );
        assert_eq!(world.entities[&unit].order_queue.len(), 4);
        let mut channel_ticks = 0;
        let mut dropped_on = None;
        for tick in 0..300 {
            let before = world.entities[&unit].position;
            let had_switch = queues_a_switch(&world, unit);
            run(&mut world, 1);
            let entity = &world.entities[&unit];
            if entity.channeling_remaining_ticks > 0 {
                channel_ticks += 1;
            }
            if had_switch && !queues_a_switch(&world, unit) {
                dropped_on = Some(tick);
                assert_eq!(entity.active_mode.as_deref(), Some(MODE), "in the mode");
                assert!(
                    matches!(entity.order_queue.front(), Some(UnitOrder::Move { .. })),
                    "the Move behind the refused switch is next"
                );
                assert_ne!(entity.position, before, "the Move runs on the same tick");
            }
            if entity.order_queue.is_empty() && dropped_on.is_some() {
                break;
            }
        }
        assert!(dropped_on.is_some(), "the second switch was dropped");
        // The queued switch is cast in the movement phase, after that tick's upkeep, so the
        // channel is seen on exactly its authored number of ticks.
        assert_eq!(
            channel_ticks,
            u32::from(ENTER_TICKS),
            "one entering channel"
        );
        let entity = &world.entities[&unit];
        assert_eq!(entity.active_mode.as_deref(), Some(MODE));
        assert!(entity.order_queue.is_empty());
        assert_eq!(world.diagnostics(), []);
    }
    Ok(())
}

/// P-2: Enter, then Shift Leave: in, then out, two channels, each of its authored length.
#[test]
fn enter_then_leave_runs_both() -> TestResult {
    let (mut world, unit) = scratch_world(4)?;
    step(
        &mut world,
        unit,
        &[
            (switch(ModeDirection::Enter), false),
            (switch(ModeDirection::Leave), true),
        ],
    );
    // Ticks counted from the command's tick: the switch is cast in the command phase, so its
    // channel's first update is that tick's upkeep, and the stance applies on the tick of its
    // last update. The queued Leave reaches the front on that same tick.
    let (mut entered, mut left) = (None, None);
    for tick in 1..100_u32 {
        let entity = &world.entities[&unit];
        if entered.is_none() && entity.active_mode.is_some() {
            entered = Some(tick);
            assert!(
                entity.channeling_remaining_ticks > 0,
                "the Leave starts on the tick the mode applies"
            );
        }
        if entered.is_some() && entity.active_mode.is_none() {
            left = Some(tick);
            break;
        }
        run(&mut world, 1);
    }
    let entered = entered.ok_or("the unit entered")?;
    let left = left.ok_or("the unit left")?;
    assert_eq!(entered, u32::from(ENTER_TICKS), "the entering channel");
    assert_eq!(
        left - entered,
        u32::from(LEAVE_TICKS),
        "the leaving channel"
    );
    assert_eq!(world.entities[&unit].active_mode, None, "back in default");
    Ok(())
}

/// P-3: a non-queued Enter on a unit settled in the mode, and a Leave on one in the default
/// stance, are refused: the world is checksum-equal to one stepped without the command, and
/// the command's outcome names the refusal.
#[test]
fn a_satisfied_switch_changes_nothing() -> TestResult {
    for (direction, enter_first) in [(ModeDirection::Leave, false), (ModeDirection::Enter, true)] {
        let prepared = || -> Result<(SimWorld, EntityId), Box<dyn Error>> {
            let (mut world, unit) = scratch_world(5)?;
            if enter_first {
                step(&mut world, unit, &[(switch(ModeDirection::Enter), false)]);
                settle_in(&mut world, unit, Some(MODE))?;
            }
            Ok((world, unit))
        };
        let (mut control, _) = prepared()?;
        run(&mut control, 1);
        let (mut world, unit) = prepared()?;
        step(&mut world, unit, &[(switch(direction), false)]);
        assert_eq!(world.compute_checksum(), control.compute_checksum());
        assert_eq!(
            world
                .game_command_outcomes()
                .iter()
                .map(|outcome| outcome.result.clone())
                .collect::<Vec<_>>(),
            [Err(GameCommandError::ModeSwitch(
                ModeRejection::StanceRefuses
            ))]
        );
    }
    Ok(())
}

/// P-4: an Enter given during a running Leave channel waits for the channel and then enters.
#[test]
fn enter_during_leave_waits_and_enters() -> TestResult {
    let (mut world, unit) = scratch_world(6)?;
    step(&mut world, unit, &[(switch(ModeDirection::Enter), false)]);
    settle_in(&mut world, unit, Some(MODE))?;
    step(&mut world, unit, &[(switch(ModeDirection::Leave), false)]);
    run(&mut world, 2);
    assert!(world.entities[&unit].channeling_remaining_ticks > 0);
    step(&mut world, unit, &[(switch(ModeDirection::Enter), false)]);
    assert!(
        queues_a_switch(&world, unit),
        "the Enter waits for the channel"
    );
    let mut left = false;
    for _ in 0..100 {
        run(&mut world, 1);
        let entity = &world.entities[&unit];
        if entity.active_mode.is_none() {
            left = true;
            assert!(
                entity.channeling_remaining_ticks > 0,
                "the Enter starts on the tick the Leave ends"
            );
        }
        if left && entity.channeling_remaining_ticks == 0 {
            break;
        }
    }
    let entity = &world.entities[&unit];
    assert!(left, "the unit left the mode first");
    assert_eq!(entity.active_mode.as_deref(), Some(MODE), "then entered");
    assert!(entity.order_queue.is_empty());
    Ok(())
}

/// P-5: a `CastAbility` naming a mode toggle is refused with `UseSwitchMode` and changes
/// nothing; `execute_ability` and `would_admit_cast` refuse it too.
#[test]
fn cast_ability_refuses_mode_toggles() -> TestResult {
    let (mut control, _) = scratch_world(7)?;
    run(&mut control, 1);
    let (mut world, unit) = scratch_world(7)?;
    let cast = UnitOrder::CastAbility {
        ability_index: 0,
        target_pos: None,
        target_entity: None,
    };
    step(&mut world, unit, &[(cast, false)]);
    assert_eq!(world.compute_checksum(), control.compute_checksum());
    assert_eq!(
        world
            .game_command_outcomes()
            .iter()
            .map(|outcome| outcome.result.clone())
            .collect::<Vec<_>>(),
        [Err(GameCommandError::ModeSwitch(
            ModeRejection::UseSwitchMode
        ))]
    );
    assert!(!world.would_admit_cast(unit, 0, None, None));
    let before = world.compute_checksum();
    assert!(!world.execute_ability(unit, 0, None, None));
    assert_eq!(world.compute_checksum(), before);
    assert!(world.would_admit_switch(unit, 0, ModeDirection::Enter, None));
    assert!(world.switch_mode(unit, 0, ModeDirection::Enter, None));
    Ok(())
}

/// P-6: the scenario's `EnterModes` gives each unit with a mode switch a `SwitchMode` `Enter`
/// (the showcase's player 0), and no other order of the kind.
#[test]
fn enter_modes_is_directional() -> TestResult {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let world = sim_core::scenario::load_scenario_battle(
        &assets,
        Path::new("scenarios/showcase_effects.ron"),
    )?;
    let mut switches = 0;
    for entity in world.entities.values() {
        for order in &entity.order_queue {
            match order {
                UnitOrder::SwitchMode {
                    direction, target, ..
                } => {
                    assert_eq!(*direction, ModeDirection::Enter);
                    assert_eq!(*target, None);
                    assert_eq!(entity.owner, PlayerId(0));
                    switches += 1;
                }
                UnitOrder::CastAbility { .. } => {
                    return Err("a scenario switch is ordered as a cast".into());
                }
                _ => {}
            }
        }
    }
    assert!(switches > 0, "the showcase switches modes");
    Ok(())
}
