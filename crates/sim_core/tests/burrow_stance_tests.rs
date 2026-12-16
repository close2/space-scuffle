//! # Integration Test: what a burrowed stance changes (plan `2026-12-08-zerg-burrow` WP1)
//!
//! `StarCraft` II 5.0.14 morphs a burrowing unit into a unit type of its own (`RoachBurrowed`,
//! `DroneBurrowed`, …): it carries no weapon, sees its own distance, regenerates at its own rate
//! (the Roach's), keeps none of its abilities above ground but its unburrow, cannot be loaded,
//! and a Drone under ground neither harvests nor builds. This codebase models the burrowed form
//! as a mode of the archetype (plan D-0), and these tests prove the stance data of D-1 to D-3
//! and D-9 on a scratch archetype, since no shipped row uses it yet (WP1 is latent):
//!
//! - P-1: a disarmed stance acquires nothing, takes no attack order and is not armed; leaving
//!   the mode restores its weapon.
//! - P-2: a stance sight applies when the burrow's channel ends and ends with the unburrow's; a
//!   sight upgrade adds to it.
//! - P-3: a stance regeneration applies from the burrow channel's end to the unburrow channel's
//!   end, and never beyond full life.
//! - P-4: `StanceAbilities::Only` refuses every other ability for a player cast and for a cast
//!   at the front of the queue, and admits the leave switch and an ability of that mode.
//! - P-12: a burrowed unit, even a mobile one, cannot board a transport (typed refusal); Abduct
//!   unburrows a scratch burrowed unit.
//! - P-13: a burrowing harvester drops its task and keeps its cargo; burrowed, it takes no
//!   harvest or build order (typed refusals); unburrowed, it is idle.
//!
//! # How it fits
//! Worlds come from `sim_fixtures`' shipped catalogs on a flat map; the scratch archetypes are
//! clones of shipped units found by capability (never by slug), registered under free ids and
//! driven through `SimWorld::step`. The Viper and detector analogues of the Abduct test are named
//! by slug, as `abduct_tests.rs` does (charter §3.3 governs production code).

#![allow(clippy::expect_used, clippy::too_many_lines)]

use sim_core::catalog::AcquireLevel;
use sim_core::economy::GameCommandError;
use sim_core::{SimWorld, UnitArchetype, WeaponSpec};
use sim_map::{CliffLevel, GameMap, MapCell, ResourceNode};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AbilityUsage, AttackCommand,
    AttributeBonuses, AttributeFlags, EntityId, ModeDirection, MoverType, PlayerCommand, PlayerId,
    PlayerSlot, ResourceKind, ResourceNodeId, ShapeKind, SimAngle, SimScalar, SimVec2,
    StanceAbilities, StanceOrders, Tick, TickBundle, UnitModeSpec, UnitOrder, UnitTypeId,
    VisibilityState, WeaponVisualKind,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The scratch burrowed mode's name.
const DUG: &str = "burrow_stance_test_dug";
/// Ticks of the scratch burrow and unburrow channels (no random extra).
const ENTER: u16 = 5;
const LEAVE: u16 = 4;
/// Index of the scratch archetype's Burrow switch, its plain targeted ability and its
/// burrowed-only ability.
const BURROW: u8 = 0;
const HOP: u8 = 1;
const DUG_HOP: u8 = 2;

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A 64 × 64 flat world on the shipped catalog.
fn flat_world(seed: u64) -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    sim_fixtures::world(map, seed)
}

/// Steps one tick with `commands`; panics on a diagnostic.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn steps(world: &mut SimWorld, count: u32) {
    for _ in 0..count {
        step_with(world, Vec::new());
    }
}

fn command(player: PlayerId, entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities,
        order,
        queue: false,
    }
}

/// The result of the last game command admitted on the last tick.
fn last_outcome(world: &SimWorld) -> Result<(), GameCommandError> {
    world
        .game_command_outcomes()
        .last()
        .expect("a game command outcome")
        .result
        .clone()
        .map(|_| ())
}

