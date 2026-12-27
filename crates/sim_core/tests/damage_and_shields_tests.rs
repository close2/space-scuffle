//! # Integration Test: SC2 Damage Math, Shields & 10s Regen Delay
//!
//! Verifies:
//! 1. Shield absorption, shield armor mitigation, and the shield-break remainder reaching life
//!    (B-15: shield-mitigated damage minus the shields, then life armour).
//! 2. Attribute bonus damage against Armored and Light targets.
//! 3. Multi-hit armor reduction (e.g. Zealot dual attack applying armor reduction twice).
//! 4. Minimum 0.5 HP damage clamping.
//! 5. Circular splash zones, each with its own radius and fraction (B-16).
//! 6. Shield and life regeneration wait for the archetype's catalog delays
//!    (`shield_regen_delay_ticks`, `hp_regen_delay_ticks`) after sustaining damage, for a
//!    shipped archetype and for scratch ones; any damage, to shields or life, restarts both.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown,
    clippy::too_many_lines
)]

use sim_core::catalog::{AcquireLevel, AcquireTieBreak, PrimaryWeapon};
use sim_core::{
    calculate_hit_damage, calculate_splash_damage, SplashSpec, UnitArchetype, WeaponSpec,
    MIN_DAMAGE_CLAMP,
};
use sim_types::Supply;
use sim_types::{
    ArchetypeCapabilities, AttributeFlags, FactionId, MoverType, ShapeKind, SilhouetteClass,
    SimAngle, SimScalar, SimVec2, Tick, TickBundle, UnitTypeId, WeaponVisualKind,
};
use sim_types::{Attribute, AttributeBonuses};

fn dummy_target_archetype(
    attributes: AttributeFlags,
    life_armor: SimScalar,
    shield_armor: SimScalar,
) -> UnitArchetype {
    UnitArchetype {
        unit_type_id: UnitTypeId(99),
        slug: "dummy_target".to_string(),
        name: "dummy_target".to_string(),
        faction: FactionId(0),
        display_name: "Dummy Target".to_string(),
        lore_description: "Target dummy for unit tests".to_string(),
        sc2_inspiration: None,
        showcase_hero: false,
        showcase_order: None,
        overclock: None,
        harvester: None,
        is_resource_dropoff: false,
        capabilities: ArchetypeCapabilities::default(),
        veo_prompts: std::collections::BTreeMap::new(),
        shape: ShapeKind::UnitSphere,
        silhouette: SilhouetteClass::LightProngs,
        default_locomotion: sim_types::StanceLocomotion {
            mover_type: MoverType::Ground,
            max_speed: SimScalar::ZERO,
            acceleration: SimScalar::ZERO,
            deceleration: SimScalar::ZERO,
            turn_rate: SimAngle::ZERO,
            turn_before_move: false,
            stationary_turn_rate: SimAngle::ZERO,
            terrain_radius: SimScalar::HALF,
            lateral_acceleration: None,
        },
        attributes,
        max_hp: SimScalar::from_num(100),
        max_shields: SimScalar::from_num(50),
        max_energy: SimScalar::ZERO,
        start_energy: SimScalar::ZERO,
        life_armor,
        shield_armor,
        hp_regen_per_tick: SimScalar::ZERO,
        hp_regen_delay_ticks: 0,
        shield_regen_per_tick: SimScalar::from_num(1),
        shield_regen_delay_ticks: Some(10),
        energy_regen_per_tick: SimScalar::ZERO,
        collision_radius: SimScalar::HALF,
        look_radius: None,
        separation_radius: SimScalar::HALF,
        push_priority: 10,
        sight_radius: SimScalar::from_num(8),
        scan_range: SimScalar::from_num(8),
        attack_target_priority: 20,
        always_a_threat: false,
        acquire_level: AcquireLevel::Offensive,
        primary_weapon: PrimaryWeapon::Either,
        acquire_tie_break: AcquireTieBreak::Closest,
        mineral_cost: 0,
        gas_cost: 0,
        supply_cost: Supply::ZERO,
        supply_provided: Supply::ZERO,
        cargo_size: 1,
        build_time_ticks: 0,
        weapon: None,
        ground_weapon: None,
        air_weapon: None,
        abilities: Vec::new(),
        detection_radius: None,
        requires_structures: Vec::new(),
        trains_units: Vec::new(),
        rally: None,
        researches_upgrades: Vec::new(),
        armor_class: None,
        modes: Vec::new(),
        effects: sim_core::catalog::ArchetypeEffects::default(),
        raised_body: None,
        placement_excludes: sim_types::PlacementFlags::empty(),
        placement_requires: sim_types::PlacementFlags::empty(),
        creep_speed_multiplier: SimScalar::ONE,
        placed_by_ability: false,
        not_offered: false,
        foundation: sim_core::catalog::FoundationSpec::default(),
        permanently_cloaked: false,
        default_stance_orders: None,
        collision_class: None,
        selectable: true,
        order_targetable: true,
        morph_only: false,
        merge_only: false,
    }
}