/// A hitscan weapon dealing 10 every 10 ticks at range 6, without random delay.
fn rifle() -> WeaponSpec {
    WeaponSpec {
        key: sim_types::WeaponKey::default(),
        name: "BurrowStanceTestRifle".to_string(),
        visual_kind: WeaponVisualKind::Hitscan,
        target_flags: AttributeFlags::all(),
        acquire_excludes: AttributeFlags::empty(),
        min_range: SimScalar::ZERO,
        max_range: SimScalar::from_num(6),
        range_slop: SimScalar::ONE,
        firing_arc: SimAngle::from_degrees(360),
        acquire_arc: SimAngle::from_degrees(360),
        has_turret: false,
        turret_turn_rate: SimAngle::ZERO,
        turret_idle: sim_types::TurretIdle::Hold,
        allowed_movement: sim_types::AllowedMovement::Stopped,
        stops_without_deceleration: false,
        fires_outside_attack_order: false,
        fires_at_other_targets: false,
        locks_turret_while_firing: false,
        turret_tracks_any_enemy: false,
        base_damage: SimScalar::from_num(10),
        attribute_bonuses: AttributeBonuses::NONE,
        attacks_count: 1,
        first_strike_delay_ticks: 0,
        strike_interval_ticks: 0,
        uneven_strike_intervals: None,
        followup_max_distance: None,
        channeled: false,
        period_ticks: 10,
        damage_point_ticks: 1,
        backswing_ticks: 1,
        random_delay_min: SimScalar::ZERO,
        random_delay_max: SimScalar::ZERO,
        splash: None,
        projectile_speed: None,
        weapon_class: None,
        upgrade_bonus_per_level: SimScalar::ZERO,
        bonus_upgrade_per_level: SimScalar::ZERO,
        target_loss_behavior: sim_types::ProjectileTargetLossBehavior::Fizzle,
        max_projectile_lifetime_ticks: sim_types::DEFAULT_PROJECTILE_LIFETIME_TICKS,
        suicide_on_attack: false,
        structure_strike: None,
        melee: false,
        attack_visibility: sim_types::AttackVisibility::Snapshot,
        missile_validation: sim_types::MissileValidation::default(),
        launch_visibility: sim_types::AttackVisibility::Snapshot,
        missile_movers: Vec::new(),
        magazine_launch: None,
        impact_spawn: None,
        strafe: None,
        bounce: None,
    }
}

/// The burrowed stance of plan D-1 to D-3: disarmed, sight 4, regeneration 0.28 a tick, no
/// ability but its own, hidden and under ground; anchored unless `mobile`.
fn dug_mode(mobile: bool) -> UnitModeSpec {
    UnitModeSpec {
        mode_name: DUG.to_owned(),
        cast_ticks: ENTER,
        leave_cast_ticks: LEAVE,
        cast_random_delay_max_ticks: SimScalar::ZERO,
        leave_random_delay_max_ticks: SimScalar::ZERO,
        is_immobile: !mobile,
        unpushable: !mobile,
        is_cloaked: true,
        burrowed: true,
        collision_class: None,
        sight_radius_override: Some(SimScalar::from_num(4)),
        detection_radius_override: None,
        ground_weapon_override: Some(None),
        air_weapon_override: Some(None),
        zone: None,
        locomotion: None,
        landing: None,
        scan_range_override: None,
        energy_cost_per_second: SimScalar::ZERO,
        orders: StanceOrders {
            stop: mobile,
            hold_position: mobile,
            attack: if mobile {
                AttackCommand::ScanMove
            } else {
                AttackCommand::None
            },
        },
        abilities: StanceAbilities::Only(Vec::new()),
        hp_regen_per_tick: Some(SimScalar::from_f32_lossy(0.28)),
        interruptible_enter: false,
        interruptible_leave: false,
        glides_to_rest: false,
        collide_ticks: None,
        leave_collide_ticks: None,
        auto_leave: None,
        footprint: None,
        footprint_ticks: None,
    }
}

/// The Burrow switch into [`DUG`].
fn burrow_switch() -> AbilitySpec {
    AbilitySpec {
        name: "Burrow".to_owned(),
        target_kind: AbilityTargetKind::ToggleMode,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: SimScalar::ZERO,
        effect: AbilityEffectSpec::SwitchMode {
            mode_name: DUG.to_owned(),
        },
        leave_name: Some("Unburrow".to_owned()),
        cast_backswing_ticks: 0,
        single_caster: false,
        target_filter: None,
        origin: None,
        usage: AbilityUsage::default(),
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
    }
}

/// A shipped point-targeted teleport (Blink's analogue), renamed `name`, usable only in `in_mode`
/// when that is given.
fn hop(world: &SimWorld, name: &str, in_mode: Option<&str>) -> AbilitySpec {
    let mut ability = world
        .catalog
        .archetypes()
        .flat_map(|arch| arch.abilities.iter())
        .find(|ability| matches!(ability.effect, AbilityEffectSpec::BlinkTeleport { .. }))
        .expect("a shipped teleport")
        .clone();
    name.clone_into(&mut ability.name);
    ability.energy_cost = SimScalar::ZERO;
    ability.cooldown_ticks = 0;
    ability.usage.in_mode = in_mode.map(str::to_owned);
    ability
}

fn free_id(world: &SimWorld) -> UnitTypeId {
    (1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| world.catalog.get(*id).is_err())
        .expect("a free unit type id")
}

/// Registers `base` under a free id as `slug`, with life 1000 regenerating 0.01 a tick at once,
/// sight 9, the [`rifle`] as its only weapon, and the burrowed stance (`mobile` or anchored)
/// with its switch and two teleports: one usable anywhere ([`HOP`]), one only burrowed
/// ([`DUG_HOP`]).
fn register_digger(
    world: &mut SimWorld,
    base: UnitArchetype,
    slug: &str,
    mobile: bool,
) -> UnitTypeId {
    let id = free_id(world);
    let mut arch = base;
    arch.unit_type_id = id;
    slug.clone_into(&mut arch.slug);
    slug.clone_into(&mut arch.name);
    arch.acquire_level = AcquireLevel::Offensive;
    arch.weapon = None;
    arch.ground_weapon = Some(rifle());
    arch.air_weapon = None;
    arch.max_hp = SimScalar::from_num(1000);
    arch.hp_regen_per_tick = SimScalar::from_f32_lossy(0.01);
    arch.hp_regen_delay_ticks = 0;
    arch.sight_radius = SimScalar::from_num(9);
    arch.modes = vec![dug_mode(mobile)];
    arch.abilities = vec![
        burrow_switch(),
        hop(world, "Hop", None),
        hop(world, "Dug Hop", Some(DUG)),
    ];
    world.catalog.register(arch);
    id
}

/// A shipped mobile ground unit that is not a harvester, carrier or structure and has no modes.
fn walker(world: &SimWorld) -> UnitArchetype {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.default_locomotion().mover_type == MoverType::Ground
                && arch.default_locomotion().max_speed > SimScalar::ZERO
                && arch.capabilities.harvester.is_none()
                && arch.capabilities.transport.is_none()
                && arch.modes.is_empty()
        })
        .expect("a shipped ground walker")
        .clone()
}

/// A world with one anchored scratch digger of `BLUE` at (20.5, 20.5).
fn digger_world() -> (SimWorld, EntityId) {
    let mut world = flat_world(0xB0_0001);
    let base = walker(&world);
    let kind = register_digger(&mut world, base, "burrow_stance_test_digger", false);
    let id = world
        .spawn_unit(kind, BLUE, at(20.5, 20.5))
        .expect("spawn the digger");
    (world, id)
}