fn dummy_weapon_spec(
    base: SimScalar,
    bonus_armored: SimScalar,
    bonus_light: SimScalar,
) -> WeaponSpec {
    WeaponSpec {
        key: sim_types::WeaponKey::default(),
        name: "TestGun".to_string(),
        visual_kind: WeaponVisualKind::Hitscan,
        target_flags: AttributeFlags::all(),
        acquire_excludes: AttributeFlags::empty(),
        min_range: SimScalar::ZERO,
        max_range: SimScalar::from_num(5),
        range_slop: SimScalar::ONE,
        firing_arc: SimAngle::from_degrees(180),
        acquire_arc: SimAngle::from_degrees(180),
        has_turret: false,
        turret_turn_rate: SimAngle::ZERO,
        turret_idle: sim_types::TurretIdle::Hold,
        allowed_movement: sim_types::AllowedMovement::Stopped,
        stops_without_deceleration: false,
        fires_outside_attack_order: false,
        fires_at_other_targets: false,
        locks_turret_while_firing: false,
        turret_tracks_any_enemy: false,
        base_damage: base,
        // A bonus of 0 passed here is none: an authored 0 is a bonus the weapon has.
        attribute_bonuses: [
            (Attribute::Armored, bonus_armored),
            (Attribute::Light, bonus_light),
        ]
        .into_iter()
        .filter(|&(_, bonus)| bonus != SimScalar::ZERO)
        .fold(AttributeBonuses::NONE, |all, (attribute, bonus)| {
            all.with(attribute, bonus)
        }),
        attacks_count: 1,
        first_strike_delay_ticks: 0,
        strike_interval_ticks: 0,
        uneven_strike_intervals: None,
        followup_max_distance: None,
        channeled: false,
        period_ticks: 20,
        damage_point_ticks: 2,
        backswing_ticks: 4,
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

/// B-15: when a strike breaks the shields, the part that reaches life is the shield-mitigated
/// damage minus the shields it took, then minus life armour (Liquipedia "Damage Calculation",
/// "Total Damage" step, read 2026-11-06). Its worked example without Corruption, Hardened Shield
/// and Guardian Shield: a +2 Marauder against an Armored Immortal with +1 shields, 4 armour and
/// 2 shields deals 10 + 10 + 4 = 24; 24 - 1 = 23 inflicted; the shields take 2, life 23 - 2 - 4.
#[test]
fn b15_shield_break_sends_the_mitigated_remainder_to_life() {
    let arch = dummy_target_archetype(
        AttributeFlags::ARMORED,
        SimScalar::from_num(4),
        SimScalar::from_num(1),
    );
    let weapon = dummy_weapon_spec(SimScalar::from_num(24), SimScalar::ZERO, SimScalar::ZERO);
    let res = calculate_hit_damage(
        &weapon,
        &arch,
        SimScalar::from_num(2),
        SimScalar::from_num(200),
    );
    assert_eq!(res.shield_damage, SimScalar::from_num(2));
    assert_eq!(
        res.life_damage,
        SimScalar::from_num(17),
        "24 - 1 shield armour - 2 shields - 4 life armour"
    );
    assert!(!res.killed);
}

/// B-15 with the original test's numbers: 30 raw against shield armour 1, 20 shields and life
/// armour 2 leaves 30 - 1 - 20 - 2 = 7 for life (the old raw-proportional rule gave
/// 30 x 9 / 29 - 2, about 7.31).
#[test]
fn b15_shield_break_remainder_is_not_raw_proportional() {
    let arch = dummy_target_archetype(
        AttributeFlags::LIGHT | AttributeFlags::BIOLOGICAL,
        SimScalar::from_num(2),
        SimScalar::from_num(1),
    );
    let weapon = dummy_weapon_spec(SimScalar::from_num(30), SimScalar::ZERO, SimScalar::ZERO);
    let res = calculate_hit_damage(
        &weapon,
        &arch,
        SimScalar::from_num(20),
        SimScalar::from_num(100),
    );
    assert_eq!(res.shield_damage, SimScalar::from_num(20));
    assert_eq!(res.life_damage, SimScalar::from_num(7));
}

/// B-15, the part left open as Q0062: a shield-breaking remainder smaller than life armour
/// still deals the 0.5 minimum to life (unchanged; no source states whether the floor applies
/// to the life part).
#[test]
fn b15_shield_break_remainder_below_life_armour_keeps_the_minimum() {
    let arch = dummy_target_archetype(
        AttributeFlags::ARMORED,
        SimScalar::from_num(2),
        SimScalar::ZERO,
    );
    let weapon = dummy_weapon_spec(SimScalar::from_num(10), SimScalar::ZERO, SimScalar::ZERO);
    let res = calculate_hit_damage(
        &weapon,
        &arch,
        SimScalar::from_num(9),
        SimScalar::from_num(100),
    );
    assert_eq!(res.shield_damage, SimScalar::from_num(9));
    assert_eq!(res.life_damage, MIN_DAMAGE_CLAMP);
}

#[test]
fn test_attribute_bonus_damage() {
    let marauder_gun = dummy_weapon_spec(
        SimScalar::from_num(10),
        SimScalar::from_num(10),
        SimScalar::ZERO,
    );

    let armored_target =
        dummy_target_archetype(AttributeFlags::ARMORED, SimScalar::ZERO, SimScalar::ZERO);
    let light_target =
        dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);

    let res_armored = calculate_hit_damage(
        &marauder_gun,
        &armored_target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert_eq!(
        res_armored.life_damage,
        SimScalar::from_num(20),
        "Should deal 10 base + 10 armored bonus"
    );

    let res_light = calculate_hit_damage(
        &marauder_gun,
        &light_target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert_eq!(
        res_light.life_damage,
        SimScalar::from_num(10),
        "Should deal only 10 base against Light"
    );
}

#[test]
fn test_multi_hit_zealot_armor_reduction() {
    let catalog = sim_fixtures::shipped_catalogs().units;
    let zealot = catalog
        .get_by_slug("psi_grey")
        .expect("Psi-Blade Grey exists");
    let weapon = zealot.weapon.as_ref().expect("Zealot weapon exists");

    assert_eq!(
        weapon.attacks_count, 2,
        "Zealot must have 2 attacks per cycle"
    );
    assert_eq!(weapon.base_damage, SimScalar::from_num(8));

    // Target with 2 life armor, 0 shields
    let target = dummy_target_archetype(
        AttributeFlags::ARMORED,
        SimScalar::from_num(2),
        SimScalar::ZERO,
    );

    let mut total_dmg = SimScalar::ZERO;
    let mut cur_hp = SimScalar::from_num(100);

    for _ in 0..weapon.attacks_count {
        let res = calculate_hit_damage(weapon, &target, SimScalar::ZERO, cur_hp);
        total_dmg += res.life_damage;
        cur_hp -= res.life_damage;
    }

    // Each hit is 8 - 2 = 6, total = 12 (instead of 16 - 2 = 14)
    assert_eq!(
        total_dmg,
        SimScalar::from_num(12),
        "Armor must be subtracted from each attack strike"
    );
}

#[test]
fn test_minimum_damage_clamp() {
    let weak_gun = dummy_weapon_spec(SimScalar::from_num(1), SimScalar::ZERO, SimScalar::ZERO);
    let high_armor_target = dummy_target_archetype(
        AttributeFlags::ARMORED,
        SimScalar::from_num(10),
        SimScalar::ZERO,
    );

    let res = calculate_hit_damage(
        &weak_gun,
        &high_armor_target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert_eq!(
        res.life_damage,
        SimScalar::from_num(0.5),
        "Damage must be clamped to minimum 0.5 HP"
    );
}

#[test]
fn test_circular_splash_falloff() {
    let weapon = dummy_weapon_spec(SimScalar::from_num(40), SimScalar::ZERO, SimScalar::ZERO);
    let splash = SplashSpec {
        requires_weapon_range: false,
        zones: vec![
            sim_types::SplashZone {
                radius: SimScalar::from_num(1),
                fraction: SimScalar::ONE,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_num(2),
                fraction: SimScalar::HALF,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_num(3),
                fraction: SimScalar::from_num(0.25),
            },
        ],
        shape: sim_types::SplashShape::Circle,
        friendly_fire: false,
        offset_by_unit_radius: false,
        impact: sim_types::SplashImpact::Target,
        target_radius_below: None,
        cliff: sim_types::SplashCliff::Same,
        strike_target_on_other_level: false,
    };
    let target = dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);

    // Inner: 100% (40 damage)
    let res_inner = calculate_splash_damage(
        &weapon,
        &splash,
        SimScalar::from_num(0.5),
        &target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert_eq!(res_inner.expect("hit").life_damage, SimScalar::from_num(40));

    // Middle: 50% (20 damage)
    let res_mid = calculate_splash_damage(
        &weapon,
        &splash,
        SimScalar::from_num(1.5),
        &target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert_eq!(res_mid.expect("hit").life_damage, SimScalar::from_num(20));

    // Outer: 25% (10 damage)
    let res_outer = calculate_splash_damage(
        &weapon,
        &splash,
        SimScalar::from_num(2.5),
        &target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert_eq!(res_outer.expect("hit").life_damage, SimScalar::from_num(10));

    // Miss: beyond the last zone (None)
    let res_miss = calculate_splash_damage(
        &weapon,
        &splash,
        SimScalar::from_num(3.5),
        &target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    );
    assert!(res_miss.is_none());
}

/// Damages a fresh unit's shields by `damage`, steps the world `delay - 1` empty ticks
/// asserting that the shields hold, then one more and asserts that they started regenerating.
/// The delay is the archetype's `shield_regen_delay_ticks`, counted in ticks (25 per second)
/// after the damage.
fn assert_shields_regenerate_after_catalog_delay(
    world: &mut sim_core::SimWorld,
    unit_type: UnitTypeId,
    damage: SimScalar,
) {
    use sim_types::PlayerId;

    let delay = world
        .catalog
        .get(unit_type)
        .expect("archetype registered")
        .shield_regen_delay_ticks
        .expect("a shielded archetype carries a regeneration delay");
    assert!(delay > 1, "the test needs at least one waiting tick");
    let unit_id = world
        .spawn_unit(
            unit_type,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10)),
        )
        .expect("spawn shielded unit");

    let damaged = {
        let unit = world.entities.get_mut(&unit_id).expect("unit exists");
        let before = unit.shields;
        unit.apply_damage(damage, SimScalar::ZERO, SimAngle::ZERO);
        assert_eq!(unit.shields, before - damage);
        assert_eq!(unit.ticks_since_last_damage, 0);
        unit.shields
    };

    let empty_bundle = |tick: u32| TickBundle {
        tick: Tick(tick),
        commands: Vec::new(),
        state_checksum: None,
    };

    for tick in 1..u32::from(delay) {
        world.step(&empty_bundle(tick));
        let unit = world.entities.get(&unit_id).expect("unit exists");
        assert_eq!(
            unit.shields, damaged,
            "Shields must not regenerate before {delay} ticks without damage (tick {tick})"
        );
    }

    world.step(&empty_bundle(u32::from(delay)));
    let unit = world.entities.get(&unit_id).expect("unit exists");
    assert!(
        unit.shields > damaged,
        "Shields must begin regenerating on tick {delay} after the damage"
    );
}

#[test]
fn test_shield_regeneration_waits_for_the_catalog_delay() {
    use sim_map::{CliffLevel, GameMap, MapCell};

    let default_cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, default_cell).expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0x5555_AAAA);

    let psi_grey_id = world
        .catalog
        .id_by_slug("psi_grey")
        .expect("psi_grey in catalog");
    // Damage the zealot's shields from 50 down to 20.
    assert_shields_regenerate_after_catalog_delay(&mut world, psi_grey_id, SimScalar::from_num(30));
}

#[test]
fn a_scratch_archetype_with_a_10_tick_delay_regenerates_from_the_10th_tick_after_damage() {
    use sim_map::{CliffLevel, GameMap, MapCell};

    let default_cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, default_cell).expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0x5555_AAAA);

    let mut scratch =
        dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    let free_id = (1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| world.catalog.get(*id).is_err())
        .expect("a free unit type id");
    scratch.unit_type_id = free_id;
    scratch.slug = "scratch_shield_delay".to_string();
    scratch.name = scratch.slug.clone();
    scratch.shield_regen_delay_ticks = Some(10);
    world.catalog.register(scratch);

    assert_shields_regenerate_after_catalog_delay(&mut world, free_id, SimScalar::from_num(30));
}

/// An empty tick bundle for `tick`.
fn empty_bundle(tick: u32) -> TickBundle {
    TickBundle {
        tick: Tick(tick),
        commands: Vec::new(),
        state_checksum: None,
    }
}

/// A 64 × 64 flat world on the shipped catalog.
fn flat_world(seed: u64) -> sim_core::SimWorld {
    use sim_map::{CliffLevel, GameMap, MapCell};

    let default_cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, default_cell).expect("invariant: valid map");
    sim_fixtures::world(map, seed)
}

/// Registers a scratch unit archetype under the first free unit type id: 100 life,
/// regenerating 1 life per tick after `life_delay` ticks without damage. With `shields` it
/// keeps the dummy's 50 shields (1 per tick after 10 ticks); without, it has none.
fn register_life_regenerating_scratch(
    world: &mut sim_core::SimWorld,
    slug: &str,
    life_delay: u16,
    shields: bool,
) -> UnitTypeId {
    let mut scratch =
        dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    let free_id = (1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| world.catalog.get(*id).is_err())
        .expect("a free unit type id");
    scratch.unit_type_id = free_id;
    scratch.slug = slug.to_string();
    scratch.name = slug.to_string();
    scratch.hp_regen_per_tick = SimScalar::ONE;
    scratch.hp_regen_delay_ticks = life_delay;
    if !shields {
        scratch.max_shields = SimScalar::ZERO;
        scratch.shield_regen_per_tick = SimScalar::ZERO;
        scratch.shield_regen_delay_ticks = None;
    }
    world.catalog.register(scratch);
    free_id
}

/// Spawns one unit of `unit_type` for player 0 at (10, 10) and returns its id.
fn spawn_one(world: &mut sim_core::SimWorld, unit_type: UnitTypeId) -> sim_types::EntityId {
    world
        .spawn_unit(
            unit_type,
            sim_types::PlayerId(0),
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10)),
        )
        .expect("spawn unit")
}

/// Steps the world through each tick of `ticks`, asserting after each that the unit's life is
/// still `held`.
fn assert_life_holds(
    world: &mut sim_core::SimWorld,
    unit_id: sim_types::EntityId,
    held: SimScalar,
    ticks: std::ops::RangeInclusive<u32>,
    why: &str,
) {
    for tick in ticks {
        world.step(&empty_bundle(tick));
        let unit = world.entities.get(&unit_id).expect("unit exists");
        assert_eq!(unit.hp, held, "{why}: life must hold on tick {tick}");
    }
}

/// Damages a fresh unit's life by `life_damage` through `Entity::apply_damage`, steps the
/// world `delay - 1` empty ticks asserting that life holds, then one more and asserts that it
/// rose by exactly the archetype's `hp_regen_per_tick`. The delay is the archetype's
/// `hp_regen_delay_ticks`, counted in ticks (25 per Faster second) after the damage. Returns
/// the life gained on that first regenerating tick.
fn assert_life_regenerates_after_catalog_delay(
    world: &mut sim_core::SimWorld,
    unit_type: UnitTypeId,
    life_damage: SimScalar,
) -> SimScalar {
    let (delay, rate) = {
        let arch = world.catalog.get(unit_type).expect("archetype registered");
        (arch.hp_regen_delay_ticks, arch.hp_regen_per_tick)
    };
    assert!(delay > 1, "the test needs at least one waiting tick");
    assert!(rate > SimScalar::ZERO, "the archetype must regenerate life");
    let unit_id = spawn_one(world, unit_type);
    let damaged = {
        let unit = world.entities.get_mut(&unit_id).expect("unit exists");
        let before = unit.hp;
        unit.apply_damage(SimScalar::ZERO, life_damage, SimAngle::ZERO);
        assert_eq!(unit.hp, before - life_damage);
        assert_eq!(unit.ticks_since_last_damage, 0);
        unit.hp
    };
    assert_life_holds(
        world,
        unit_id,
        damaged,
        1..=u32::from(delay) - 1,
        "Life must not regenerate before the catalog delay",
    );
    world.step(&empty_bundle(u32::from(delay)));
    let unit = world.entities.get(&unit_id).expect("unit exists");
    assert_eq!(
        unit.hp,
        damaged + rate,
        "Life must regenerate by its rate on tick {delay} after the damage"
    );
    unit.hp - damaged
}