/// Switches `id` in `direction` now and steps until its stance has settled; returns the tick on
/// which the stance applied (the step after which `active_mode` changed).
fn settle(world: &mut SimWorld, id: EntityId, direction: ModeDirection) -> u32 {
    let before = world.entities[&id].active_mode.clone();
    assert!(
        world.switch_mode(id, BURROW, direction, None),
        "{direction:?} admitted"
    );
    (0..40)
        .find_map(|_| {
            let tick = world.current_tick;
            step_with(world, Vec::new());
            (world.entities[&id].active_mode != before).then_some(tick)
        })
        .expect("the stance applies within 40 ticks")
}

/// A passive, unarmed, holding target of `RED` with 1000 life and no regeneration.
fn target(world: &mut SimWorld, pos: SimVec2) -> EntityId {
    let id = free_id(world);
    let mut arch = walker(world);
    arch.unit_type_id = id;
    "burrow_stance_test_target".clone_into(&mut arch.slug);
    arch.name.clone_from(&arch.slug);
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    arch.max_hp = SimScalar::from_num(1000);
    arch.max_shields = SimScalar::ZERO;
    arch.hp_regen_per_tick = SimScalar::ZERO;
    arch.life_armor = SimScalar::ZERO;
    world.catalog.register(arch);
    let unit = world.spawn_unit(id, RED, pos).expect("spawn the target");
    world
        .entities
        .get_mut(&unit)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold");
    unit
}

/// P-1: the catalog rule. Both overrides `Some(None)` disarm the stance; the default stance is
/// armed; neither weapon is chosen in the stance.
#[test]
fn p1_a_stance_that_removes_both_weapons_is_disarmed() {
    let (world, id) = digger_world();
    let arch = world
        .catalog
        .get(world.entities[&id].unit_type_id)
        .expect("registered");
    let stance = arch.get_mode(DUG);
    assert!(arch.stance_armed(None));
    assert!(!arch.stance_armed(stance));
    for plane in [MoverType::Ground, MoverType::CliffWalker, MoverType::Air] {
        assert!(
            arch.stance_weapon_against(stance, plane).is_none(),
            "{plane:?}"
        );
    }
    assert!(arch
        .stance_weapon_against(None, MoverType::Ground)
        .is_some());
}

/// P-1: burrowed, the digger acquires nothing and takes no attack order beside an enemy in its
/// weapon's range; unburrowed again, it attacks it.
#[test]
fn p1_a_disarmed_stance_acquires_nothing_and_leaving_it_restores_the_weapon() {
    let (mut world, id) = digger_world();
    settle(&mut world, id, ModeDirection::Enter);
    let victim = target(&mut world, at(24.5, 20.5));
    let full = world.entities[&victim].hp;
    steps(&mut world, 60);
    assert_eq!(world.entities[&victim].hp, full, "no shot while burrowed");
    assert_eq!(world.entities[&id].current_target, None, "nothing acquired");
    assert!(!world.entities[&id].settled_armed(
        world
            .catalog
            .get(world.entities[&id].unit_type_id)
            .expect("registered")
    ));
    step_with(
        &mut world,
        vec![command(BLUE, vec![id], UnitOrder::attack(victim))],
    );
    assert!(
        !world.entities[&id]
            .order_queue
            .iter()
            .any(|order| matches!(order, UnitOrder::AttackTarget { .. })),
        "the attack order is not taken"
    );
    steps(&mut world, 20);
    assert_eq!(world.entities[&victim].hp, full);
    settle(&mut world, id, ModeDirection::Leave);
    steps(&mut world, 40);
    assert!(
        world.entities[&victim].hp < full,
        "the weapon is back once unburrowed"
    );
}

/// Whether `BLUE` sees the cell `(x, y)` now.
fn sees(world: &SimWorld, x: u32, y: u32) -> bool {
    world.vision_maps[PlayerSlot::ALL[0]].visibility_at(x, y) == VisibilityState::Visible
}