#[test]
fn a_scratch_archetype_with_a_10_tick_life_delay_regenerates_from_the_10th_tick_after_damage() {
    let mut world = flat_world(0x5555_AAAA);
    let scratch = register_life_regenerating_scratch(&mut world, "scratch_life_delay", 10, false);
    let gained =
        assert_life_regenerates_after_catalog_delay(&mut world, scratch, SimScalar::from_num(20));
    assert_eq!(gained, SimScalar::ONE);
}

#[test]
fn test_life_regeneration_waits_for_the_catalog_delay() {
    let mut world = flat_world(0x5555_AAAA);
    // Found by property, not by slug: the shipped archetype with the longest life delay.
    let (unit_type, delay) = world
        .catalog
        .archetypes()
        .map(|arch| (arch.unit_type_id, arch.hp_regen_delay_ticks))
        .max_by_key(|&(id, delay)| (delay, std::cmp::Reverse(id)))
        .expect("the shipped catalog is not empty");
    assert!(
        delay > 0,
        "some shipped archetype must wait before regenerating life"
    );
    let gained =
        assert_life_regenerates_after_catalog_delay(&mut world, unit_type, SimScalar::from_num(20));
    let rate = world
        .catalog
        .get(unit_type)
        .expect("archetype registered")
        .hp_regen_per_tick;
    assert_eq!(gained, rate);
}

#[test]
fn life_regeneration_without_a_delay_runs_on_the_tick_after_damage() {
    let mut world = flat_world(0x5555_AAAA);
    let scratch = register_life_regenerating_scratch(&mut world, "scratch_life_no_delay", 0, false);
    let unit_id = spawn_one(&mut world, scratch);
    let damaged = {
        let unit = world.entities.get_mut(&unit_id).expect("unit exists");
        unit.apply_damage(SimScalar::ZERO, SimScalar::from_num(20), SimAngle::ZERO);
        unit.hp
    };
    world.step(&empty_bundle(1));
    let unit = world.entities.get(&unit_id).expect("unit exists");
    assert_eq!(
        unit.hp,
        damaged + SimScalar::ONE,
        "A delay of 0 regenerates on the first tick after the damage"
    );
}

#[test]
fn shield_damage_alone_restarts_the_life_regeneration_delay() {
    let mut world = flat_world(0x5555_AAAA);
    let scratch = register_life_regenerating_scratch(&mut world, "scratch_shared_delay", 10, true);
    let unit_id = spawn_one(&mut world, scratch);
    let damaged = {
        let unit = world.entities.get_mut(&unit_id).expect("unit exists");
        unit.apply_damage(SimScalar::ZERO, SimScalar::from_num(20), SimAngle::ZERO);
        unit.hp
    };
    assert_life_holds(
        &mut world,
        unit_id,
        damaged,
        1..=5,
        "Life damage starts the delay",
    );
    {
        let unit = world.entities.get_mut(&unit_id).expect("unit exists");
        unit.apply_damage(SimScalar::from_num(10), SimScalar::ZERO, SimAngle::ZERO);
        assert_eq!(unit.hp, damaged, "the shield hit must not touch life");
    }
    assert_life_holds(
        &mut world,
        unit_id,
        damaged,
        6..=14,
        "A shield-only hit restarts the life delay",
    );
    world.step(&empty_bundle(15));
    let unit = world.entities.get(&unit_id).expect("unit exists");
    assert_eq!(
        unit.hp,
        damaged + SimScalar::ONE,
        "Life must regenerate on the 10th tick after the shield hit"
    );
}

#[test]
fn a_unit_never_damaged_regenerates_life_at_once() {
    let mut world = flat_world(0x5555_AAAA);
    let scratch = register_life_regenerating_scratch(&mut world, "scratch_never_hit", 10, false);
    let unit_id = spawn_one(&mut world, scratch);
    let lowered = {
        let unit = world.entities.get_mut(&unit_id).expect("unit exists");
        assert_eq!(unit.ticks_since_last_damage, u16::MAX);
        unit.hp -= SimScalar::from_num(20);
        unit.hp
    };
    world.step(&empty_bundle(1));
    let unit = world.entities.get(&unit_id).expect("unit exists");
    assert_eq!(
        unit.hp,
        lowered + SimScalar::ONE,
        "A unit never damaged satisfies any delay"
    );
}