/// P-2: the stance's sight 4 applies on the tick the burrow's stance applies and ends on the
/// tick the unburrow's does; a sight upgrade of 3 adds to it.
#[test]
fn p2_a_stance_sight_follows_the_stance_and_takes_sight_upgrades() {
    let (mut world, id) = digger_world();
    // Six cells east of the unit's cell: within sight 9, beyond sight 4 and within 4 + 3.
    let probe = (26, 20);
    steps(&mut world, 2);
    assert!(sees(&world, probe.0, probe.1), "sight 9 above ground");
    let applied = settle(&mut world, id, ModeDirection::Enter);
    assert_eq!(world.current_tick, applied + 1);
    assert!(
        !sees(&world, probe.0, probe.1),
        "sight 4 from the tick the stance applies"
    );
    let slug = world
        .catalog
        .get(world.entities[&id].unit_type_id)
        .expect("registered")
        .slug
        .clone();
    world
        .player_upgrade_state_mut(BLUE)
        .expect("invariant: BLUE has a slot")
        .unit_stat_modifiers
        .entry(slug)
        .or_default()
        .sight_delta = SimScalar::from_num(3);
    steps(&mut world, 1);
    assert!(
        sees(&world, probe.0, probe.1),
        "the upgrade adds to the stance's sight"
    );
    world
        .player_upgrade_state_mut(BLUE)
        .expect("invariant: BLUE has a slot")
        .unit_stat_modifiers
        .clear();
    steps(&mut world, 1);
    assert!(!sees(&world, probe.0, probe.1));
    let left = settle(&mut world, id, ModeDirection::Leave);
    assert_eq!(world.current_tick, left + 1);
    assert!(
        sees(&world, probe.0, probe.1),
        "the archetype's sight from the tick the unburrow applies"
    );
}

/// P-3: the stance's rate applies from the tick the burrow's stance applies to the tick before
/// the unburrow's applies, the archetype's at every other tick (the channels included), and
/// life never exceeds its maximum.
#[test]
fn p3_a_stance_regeneration_runs_from_the_burrow_to_the_unburrow() {
    let (mut world, id) = digger_world();
    let (own, burrowed) = (
        SimScalar::from_f32_lossy(0.01),
        SimScalar::from_f32_lossy(0.28),
    );
    world.entities.get_mut(&id).expect("spawned").hp = SimScalar::from_num(500);
    let mut gains = Vec::new();
    let record = |world: &mut SimWorld, ticks: u32, gains: &mut Vec<(SimScalar, bool)>| {
        for _ in 0..ticks {
            let before = world.entities[&id].hp;
            step_with(world, Vec::new());
            let entity = &world.entities[&id];
            gains.push((entity.hp - before, entity.active_mode.is_some()));
        }
    };
    record(&mut world, 3, &mut gains);
    assert!(world.switch_mode(id, BURROW, ModeDirection::Enter, None));
    record(&mut world, u32::from(ENTER) + 10, &mut gains);
    assert!(world.switch_mode(id, BURROW, ModeDirection::Leave, None));
    record(&mut world, u32::from(LEAVE) + 10, &mut gains);
    let burrowed_ticks = gains.iter().filter(|(_, dug)| *dug).count();
    assert_eq!(
        burrowed_ticks,
        10 + usize::from(LEAVE),
        "burrowed from the burrow's end to the unburrow's end"
    );
    for (tick, (gain, dug)) in gains.iter().enumerate() {
        let rate = if *dug { burrowed } else { own };
        assert_eq!(*gain, rate, "tick {tick}: burrowed {dug}");
    }
    // Full life is not exceeded.
    settle(&mut world, id, ModeDirection::Enter);
    let max = world.entities[&id].max_hp;
    world.entities.get_mut(&id).expect("alive").hp = max - SimScalar::from_f32_lossy(0.1);
    steps(&mut world, 3);
    assert_eq!(world.entities[&id].hp, max);
}