/// Test 7: Verify that splash with friendly_fire == true damages nearby allied units,
/// while friendly_fire == false splash protects nearby allied units from harm.
#[test]
fn test_friendly_fire_splash_damages_allies_vs_enemy_only_splash() {
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{PlayerId, UnitOrder};

    let default_cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, default_cell).expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0x9999);

    let player_blue = PlayerId(0);
    let player_red = PlayerId(1);

    let pulse_bot_id = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");

    // Case A: Weapon with friendly_fire: true
    let friendly_fire_weapon = WeaponSpec {
        key: sim_types::WeaponKey::default(),
        name: "Artillery Shell (Friendly Fire)".to_string(),
        visual_kind: WeaponVisualKind::Hitscan,
        target_flags: AttributeFlags::all(),
        acquire_excludes: AttributeFlags::empty(),
        min_range: SimScalar::ZERO,
        max_range: SimScalar::from_num(10),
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
        base_damage: SimScalar::from_num(40),
        attribute_bonuses: AttributeBonuses::NONE,
        attacks_count: 1,
        first_strike_delay_ticks: 0,
        strike_interval_ticks: 0,
        uneven_strike_intervals: None,
        followup_max_distance: None,
        channeled: false,
        period_ticks: 30,
        damage_point_ticks: 1,
        backswing_ticks: 2,
        random_delay_min: SimScalar::ZERO,
        random_delay_max: SimScalar::ZERO,
        splash: Some(SplashSpec {
            requires_weapon_range: false,
            zones: vec![
                sim_types::SplashZone {
                    radius: SimScalar::ONE,
                    fraction: SimScalar::ONE,
                },
                sim_types::SplashZone {
                    radius: SimScalar::from_num(1.5),
                    fraction: SimScalar::HALF,
                },
                sim_types::SplashZone {
                    radius: SimScalar::from_num(2.0),
                    fraction: SimScalar::from_num(0.25),
                },
            ],
            shape: sim_types::SplashShape::Circle,
            friendly_fire: true,
            offset_by_unit_radius: false,
            impact: sim_types::SplashImpact::Target,
            target_radius_below: None,
            cliff: sim_types::SplashCliff::Same,
            strike_target_on_other_level: false,
        }),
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
    };

    // Case B: Weapon with friendly_fire: false
    let enemy_only_weapon = WeaponSpec {
        name: "Disruptor Shell (Enemy Only)".to_string(),
        splash: Some(SplashSpec {
            requires_weapon_range: false,
            zones: vec![
                sim_types::SplashZone {
                    radius: SimScalar::ONE,
                    fraction: SimScalar::ONE,
                },
                sim_types::SplashZone {
                    radius: SimScalar::from_num(1.5),
                    fraction: SimScalar::HALF,
                },
                sim_types::SplashZone {
                    radius: SimScalar::from_num(2.0),
                    fraction: SimScalar::from_num(0.25),
                },
            ],
            shape: sim_types::SplashShape::Circle,
            friendly_fire: false,
            offset_by_unit_radius: false,
            impact: sim_types::SplashImpact::Target,
            target_radius_below: None,
            cliff: sim_types::SplashCliff::Same,
            strike_target_on_other_level: false,
        }),
        ..friendly_fire_weapon.clone()
    };

    let empty_bundle = |tick: u32| TickBundle {
        tick: Tick(tick),
        commands: Vec::new(),
        state_checksum: None,
    };

    let mut dummy_arch =
        dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    dummy_arch.max_shields = SimScalar::ZERO;
    world.catalog.register(dummy_arch);
    let dummy_id = UnitTypeId(99);

    // 1. Test friendly_fire: true
    {
        // Attacker (Blue) at (10.0, 15.0)
        let attacker = world
            .spawn_unit(
                pulse_bot_id,
                player_blue,
                SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(15)),
            )
            .expect("spawn attacker");
        // Primary target (Red) at (15.0, 15.0)
        let target_red = world
            .spawn_unit(
                dummy_id,
                player_red,
                SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(15)),
            )
            .expect("spawn red target");
        // Ally (Blue) at (15.5, 15.0) - within splash inner radius (dist = 0.5 <= 1.0)
        let ally_blue = world
            .spawn_unit(
                dummy_id,
                player_blue,
                SimVec2::new(SimScalar::from_num(15.5), SimScalar::from_num(15)),
            )
            .expect("spawn blue ally");

        // Give attacker the friendly_fire weapon
        world.catalog.get_mut(pulse_bot_id).unwrap().ground_weapon = Some(friendly_fire_weapon);

        world
            .entities
            .get_mut(&attacker)
            .unwrap()
            .issue_order(UnitOrder::attack(target_red), false)
            .expect("valid authored fixture order or buff");

        let red_hp_before = world.entities.get(&target_red).unwrap().hp;
        let ally_hp_before = world.entities.get(&ally_blue).unwrap().hp;

        for tick in 1..=10 {
            world.step(&empty_bundle(tick));
            if world.entities.get(&target_red).unwrap().hp < red_hp_before {
                break;
            }
        }

        let red_hp_after = world.entities.get(&target_red).unwrap().hp;
        let ally_hp_after = world.entities.get(&ally_blue).unwrap().hp;

        assert!(
            red_hp_after < red_hp_before,
            "Primary red target must take direct hit damage"
        );
        assert!(
            ally_hp_after < ally_hp_before,
            "Blue ally must sustain splash damage when weapon friendly_fire == true"
        );

        // Retire this fixture through the actual lifecycle so captured supply
        // is released before the next independent splash comparison.
        for entity in world.entities.values_mut() {
            entity.hp = SimScalar::ZERO;
        }
        world.reap_dead_and_emit_shatter();
        assert!(world.entities.is_empty());
    }

    // 2. Test friendly_fire: false
    {
        // Attacker (Blue) at (10.0, 15.0)
        let attacker = world
            .spawn_unit(
                pulse_bot_id,
                player_blue,
                SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(15)),
            )
            .expect("spawn attacker 2");
        // Primary target (Red) at (15.0, 15.0)
        let target_red = world
            .spawn_unit(
                dummy_id,
                player_red,
                SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(15)),
            )
            .expect("spawn red target 2");
        // Ally (Blue) at (15.5, 15.0) - within splash inner radius (dist = 0.5 <= 1.0)
        let ally_blue = world
            .spawn_unit(
                dummy_id,
                player_blue,
                SimVec2::new(SimScalar::from_num(15.5), SimScalar::from_num(15)),
            )
            .expect("spawn blue ally 2");

        // Give attacker the enemy-only splash weapon
        world.catalog.get_mut(pulse_bot_id).unwrap().ground_weapon = Some(enemy_only_weapon);

        world
            .entities
            .get_mut(&attacker)
            .unwrap()
            .issue_order(UnitOrder::attack(target_red), false)
            .expect("valid authored fixture order or buff");

        let red_hp_before = world.entities.get(&target_red).unwrap().hp;
        let ally_hp_before = world.entities.get(&ally_blue).unwrap().hp;

        for tick in 11..=20 {
            world.step(&empty_bundle(tick));
            if world.entities.get(&target_red).unwrap().hp < red_hp_before {
                break;
            }
        }

        let red_hp_after = world.entities.get(&target_red).unwrap().hp;
        let ally_hp_after = world.entities.get(&ally_blue).unwrap().hp;

        assert!(
            red_hp_after < red_hp_before,
            "Primary red target must take direct hit damage"
        );
        assert_eq!(
            ally_hp_after, ally_hp_before,
            "Blue ally must remain completely unharmed when weapon friendly_fire == false"
        );
    }
}

/// S-13: a unit-specific upgrade bonus falls off with splash distance like all other damage.
#[test]
fn s13_splash_falloff_scales_stat_bonus_damage() {
    use sim_core::calculate_splash_damage_upgraded;
    use sim_types::{PlayerUpgradeState, UnitStatDeltas};

    let weapon = dummy_weapon_spec(
        SimScalar::from_num(20),
        SimScalar::ZERO,
        SimScalar::from_num(4),
    );
    let target = dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    let splash = SplashSpec {
        requires_weapon_range: false,
        zones: vec![
            sim_types::SplashZone {
                radius: SimScalar::ONE,
                fraction: SimScalar::ONE,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_num(2),
                fraction: SimScalar::HALF,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_num(4),
                fraction: SimScalar::from_num(0.25),
            },
        ],
        shape: sim_types::SplashShape::Circle,
        friendly_fire: false,
        offset_by_unit_radius: false,
        impact: sim_types::SplashImpact::Target,
        target_radius_below: None,
        cliff: sim_types::SplashCliff::Same,
        strike_target_on_other_level: false,
    };
    let mut attacker = PlayerUpgradeState::default();
    attacker.unit_stat_modifiers.insert(
        "shooter".to_owned(),
        UnitStatDeltas {
            bonus_damage_delta: SimScalar::from_num(8),
            ..UnitStatDeltas::default()
        },
    );
    let res = calculate_splash_damage_upgraded(
        &weapon,
        Some("shooter"),
        &attacker,
        &splash,
        SimScalar::from_num(3),
        &target,
        &PlayerUpgradeState::default(),
        SimScalar::ZERO,
        SimScalar::from_num(100),
    )
    .expect("inside the outer radius");
    assert_eq!(
        res.life_damage,
        SimScalar::from_num(8),
        "(20 + 4 + 8) at 25%"
    );
}

/// The researched bonus damage belongs to the weapon's attribute bonus: once, whether one
/// bonus or two apply to the target, and not at all when none does.
#[test]
fn stat_bonus_damage_is_added_once_and_only_with_an_attribute_bonus() {
    use sim_core::calculate_hit_damage_upgraded;
    use sim_types::{PlayerUpgradeState, UnitStatDeltas};

    let weapon = dummy_weapon_spec(
        SimScalar::from_num(10),
        SimScalar::from_num(3),
        SimScalar::from_num(5),
    );
    let mut attacker = PlayerUpgradeState::default();
    attacker.unit_stat_modifiers.insert(
        "shooter".to_owned(),
        UnitStatDeltas {
            bonus_damage_delta: SimScalar::from_num(8),
            ..UnitStatDeltas::default()
        },
    );
    let damage = |attributes| {
        let target = dummy_target_archetype(attributes, SimScalar::ZERO, SimScalar::ZERO);
        calculate_hit_damage_upgraded(
            &weapon,
            Some("shooter"),
            &attacker,
            &target,
            &PlayerUpgradeState::default(),
            SimScalar::ZERO,
            SimScalar::from_num(100),
        )
        .life_damage
    };
    assert_eq!(damage(AttributeFlags::BIOLOGICAL), SimScalar::from_num(10));
    assert_eq!(damage(AttributeFlags::LIGHT), SimScalar::from_num(23));
    assert_eq!(
        damage(AttributeFlags::LIGHT | AttributeFlags::ARMORED),
        SimScalar::from_num(26)
    );
}