/// P-4: burrowed, a player's cast of an ability outside the list is refused, and so is the
/// same cast reaching the front of the queue; the leave switch and the burrowed-only ability
/// are admitted. In the default stance the plain ability is admitted and the burrowed-only one
/// is not.
#[test]
fn p4_a_stance_ability_list_refuses_every_other_ability() {
    let (mut world, id) = digger_world();
    let point = Some(at(23.5, 20.5));
    let arch = world
        .catalog
        .get(world.entities[&id].unit_type_id)
        .expect("registered")
        .clone();
    assert!(
        world.would_admit_cast(id, HOP, point, None),
        "default stance"
    );
    assert!(
        !world.entities[&id].ability_ready(&arch, DUG_HOP),
        "not burrowed yet"
    );
    settle(&mut world, id, ModeDirection::Enter);
    let entity = &world.entities[&id];
    assert!(!entity.ability_ready(&arch, HOP), "outside the list");
    assert!(!world.would_admit_cast(id, HOP, point, None));
    assert!(entity.ability_ready(&arch, BURROW), "the leave switch");
    assert!(
        entity.ability_ready(&arch, DUG_HOP),
        "an ability of this mode"
    );
    assert!(arch.stance_admits_ability(arch.get_mode(DUG), usize::from(DUG_HOP)));
    assert!(!arch.stance_admits_ability(arch.get_mode(DUG), usize::from(HOP)));
    assert!(arch.stance_admits_ability(None, usize::from(HOP)));
    let start = world.entities[&id].position;
    // A cast reaching the front of the queue is refused there and dropped.
    world
        .entities
        .get_mut(&id)
        .expect("alive")
        .issue_order(
            UnitOrder::CastAbility {
                ability_index: HOP,
                target_pos: point,
                target_entity: None,
            },
            false,
        )
        .expect("queued");
    steps(&mut world, 3);
    let entity = &world.entities[&id];
    assert_eq!(entity.position, start, "the teleport did not run");
    assert!(
        !entity
            .order_queue
            .iter()
            .any(|order| matches!(order, UnitOrder::CastAbility { .. })),
        "the refused cast is dropped"
    );
    // The same order in the default stance runs.
    settle(&mut world, id, ModeDirection::Leave);
    step_with(
        &mut world,
        vec![command(
            BLUE,
            vec![id],
            UnitOrder::CastAbility {
                ability_index: HOP,
                target_pos: point,
                target_entity: None,
            },
        )],
    );
    steps(&mut world, 3);
    assert_ne!(
        world.entities[&id].position, start,
        "unburrowed, it teleports"
    );
}

/// P-12: a burrowed unit cannot board, even one whose burrowed stance moves; unburrowed it can.
#[test]
fn p12_a_burrowed_unit_cannot_board_a_transport() {
    let mut world = flat_world(0xB0_0012);
    let base = walker(&world);
    let kind = register_digger(&mut world, base, "burrow_stance_test_mover", true);
    let unit = world.spawn_unit(kind, BLUE, at(20.5, 20.5)).expect("spawn");
    let carrier_kind = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.transport.is_some()
                && arch.default_locomotion().max_speed > SimScalar::ZERO
        })
        .expect("a shipped carrier")
        .unit_type_id;
    let carrier = world
        .spawn_unit(carrier_kind, BLUE, at(23.5, 20.5))
        .expect("spawn the carrier");
    settle(&mut world, unit, ModeDirection::Enter);
    assert!(
        !world.entities[&unit].is_immobile,
        "a mobile burrowed stance"
    );
    step_with(
        &mut world,
        vec![command(BLUE, vec![unit], UnitOrder::Load { carrier })],
    );
    assert_eq!(
        last_outcome(&world),
        Err(GameCommandError::NotACarrier(carrier)),
        "refused as a unit that cannot board"
    );
    settle(&mut world, unit, ModeDirection::Leave);
    step_with(
        &mut world,
        vec![command(BLUE, vec![unit], UnitOrder::Load { carrier })],
    );
    assert_eq!(last_outcome(&world), Ok(()), "unburrowed, it boards");
}