/// S-14: per-level attribute bonus follows the attribute the weapon actually has a bonus for.
#[test]
fn s14_bonus_upgrade_follows_the_weapons_attribute_bonus() {
    use sim_core::calculate_hit_damage_upgraded;
    use sim_types::{PlayerUpgradeState, WeaponClassId};

    let mut upgrades = PlayerUpgradeState::default();
    upgrades.weapon_levels.insert(WeaponClassId(1), 2);
    let mut weapon = dummy_weapon_spec(
        SimScalar::from_num(10),
        SimScalar::ZERO,
        SimScalar::from_num(5),
    );
    weapon.bonus_upgrade_per_level = SimScalar::ONE;
    weapon.weapon_class = Some(WeaponClassId(1));

    let damage = |attributes| {
        let target = dummy_target_archetype(attributes, SimScalar::ZERO, SimScalar::ZERO);
        calculate_hit_damage_upgraded(
            &weapon,
            None,
            &upgrades,
            &target,
            &PlayerUpgradeState::default(),
            SimScalar::ZERO,
            SimScalar::from_num(100),
        )
        .life_damage
    };
    assert_eq!(damage(AttributeFlags::LIGHT), SimScalar::from_num(17));
    assert_eq!(
        damage(AttributeFlags::ARMORED),
        SimScalar::from_num(10),
        "no armored bonus means no armored per-level growth"
    );
    assert_eq!(
        damage(AttributeFlags::LIGHT | AttributeFlags::ARMORED),
        SimScalar::from_num(17),
        "only the Light bonus applies, so its per-level bonus is granted once"
    );
}

/// B-14 (plan `2026-11-05-sc2-deviation-fixes` WP6): every attribute bonus that applies gains the
/// per-level upgrade, as each `AttributeBonus` entry of a `StarCraft` II damage effect is upgraded
/// on its own (`liberty` UpgradeData:679, `ParasiteSporeDamage` `AttributeBonus[Massive]`).
#[test]
fn b14_each_applying_attribute_bonus_gains_its_upgrade() {
    use sim_core::calculate_hit_damage_upgraded;
    use sim_types::{PlayerUpgradeState, WeaponClassId};

    let mut upgrades = PlayerUpgradeState::default();
    upgrades.weapon_levels.insert(WeaponClassId(1), 2);
    let mut weapon = dummy_weapon_spec(
        SimScalar::from_num(10),
        SimScalar::from_num(3),
        SimScalar::from_num(5),
    );
    weapon.bonus_upgrade_per_level = SimScalar::ONE;
    weapon.weapon_class = Some(WeaponClassId(1));
    let target = dummy_target_archetype(
        AttributeFlags::LIGHT | AttributeFlags::ARMORED,
        SimScalar::ZERO,
        SimScalar::ZERO,
    );
    let damage = calculate_hit_damage_upgraded(
        &weapon,
        None,
        &upgrades,
        &target,
        &PlayerUpgradeState::default(),
        SimScalar::ZERO,
        SimScalar::from_num(100),
    )
    .life_damage;
    assert_eq!(damage, SimScalar::from_num(22), "10 + (3 + 2) + (5 + 2)");
}

/// B-16: every zone of an area weapon deals its own fraction of the strike, as each entry of
/// `StarCraft` II's `CEffectDamage` `AreaArray` carries a `Radius` and a `Fraction`; the
/// fractions are data, not a fixed 100 / 50 / 25 %. The innermost zone that reaches the unit
/// decides.
#[test]
fn b16_each_splash_zone_deals_its_own_fraction() {
    let weapon = dummy_weapon_spec(SimScalar::from_num(40), SimScalar::ZERO, SimScalar::ZERO);
    let target = dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    let splash = SplashSpec {
        requires_weapon_range: false,
        zones: vec![
            sim_types::SplashZone {
                radius: SimScalar::ONE,
                fraction: SimScalar::ONE,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_num(2),
                fraction: SimScalar::from_num(0.75),
            },
        ],
        shape: sim_types::SplashShape::Circle,
        friendly_fire: false,
        offset_by_unit_radius: false,
        impact: sim_types::SplashImpact::Target,
        target_radius_below: None,
        cliff: sim_types::SplashCliff::Same,
        strike_target_on_other_level: false,
    };
    let at = |distance: f32| {
        calculate_splash_damage(
            &weapon,
            &splash,
            SimScalar::from_f32_lossy(distance),
            &target,
            SimScalar::ZERO,
            SimScalar::from_num(100),
        )
        .map(|resolution| resolution.life_damage)
    };
    assert_eq!(at(0.5), Some(SimScalar::from_num(40)), "inner zone: 100 %");
    assert_eq!(
        at(1.0),
        Some(SimScalar::from_num(40)),
        "a zone's edge is inside it"
    );
    assert_eq!(
        at(1.5),
        Some(SimScalar::from_num(30)),
        "second zone: its 75 %"
    );
    assert_eq!(at(2.0), Some(SimScalar::from_num(30)));
    assert_eq!(at(2.5), None, "beyond the last zone");
}

/// B-16: an area weapon with one zone deals its whole fraction to its edge, as the
/// Liberator's anti-air splash does (`AreaArray Radius="1.5" Fraction="1"`, `void`
/// EffectData:2938); three fixed tiers could not express it.
#[test]
fn b16_a_single_zone_deals_full_damage_to_its_edge() {
    let weapon = dummy_weapon_spec(SimScalar::from_num(5), SimScalar::ZERO, SimScalar::ZERO);
    let target = dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    let splash = SplashSpec {
        requires_weapon_range: false,
        zones: vec![sim_types::SplashZone {
            radius: SimScalar::from_num(1.5),
            fraction: SimScalar::ONE,
        }],
        shape: sim_types::SplashShape::Circle,
        friendly_fire: false,
        offset_by_unit_radius: false,
        impact: sim_types::SplashImpact::Target,
        target_radius_below: None,
        cliff: sim_types::SplashCliff::Same,
        strike_target_on_other_level: false,
    };
    let life_damage = calculate_splash_damage(
        &weapon,
        &splash,
        SimScalar::from_num(1.4),
        &target,
        SimScalar::ZERO,
        SimScalar::from_num(100),
    )
    .map(|resolution| resolution.life_damage);
    assert_eq!(life_damage, Some(SimScalar::from_num(5)));
}

/// Fires one shot of `weapon` from a `pulse_bot` at (10, 15) at a red dummy at (14, 15), with
/// red dummies standing at `bystanders`, and returns the life each bystander lost.
fn b18_bystander_losses(weapon: WeaponSpec, bystanders: &[(f32, f32)]) -> Vec<SimScalar> {
    let (mut world, target, ids) = b18_setup(weapon, bystanders);
    let full = world.entities[&target].hp;
    for tick in 1..=40 {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if world.entities[&target].hp < full {
            break;
        }
    }
    assert!(world.entities[&target].hp < full, "the shot must land");
    ids.iter()
        .map(|id| full - world.entities.get(id).map_or(SimScalar::ZERO, |e| e.hp))
        .collect()
}

/// The world of [`b18_bystander_losses`], the attack ordered: the world, the target and the
/// bystanders.
fn b18_setup(
    weapon: WeaponSpec,
    bystanders: &[(f32, f32)],
) -> (
    sim_core::SimWorld,
    sim_types::EntityId,
    Vec<sim_types::EntityId>,
) {
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{PlayerId, UnitOrder};

    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a 64 x 64 map is valid");
    let mut world = sim_fixtures::world(map, 0x0b18);
    let attacker_type = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");
    let mut dummy = dummy_target_archetype(AttributeFlags::LIGHT, SimScalar::ZERO, SimScalar::ZERO);
    dummy.max_shields = SimScalar::ZERO;
    world.catalog.register(dummy);
    world
        .catalog
        .get_mut(attacker_type)
        .expect("pulse_bot")
        .ground_weapon = Some(weapon);
    let at = |x: f32, y: f32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    let attacker = world
        .spawn_unit(attacker_type, PlayerId(0), at(10.0, 15.0))
        .expect("spawn attacker");
    let target = world
        .spawn_unit(UnitTypeId(99), PlayerId(1), at(14.0, 15.0))
        .expect("spawn target");
    let ids: Vec<_> = bystanders
        .iter()
        .map(|&(x, y)| {
            world
                .spawn_unit(UnitTypeId(99), PlayerId(1), at(x, y))
                .expect("spawn bystander")
        })
        .collect();
    world
        .entities
        .get_mut(&attacker)
        .expect("attacker")
        .issue_order(UnitOrder::attack(target), false)
        .expect("valid attack order");
    (world, target, ids)
}

/// A weapon of 40 damage, `strikes` strikes landing together, with a line splash of one zone
/// of radius 0.5.
fn b18_line_weapon(line: sim_types::SplashLine, strikes: u8) -> WeaponSpec {
    WeaponSpec {
        max_range: SimScalar::from_num(10),
        range_slop: SimScalar::ONE,
        firing_arc: SimAngle::from_degrees(360),
        acquire_arc: SimAngle::from_degrees(360),
        attacks_count: strikes,
        splash: Some(SplashSpec {
            requires_weapon_range: false,
            zones: vec![sim_types::SplashZone {
                radius: SimScalar::HALF,
                fraction: SimScalar::ONE,
            }],
            shape: sim_types::SplashShape::Line(line),
            friendly_fire: false,
            offset_by_unit_radius: false,
            impact: sim_types::SplashImpact::Target,
            target_radius_below: None,
            cliff: sim_types::SplashCliff::Same,
            strike_target_on_other_level: false,
        }),
        ..dummy_weapon_spec(SimScalar::from_num(40), SimScalar::ZERO, SimScalar::ZERO)
    }
}

/// A line of `offsets` from `origin` along `axis`.
fn b18_line(
    origin: sim_types::SplashLineOrigin,
    axis: sim_types::SplashLineAxis,
    offsets: &[i32],
) -> sim_types::SplashLine {
    sim_types::SplashLine {
        count: None,
        origin,
        axis,
        offsets: offsets.iter().copied().map(SimScalar::from_i32).collect(),
        period_ticks: 0,
    }
}

/// Steps the world of [`b18_setup`] until the target is struck and `extra` ticks more; returns,
/// per bystander, the tick after the target's strike on which it first lost life, if it did,
/// and its total loss.
fn b85_strike_ticks(
    weapon: WeaponSpec,
    bystanders: &[(f32, f32)],
    extra: u32,
) -> Vec<(Option<u32>, SimScalar)> {
    let (mut world, target, ids) = b18_setup(weapon, bystanders);
    let full = world.entities[&target].hp;
    let mut struck_on = None;
    let mut first = vec![None; ids.len()];
    for tick in 1..=200 {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if struck_on.is_none() && world.entities[&target].hp < full {
            struck_on = Some(tick);
        }
        let Some(start) = struck_on else {
            continue;
        };
        for (slot, id) in first.iter_mut().zip(&ids) {
            if slot.is_none() && world.entities[id].hp < full {
                *slot = Some(tick - start);
            }
        }
        if tick - start >= extra {
            break;
        }
    }
    assert!(struck_on.is_some(), "the shot must land");
    first
        .into_iter()
        .zip(&ids)
        .map(|(tick, id)| (tick, full - world.entities[id].hp))
        .collect()
}

/// B-85: a line whose searches are spaced (the Lurker's spines, 0.125 Normal s apart, `void`
/// EffectData:297-307; the owner's note on Q0064 allows 2 ticks) lands its first search on the
/// release tick and each later one `period_ticks` after the one before, in offset order; a unit
/// inside several searches is struck once, by the first that reaches it.
#[test]
fn b85_a_spaced_line_lands_its_searches_period_ticks_apart() {
    let mut line = b18_line(
        sim_types::SplashLineOrigin::Attacker,
        sim_types::SplashLineAxis::Along,
        &[1, 2, 3, 4, 5, 6, 7],
    );
    line.period_ticks = 2;
    // Searches at x = 11, 12, …, 17 land 0, 2, …, 12 ticks after the release; the attacker
    // fires again 20 ticks later, after the whole line.
    let traces = b85_strike_ticks(
        b18_line_weapon(line, 1),
        &[(11.0, 15.0), (13.0, 15.9), (16.5, 15.0), (14.0, 16.5)],
        14,
    );
    let forty = SimScalar::from_num(40);
    assert_eq!(
        traces[0],
        (Some(0), forty),
        "first search, on the release tick"
    );
    assert_eq!(
        traces[1],
        (Some(4), forty),
        "only the third search reaches it, 4 ticks later"
    );
    assert_eq!(
        traces[2],
        (Some(10), forty),
        "inside the sixth and seventh searches, struck once by the sixth"
    );
    assert_eq!(traces[3], (None, SimScalar::ZERO), "off the line");
}

/// B-85: a spaced line's later searches end with its attacker (`PeriodicValidator`
/// `CasterIsAliveandBurrowedLurker`, `voidmulti` EffectData:813).
#[test]
fn b85_a_spaced_line_ends_when_its_attacker_dies() {
    let mut line = b18_line(
        sim_types::SplashLineOrigin::Attacker,
        sim_types::SplashLineAxis::Along,
        &[1, 2, 3, 4, 5, 6, 7],
    );
    line.period_ticks = 2;
    let (mut world, target, ids) =
        b18_setup(b18_line_weapon(line, 1), &[(11.0, 15.0), (16.5, 15.0)]);
    let attacker = *world
        .entities
        .iter()
        .find(|(_, e)| e.owner == sim_types::PlayerId(0))
        .expect("the attacker")
        .0;
    let full = world.entities[&target].hp;
    let mut tick = 1;
    while world.entities[&target].hp == full {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        tick += 1;
        assert!(tick < 100, "the shot must land");
    }
    world.entities.get_mut(&attacker).expect("attacker").hp = SimScalar::ZERO;
    for _ in 0..14 {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        tick += 1;
    }
    assert!(world.entities[&ids[0]].hp < full, "the first search landed");
    assert_eq!(
        world.entities[&ids[1]].hp, full,
        "the later searches died with the attacker"
    );
}