/// P-12: Abduct (the Viper analogue's) unburrows a detected scratch burrowed unit at contact.
#[test]
fn p12_abduct_unburrows_a_scratch_burrowed_unit() {
    let mut world = flat_world(0xB0_0013);
    let base = walker(&world);
    let kind = register_digger(&mut world, base, "burrow_stance_test_abducted", false);
    let unit = world.spawn_unit(kind, RED, at(17.5, 20.5)).expect("spawn");
    settle(&mut world, unit, ModeDirection::Enter);
    assert!(world.entities[&unit].is_concealed(), "burrowed");
    let viper_kind = world
        .catalog
        .id_by_slug("tongue_chameleon")
        .expect("the Viper analogue");
    let caster = world
        .spawn_unit(viper_kind, BLUE, at(10.0, 20.5))
        .expect("spawn");
    world.entities.get_mut(&caster).expect("spawned").energy = SimScalar::from_num(200);
    let detector = world
        .catalog
        .id_by_slug("omni_probe_drone")
        .expect("a detector");
    world
        .spawn_unit(detector, BLUE, at(14.0, 20.5))
        .expect("spawn");
    steps(&mut world, 2);
    let abduct = world
        .catalog
        .get(viper_kind)
        .expect("registered")
        .abilities
        .iter()
        .position(|ability| ability.name == "Abduct")
        .expect("Abduct");
    assert!(world.execute_ability(
        caster,
        u8::try_from(abduct).expect("few abilities"),
        None,
        Some(unit)
    ));
    let unburrowed = (0..60).any(|_| {
        step_with(&mut world, Vec::new());
        world.entities[&unit].active_mode.is_none()
    });
    assert!(unburrowed, "unburrowed at contact");
    assert!(!world.entities[&unit].is_concealed());
}

/// The resource field's cell in the harvest world.
const FIELD: (u32, u32) = (12, 6);

/// A flat 40 × 40 world with a mineral field at [`FIELD`], a depot of `BLUE` at (2, 2), 1000
/// minerals, and a scratch harvester of `BLUE` (a shipped harvester given the anchored burrowed
/// stance) at (8.5, 8.5).
fn harvest_world() -> (SimWorld, EntityId) {
    let field = ResourceNode {
        pos: SimVec2::new(
            SimScalar::from_num(FIELD.0) + SimScalar::HALF,
            SimScalar::from_num(FIELD.1) + SimScalar::HALF,
        ),
        kind: ResourceKind::Mineral,
        remaining: 20_000,
        cell: FIELD,
        placed: None,
    };
    let map = GameMap::from_cells(
        40,
        40,
        vec![MapCell::default_ground(CliffLevel(0)); 1600],
        vec![field],
        Vec::new(),
    )
    .expect("invariant: a valid map");
    let catalogs = sim_fixtures::shipped_catalogs();
    let mut world = SimWorld::with_catalogs(map, 29, catalogs.units, catalogs.upgrades)
        .expect("invariant: a world");
    let base = world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.harvester.is_some() && arch.modes.is_empty())
        .expect("a shipped harvester")
        .clone();
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.is_resource_dropoff
                && arch.requires_structures.is_empty()
                && arch.faction == base.faction
        })
        .expect("a depot of the harvester's faction")
        .unit_type_id;
    world.spawn_structure(hall, BLUE, 2, 2).expect("the depot");
    let kind = register_digger(&mut world, base, "burrow_stance_test_drone", false);
    world.player_resources[PlayerSlot::ALL[0]].minerals = 1000;
    let worker = world.spawn_unit(kind, BLUE, at(8.5, 8.5)).expect("spawn");
    (world, worker)
}