/// B-18: a line along the attack from the attacker (the Hellion's flame and the Lurker's
/// spines: `WhichLocation SourcePoint`, offsets `0,-d,0`) strikes units on the line in front
/// of and behind the target, not a unit beside the target, and strikes a unit inside two of
/// its searches once (`noMarkers`).
#[test]
fn b18_a_line_along_the_attack_strikes_the_line_once() {
    let line = b18_line(
        sim_types::SplashLineOrigin::Attacker,
        sim_types::SplashLineAxis::Along,
        &[1, 2, 3, 4, 5, 6, 7],
    );
    let losses = b18_bystander_losses(
        b18_line_weapon(line, 1),
        &[(12.0, 15.0), (16.5, 15.0), (14.0, 16.5)],
    );
    let forty = SimScalar::from_num(40);
    assert_eq!(losses[0], forty, "on the line in front of the target");
    assert_eq!(
        losses[1], forty,
        "behind the target, inside two searches, struck once"
    );
    assert_eq!(
        losses[2],
        SimScalar::ZERO,
        "beside the target, off the line"
    );
}

/// B-18: a line across the attack centred on the target (the Colossus' sweep:
/// `WhichLocation TargetPoint`, offsets `d,0,0`) strikes units beside the target, not a unit
/// behind it.
#[test]
fn b18_a_line_across_the_attack_strikes_beside_the_target() {
    let line = b18_line(
        sim_types::SplashLineOrigin::Target,
        sim_types::SplashLineAxis::Across,
        &[-1, 0, 1],
    );
    let losses = b18_bystander_losses(
        b18_line_weapon(line, 1),
        &[(14.0, 16.0), (14.0, 14.0), (15.5, 15.0)],
    );
    let forty = SimScalar::from_num(40);
    assert_eq!(losses[0], forty, "beside the target, one side");
    assert_eq!(losses[1], forty, "beside the target, the other side");
    assert_eq!(
        losses[2],
        SimScalar::ZERO,
        "behind the target, off the line"
    );
}

/// B-82: a weapon with a structure strike deals that strike, and only it, to a structure; its
/// armour rule follows the strike (`VolatileBurstU2` `ArmorReduction` 0, `liberty`
/// EffectData:1063), while a unit still takes the weapon's own strike and bonuses.
#[test]
fn b82_a_structure_strike_replaces_the_strike_against_structures() {
    let mut weapon = dummy_weapon_spec(
        SimScalar::from_num(16),
        SimScalar::ZERO,
        SimScalar::from_num(19),
    );
    weapon.structure_strike = Some(sim_types::StructureStrike {
        damage: SimScalar::from_num(80),
        upgrade_per_level: SimScalar::from_num(5),
        ignores_armor: true,
    });
    let structure = dummy_target_archetype(
        AttributeFlags::STRUCTURE | AttributeFlags::ARMORED | AttributeFlags::LIGHT,
        SimScalar::from_num(3),
        SimScalar::from_num(2),
    );
    let unit = dummy_target_archetype(
        AttributeFlags::LIGHT,
        SimScalar::from_num(1),
        SimScalar::ZERO,
    );
    let life = SimScalar::from_num(1000);

    let on_structure = calculate_hit_damage(&weapon, &structure, SimScalar::ZERO, life);
    assert_eq!(
        on_structure.life_damage,
        SimScalar::from_num(80),
        "80, no bonus, no armour"
    );
    let on_shields = calculate_hit_damage(&weapon, &structure, SimScalar::from_num(100), life);
    assert_eq!(
        on_shields.shield_damage,
        SimScalar::from_num(80),
        "no shield armour either"
    );
    let on_unit = calculate_hit_damage(&weapon, &unit, SimScalar::ZERO, life);
    assert_eq!(
        on_unit.life_damage,
        SimScalar::from_num(34),
        "16 + 19 Light - 1 armour"
    );

    weapon.structure_strike = weapon
        .structure_strike
        .map(|strike| sim_types::StructureStrike {
            ignores_armor: false,
            ..strike
        });
    let armoured = calculate_hit_damage(&weapon, &structure, SimScalar::ZERO, life);
    assert_eq!(
        armoured.life_damage,
        SimScalar::from_num(77),
        "80 - 3 armour"
    );
}

/// A weapon of 40 damage with a circular splash of one zone of radius 1, centred on the
/// target's edge facing the attacker when `offset` is set.
fn q0063_circle_weapon(offset: bool) -> WeaponSpec {
    WeaponSpec {
        max_range: SimScalar::from_num(10),
        range_slop: SimScalar::ONE,
        firing_arc: SimAngle::from_degrees(360),
        acquire_arc: SimAngle::from_degrees(360),
        splash: Some(SplashSpec {
            requires_weapon_range: false,
            zones: vec![sim_types::SplashZone {
                radius: SimScalar::ONE,
                fraction: SimScalar::ONE,
            }],
            shape: sim_types::SplashShape::Circle,
            friendly_fire: false,
            offset_by_unit_radius: offset,
            impact: sim_types::SplashImpact::Target,
            target_radius_below: None,
            cliff: sim_types::SplashCliff::Same,
            strike_target_on_other_level: false,
        }),
        ..dummy_weapon_spec(SimScalar::from_num(40), SimScalar::ZERO, SimScalar::ZERO)
    }
}

/// Q0063 (option 3): a zone reaches a unit when any part of it lies inside, so the distance is
/// measured to the unit's edge (`centre distance − radius ≤ R`), as `StarCraft` II's area
/// searches test each unit's collision circle. The bystanders have radius 0.5: one centred 1.4
/// from the target (edge 0.9) is struck by a zone of 1, one centred 1.6 away (edge 1.1) is not.
#[test]
fn q0063_a_zone_reaches_a_units_edge() {
    let losses = b18_bystander_losses(q0063_circle_weapon(false), &[(14.0, 16.4), (14.0, 13.4)]);
    assert_eq!(
        losses[0],
        SimScalar::from_num(40),
        "edge 0.9 from the target's centre"
    );
    assert_eq!(
        losses[1],
        SimScalar::ZERO,
        "edge 1.1 from the target's centre"
    );
}

/// Q0063 (option 4): a weapon whose damage effect keeps `OffsetByUnitRadius` (the default,
/// `core` EffectData:128) centres its area on the target's edge facing the attacker, 0.5 nearer
/// the attacker for this target of radius 0.5. The attacker stands at (10, 15), the target at
/// (14, 15): a bystander at (12.2, 15) is struck (edge 0.8 from (13.5, 15)), one at (15.3, 15)
/// is not (edge 1.3); without the offset it is the other way round.
#[test]
fn q0063_offset_by_unit_radius_centres_the_area_on_the_near_edge() {
    let bystanders = [(12.2, 15.0), (15.3, 15.0)];
    let forty = SimScalar::from_num(40);
    let offset = b18_bystander_losses(q0063_circle_weapon(true), &bystanders);
    assert_eq!(
        offset,
        vec![forty, SimScalar::ZERO],
        "centred on the near edge"
    );
    let centred = b18_bystander_losses(q0063_circle_weapon(false), &bystanders);
    assert_eq!(
        centred,
        vec![SimScalar::ZERO, forty],
        "centred on the target"
    );
}