fn field_id(world: &SimWorld) -> ResourceNodeId {
    (0_u32..)
        .zip(world.map.resources())
        .find(|(_, node)| node.cell == FIELD)
        .map(|(index, _)| ResourceNodeId(index))
        .expect("the field")
}

/// A structure the scratch harvester can raise that needs no other structure.
fn buildable(world: &SimWorld, worker: EntityId) -> UnitTypeId {
    let arch = world
        .catalog
        .get(world.entities[&worker].unit_type_id)
        .expect("registered");
    world
        .catalog
        .archetypes()
        .find(|structure| {
            arch.can_raise(structure)
                && structure.requires_structures.is_empty()
                && !structure.is_resource_dropoff
                && !structure.capabilities.is_gas_extractor
        })
        .expect("a structure the harvester raises")
        .unit_type_id
}

/// P-13: a harvester carrying cargo burrows: its task is dropped and its cargo kept; burrowed,
/// harvest, return-cargo and build orders are refused (typed); unburrowed, it is idle and still carries.
#[test]
fn p13_a_burrowing_harvester_drops_its_task_and_keeps_its_cargo() {
    let (mut world, worker) = harvest_world();
    let field = field_id(&world);
    step_with(
        &mut world,
        vec![command(
            BLUE,
            vec![worker],
            UnitOrder::Harvest { target: field },
        )],
    );
    let carrying = (0..2_000).any(|_| {
        step_with(&mut world, Vec::new());
        world.entities[&worker].cargo.is_some()
    });
    assert!(carrying, "the harvester picks up cargo");
    let cargo = world.entities[&worker].cargo;
    step_with(
        &mut world,
        vec![command(
            BLUE,
            vec![worker],
            UnitOrder::SwitchMode {
                ability_index: BURROW,
                direction: ModeDirection::Enter,
                target: None,
            },
        )],
    );
    steps(&mut world, u32::from(ENTER) + 1);
    let entity = &world.entities[&worker];
    assert_eq!(entity.active_mode.as_deref(), Some(DUG), "burrowed");
    assert_eq!(entity.cargo, cargo, "the cargo is kept");
    assert!(entity.task.goal.is_none(), "the harvest task is dropped");
    assert!(entity.order_queue.is_empty(), "no order is left");
    step_with(
        &mut world,
        vec![command(
            BLUE,
            vec![worker],
            UnitOrder::Harvest { target: field },
        )],
    );
    assert_eq!(
        last_outcome(&world),
        Err(GameCommandError::NoCapableHarvester)
    );
    step_with(
        &mut world,
        vec![command(BLUE, vec![worker], UnitOrder::ReturnCargo)],
    );
    assert_eq!(
        last_outcome(&world),
        Err(GameCommandError::NoCargo),
        "no Return Cargo either"
    );
    let structure = buildable(&world, worker);
    let build = UnitOrder::Build {
        structure_type: structure,
        cell_x: 24,
        cell_y: 24,
    };
    step_with(&mut world, vec![command(BLUE, vec![worker], build.clone())]);
    assert_eq!(
        last_outcome(&world),
        Err(GameCommandError::NoCapableBuilder)
    );
    assert!(world.entities[&worker].order_queue.is_empty());
    settle(&mut world, worker, ModeDirection::Leave);
    steps(&mut world, 5);
    let entity = &world.entities[&worker];
    assert!(
        entity.order_queue.is_empty()
            || matches!(
                entity.order_queue.front(),
                Some(UnitOrder::Idle | UnitOrder::Stop)
            ),
        "idle once unburrowed: {:?}",
        entity.order_queue
    );
    assert_eq!(entity.cargo, cargo, "still carrying");
    step_with(&mut world, vec![command(BLUE, vec![worker], build)]);
    assert_eq!(last_outcome(&world), Ok(()), "unburrowed, it builds");
}
