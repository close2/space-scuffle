//! # Integration Tests: AttackMove & Threat Priority
//!
//! Verifies:
//! 1. Units on `AttackMove` engage hostile units entering scan range, destroy them, and automatically resume marching to destination.
//! 2. Threat priority evaluation: Armed combatants (Priority 20) take precedence over passive structures (Priority 11).
//! 3. Dual-weapon selection: Chooses ground weapon for ground, air weapon for air, and highest DPS weapon for CliffWalker.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown,
    clippy::too_many_lines
)]

use sim_core::catalog::{AcquireLevel, AcquireTieBreak, PrimaryWeapon};
use sim_core::UnitArchetype;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::AttributeBonuses;
use sim_types::Supply;
use sim_types::{
    AnimState, ArchetypeCapabilities, AttributeFlags, EntityId, FactionId, MoverType,
    PlayerCommand, PlayerId, ShapeKind, SilhouetteClass, SimAngle, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId, WeaponSpec, WeaponVisualKind,
};
use std::collections::BTreeMap;

fn empty_bundle(tick: u32) -> TickBundle {
    TickBundle {
        tick: Tick(tick),
        commands: Vec::new(),
        state_checksum: None,
    }
}

/// Test 4: Squad marching via AttackMove halts to destroy ambushing wave, then automatically
/// resumes toward target coordinates without resetting or requiring a new player command.
#[test]
fn test_attack_move_wave_engages_and_resumes_destination() {
    let width = 32;
    let height = 32;
    let map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0xACE);

    let player_blue = PlayerId(0);
    let player_red = PlayerId(1);

    let pulse_bot_id = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");

    // Spawn 2 blue units at (4.0, 16.0)
    let b1 = world
        .spawn_unit(
            pulse_bot_id,
            player_blue,
            SimVec2::new(SimScalar::from_num(4), SimScalar::from_num(15)),
        )
        .expect("spawn b1");
    let b2 = world
        .spawn_unit(
            pulse_bot_id,
            player_blue,
            SimVec2::new(SimScalar::from_num(4), SimScalar::from_num(17)),
        )
        .expect("spawn b2");

    // Spawn 1 low-health enemy at (12.0, 16.0) directly along the marching path
    let enemy_id = world
        .spawn_unit(
            pulse_bot_id,
            player_red,
            SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(16)),
        )
        .expect("spawn enemy");
    // Set enemy health low so it dies quickly in battle
    world.entities.get_mut(&enemy_id).unwrap().hp = SimScalar::from_num(10);

    let march_destination = SimVec2::new(SimScalar::from_num(26), SimScalar::from_num(16));

    // Order blue units to AttackMove to (26.0, 16.0)
    for &id in &[b1, b2] {
        world
            .entities
            .get_mut(&id)
            .unwrap()
            .issue_order(
                UnitOrder::AttackMove {
                    target: march_destination,
                },
                false,
            )
            .expect("valid authored fixture order or buff");
    }

    // Step simulation
    let mut enemy_killed = false;
    let mut resumed_marching = false;

    for tick in 1..=200 {
        world.step(&empty_bundle(tick));

        if !world.entities.contains_key(&enemy_id) {
            enemy_killed = true;
        }

        if enemy_killed {
            let u1 = world.entities.get(&b1).unwrap();
            // Confirm the front order resumed to AttackMove or unit moved past the ambush point
            if u1.position.x > SimScalar::from_num(15) {
                resumed_marching = true;
                break;
            }
        }
    }

    assert!(
        enemy_killed,
        "Ambushing enemy must be destroyed by AttackMove squad"
    );
    assert!(
        resumed_marching,
        "Squad must automatically resume marching toward destination after defeating enemy"
    );
}

/// B-112: an attack-move that chased an acquired target and killed it walks on to its far goal.
/// The chase's progress memory measured the distance to the target, a few world units; the
/// resumed walk measured against that never gained ground and gave the order up after
/// `STALL_ABANDON_TICKS` (ten seconds), half way to its goal, with a `NoProgress` outcome.
#[test]
fn an_attack_move_resumed_after_a_chase_reaches_its_far_goal() {
    let map = GameMap::new(112, 32, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0xB106);
    let pulse_bot_id = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");
    let at = |x: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(16));
    let walker = world
        .spawn_unit(pulse_bot_id, PlayerId(0), at(4))
        .expect("spawn walker");
    // Inside the walker's scan range (5.5, edge to edge) and outside its weapon's (5.0): it
    // chases before it fires.
    let enemy = world
        .spawn_unit(
            pulse_bot_id,
            PlayerId(1),
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(16)),
        )
        .expect("spawn enemy");
    world.entities.get_mut(&enemy).expect("spawned").hp = SimScalar::from_num(1);
    let destination = at(100);
    world
        .entities
        .get_mut(&walker)
        .expect("spawned")
        .issue_order(
            UnitOrder::AttackMove {
                target: destination,
            },
            false,
        )
        .expect("valid authored fixture order");
    let mut chased = false;
    for tick in 1..=1200 {
        world.step(&empty_bundle(tick));
        chased |= matches!(
            world.entities[&walker].order_queue.front(),
            Some(UnitOrder::AttackTarget { .. })
        );
        assert!(
            world.route_outcomes().is_empty(),
            "tick {tick}: {:?}",
            world.route_outcomes()
        );
        if world.entities[&walker].order_queue.is_empty() {
            break;
        }
    }
    assert!(chased, "the walker engaged the enemy on its way");
    assert!(!world.entities.contains_key(&enemy), "the enemy died");
    let walker = &world.entities[&walker];
    assert!(walker.order_queue.is_empty(), "{:?}", walker.order_queue);
    assert!(
        walker.position.distance(destination) <= SimScalar::ONE,
        "the walker stopped at {:?}, short of {destination:?}",
        walker.position
    );
}

/// Test 5: Threat Priority logic selects active armed combatants (Priority 20)
/// over closer passive domes (Priority 11).
#[test]
fn test_threat_priority_combatants_before_passive_structures() {
    let width = 32;
    let height = 32;
    let map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0xF00D);

    let player_blue = PlayerId(0);
    let player_red = PlayerId(1);

    let pulse_bot_id = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");
    let dome_id = world
        .catalog
        .id_by_slug("assembly_bay_dome")
        .expect("assembly_bay_dome");

    // Blue unit at (5.0, 16.0)
    let blue_id = world
        .spawn_unit(
            pulse_bot_id,
            player_blue,
            SimVec2::new(SimScalar::from_num(5), SimScalar::from_num(16)),
        )
        .expect("spawn blue");

    // Red Passive Structure at (9, 15) - Closer (distance ~4.0)
    let dome_ent_id = world
        .spawn_structure(dome_id, player_red, 9, 15)
        .expect("spawn red dome");

    // Red Armed Combatant at (11.0, 16.0) - Farther (distance ~6.0), within scan range 9.0
    let combatant_ent_id = world
        .spawn_unit(
            pulse_bot_id,
            player_red,
            SimVec2::new(SimScalar::from_num(11), SimScalar::from_num(16)),
        )
        .expect("spawn red combatant");

    // Issue AttackMove order to Blue
    world
        .entities
        .get_mut(&blue_id)
        .unwrap()
        .issue_order(
            UnitOrder::AttackMove {
                target: SimVec2::new(SimScalar::from_num(25), SimScalar::from_num(16)),
            },
            false,
        )
        .expect("valid authored fixture order or buff");

    // Step 1 tick for target acquisition
    world.step(&empty_bundle(1));

    let blue_ent = world.entities.get(&blue_id).unwrap();
    // Blue unit must have pushed AttackTarget targeting the armed combatant, not the closer dome!
    let front_order = blue_ent.order_queue.front();
    assert_eq!(
        front_order,
        Some(&UnitOrder::AttackTarget {
            target: combatant_ent_id,
            origin: sim_types::AttackOrigin::Acquired,
        }),
        "Unit must prioritize armed combatant (Priority 20) over closer passive structure (Priority 11)"
    );

    let _ = dome_ent_id;
}

/// Test 6: Dual Weapon selection for Ground, Air, and CliffWalker (Colossus hybrid).
#[test]
fn test_dual_weapon_ground_air_and_cliffwalker_selection() {
    let ground_weapon = WeaponSpec {
        key: sim_types::WeaponKey::default(),
        name: "Twin Flak Cannons (Ground)".to_string(),
        visual_kind: WeaponVisualKind::Hitscan,
        target_flags: AttributeFlags::all(),
        acquire_excludes: AttributeFlags::empty(),
        min_range: SimScalar::ZERO,
        max_range: SimScalar::from_num(5),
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
        period_ticks: 10, // DPS = 1000
        damage_point_ticks: 1,
        backswing_ticks: 2,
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
    };

    let air_weapon_high_dps = WeaponSpec {
        key: sim_types::WeaponKey::default(),
        name: "Heavy Sky Piercer (Air)".to_string(),
        visual_kind: WeaponVisualKind::Hitscan,
        target_flags: AttributeFlags::all(),
        acquire_excludes: AttributeFlags::empty(),
        min_range: SimScalar::ZERO,
        max_range: SimScalar::from_num(7),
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
        base_damage: SimScalar::from_num(25),
        attribute_bonuses: AttributeBonuses::NONE,
        attacks_count: 1,
        first_strike_delay_ticks: 0,
        strike_interval_ticks: 0,
        uneven_strike_intervals: None,
        followup_max_distance: None,
        channeled: false,
        period_ticks: 10, // DPS = 2500
        damage_point_ticks: 1,
        backswing_ticks: 2,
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
    };

    let arch = UnitArchetype {
        unit_type_id: UnitTypeId(50),
        slug: "dual_goliath".to_string(),
        name: "dual_goliath".to_string(),
        faction: FactionId(0),
        display_name: "Dual Goliath".to_string(),
        lore_description: "Dual ground/air walker".to_string(),
        sc2_inspiration: None,
        showcase_hero: false,
        showcase_order: None,
        overclock: None,
        harvester: None,
        is_resource_dropoff: false,
        capabilities: ArchetypeCapabilities::default(),
        veo_prompts: BTreeMap::default(),
        shape: ShapeKind::UnitSphere,
        silhouette: SilhouetteClass::HeavyHex,
        default_locomotion: sim_types::StanceLocomotion {
            mover_type: MoverType::Ground,
            max_speed: SimScalar::from_num(0.1),
            acceleration: SimScalar::from_num(0.1),
            deceleration: SimScalar::from_num(0.1),
            turn_rate: SimAngle::from_degrees(360),
            turn_before_move: false,
            stationary_turn_rate: SimAngle::from_degrees(360),
            terrain_radius: SimScalar::from_num(0.6),
            lateral_acceleration: None,
        },
        attributes: AttributeFlags::ARMORED,
        max_hp: SimScalar::from_num(150),
        max_shields: SimScalar::ZERO,
        max_energy: SimScalar::ZERO,
        start_energy: SimScalar::ZERO,
        life_armor: SimScalar::ONE,
        shield_armor: SimScalar::ZERO,
        hp_regen_per_tick: SimScalar::ZERO,
        hp_regen_delay_ticks: 0,
        shield_regen_per_tick: SimScalar::ZERO,
        shield_regen_delay_ticks: None,
        energy_regen_per_tick: SimScalar::ZERO,
        collision_radius: SimScalar::from_num(0.6),
        look_radius: None,
        separation_radius: SimScalar::from_num(0.7),
        push_priority: 30,
        sight_radius: SimScalar::from_num(9),
        scan_range: SimScalar::from_num(9),
        attack_target_priority: 20,
        always_a_threat: false,
        acquire_level: AcquireLevel::Offensive,
        primary_weapon: PrimaryWeapon::Either,
        acquire_tie_break: AcquireTieBreak::Closest,
        mineral_cost: 150,
        gas_cost: 50,
        supply_cost: Supply::whole(2),
        supply_provided: Supply::ZERO,
        cargo_size: 1,
        build_time_ticks: 500,
        weapon: None,
        ground_weapon: Some(ground_weapon.clone()),
        air_weapon: Some(air_weapon_high_dps.clone()),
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
    };

    // 1. Target Ground -> Chooses Ground weapon
    let w_ground = arch
        .weapon_against(MoverType::Ground, None)
        .expect("ground weapon");
    assert_eq!(w_ground.name, ground_weapon.name);

    // 2. Target Air -> Chooses Air weapon
    let w_air = arch
        .weapon_against(MoverType::Air, None)
        .expect("air weapon");
    assert_eq!(w_air.name, air_weapon_high_dps.name);

    // 3. Target CliffWalker (Colossus) -> Chooses Air weapon because air DPS (2500) > ground DPS (1000)
    let w_colossus = arch
        .weapon_against(MoverType::CliffWalker, None)
        .expect("cliffwalker weapon");
    assert_eq!(
        w_colossus.name, air_weapon_high_dps.name,
        "CliffWalker must select the higher DPS weapon (Air Weapon DPS 2500 vs Ground DPS 1000)"
    );

    // 4. Test tie-breaker favoring ground weapon:
    let air_weapon_low_dps = WeaponSpec {
        name: "Pea Shooter (Air)".to_string(),
        base_damage: SimScalar::from_num(5),
        period_ticks: 10, // DPS = 500
        ..air_weapon_high_dps.clone()
    };
    let mut arch_low_air = arch.clone();
    arch_low_air.air_weapon = Some(air_weapon_low_dps);

    let w_colossus_tie = arch_low_air
        .weapon_against(MoverType::CliffWalker, None)
        .expect("cliffwalker weapon");
    assert_eq!(
        w_colossus_tie.name, ground_weapon.name,
        "CliffWalker must select Ground weapon when Ground DPS (1000) > Air DPS (500)"
    );
}

/// Verifies that in the default battle sandbox, issuing AttackMove to (45, 32) directs all 12 mobile Blue
/// units East along the intended corridor with zero errant detours, while Blue structures remain immobile.
#[test]
fn test_default_battle_sandbox_attack_move_no_errant_unit_path() {
    let mut world =
        sim_fixtures::default_battle_sandbox().expect("invariant: the default sandbox builds");
    let player_blue = PlayerId(0);
    let target = SimVec2::new(SimScalar::from_num(45), SimScalar::from_num(32));

    // Mirror lab_ui.rs issue_sandbox_command:
    let entities: Vec<EntityId> = world
        .entities
        .values()
        .filter(|e| e.owner == player_blue && !e.is_immobile)
        .map(|e| e.id)
        .collect();

    // Verify there are exactly 12 mobile Blue units
    assert_eq!(entities.len(), 12);

    let cmd = PlayerCommand {
        player_id: player_blue,
        entities,
        order: UnitOrder::AttackMove { target },
        queue: false,
    };

    let bundle = TickBundle {
        tick: Tick(1),
        commands: vec![cmd],
        state_checksum: None,
    };

    world.step(&bundle);

    // On tick 1, every mobile Blue unit moves towards the target.
    for id in 1..=12 {
        let e = world
            .entities
            .get(&EntityId(id))
            .expect("blue mobile unit must exist");
        assert!(
            e.velocity.x > SimScalar::ZERO,
            "EntityId({}) should have positive x-velocity towards target, got {:?}",
            id,
            e.velocity.x
        );
    }

    // Verify Blue structures remain immobile
    for s_id in 23..=25 {
        let s = world
            .entities
            .get(&EntityId(s_id))
            .expect("blue structure must exist");
        assert!(s.is_immobile);
        assert_eq!(s.velocity, SimVec2::ZERO);
        assert_eq!(s.current_anim, AnimState::Idle);
    }

    // Step across ticks 2..=120 and assert bounds
    for tick in 2..=120 {
        world.step(&empty_bundle(tick));

        for id in 1..=12 {
            if let Some(e) = world.entities.get(&EntityId(id)) {
                assert!(
                    e.position.y <= SimScalar::from_num(43)
                        && e.position.y >= SimScalar::from_num(21),
                    "Tick {}: EntityId({}) strayed out of bounds at {:?}",
                    tick,
                    id,
                    e.position
                );
                if id == 11 {
                    assert!(
                        e.position.y <= SimScalar::from_num(35)
                            && e.position.y >= SimScalar::from_num(29),
                        "Tick {}: EntityId(11) strayed off East marching corridor at {:?}",
                        tick,
                        e.position
                    );
                }
            }
        }

        for s_id in 23..=25 {
            let s = world
                .entities
                .get(&EntityId(s_id))
                .expect("blue structure must exist");
            assert!(s.is_immobile);
            assert_eq!(s.velocity, SimVec2::ZERO);
            assert_eq!(s.current_anim, AnimState::Idle);
        }
    }
}

/// Test: In the default battle sandbox, Blue forces marching East trigger Red Zealot melee charges,
/// acquiring targets (including Armored units) and retaliating when fired upon.
#[test]
fn test_default_battle_sandbox_red_zealots_charge_and_retaliate_against_blue() {
    let mut world =
        sim_fixtures::default_battle_sandbox().expect("invariant: the default sandbox builds");

    // Order all Blue mobile units to AttackMove East towards (50.0, 32.0)
    let march_target = SimVec2::new(SimScalar::from_num(50), SimScalar::from_num(32));
    for entity in world.entities.values_mut() {
        if entity.owner == PlayerId(0) && !entity.is_immobile {
            entity
                .issue_order(
                    UnitOrder::AttackMove {
                        target: march_target,
                    },
                    false,
                )
                .expect("valid authored fixture order or buff");
        }
    }

    let initial_red_hp_sum: SimScalar = world
        .entities
        .values()
        .filter(|e| e.owner == PlayerId(1))
        .map(|e| e.hp)
        .fold(SimScalar::ZERO, |acc, hp| acc + hp);
    let initial_blue_hp_sum: SimScalar = world
        .entities
        .values()
        .filter(|e| e.owner == PlayerId(0))
        .map(|e| e.hp)
        .fold(SimScalar::ZERO, |acc, hp| acc + hp);

    let mut red_charged_west = false;
    let mut red_acquired_armored = false;

    // Step 320 ticks (12.8 seconds of battle to traverse the 30-unit distance and engage)
    for tick in 1..=320 {
        world.step(&empty_bundle(tick));

        // Check Red melee units (EntityId 13..=20 initially at x=45.0)
        for id in 13..=20 {
            if let Some(entity) = world.entities.get(&EntityId(id)) {
                if entity.position.x < SimScalar::from_num(44) {
                    red_charged_west = true;
                }
                if let Some(target_id) = entity.current_target {
                    if let Some(target) = world.entities.get(&target_id) {
                        if let Ok(target_arch) = world.catalog.get(target.unit_type_id) {
                            if target_arch.attributes.contains(AttributeFlags::ARMORED) {
                                red_acquired_armored = true;
                            }
                        }
                    }
                }
            }
        }
    }

    assert!(
        red_charged_west,
        "Red melee units must charge West toward oncoming Blue forces"
    );

    let final_red_hp_sum: SimScalar = world
        .entities
        .values()
        .filter(|e| e.owner == PlayerId(1))
        .map(|e| e.hp)
        .fold(SimScalar::ZERO, |acc, hp| acc + hp);
    let final_blue_hp_sum: SimScalar = world
        .entities
        .values()
        .filter(|e| e.owner == PlayerId(0))
        .map(|e| e.hp)
        .fold(SimScalar::ZERO, |acc, hp| acc + hp);

    assert!(
        final_red_hp_sum < initial_red_hp_sum,
        "Red forces must take damage during battle"
    );
    assert!(
        final_blue_hp_sum < initial_blue_hp_sum,
        "Blue forces must take damage during battle"
    );

    // Verify Red units are able to acquire targets (combat engaged)
    let red_has_targets = (13..=22).any(|id| {
        world
            .entities
            .get(&EntityId(id))
            .is_some_and(|e| e.current_target.is_some())
    });
    assert!(
        red_has_targets || red_acquired_armored,
        "Red forces must engage Blue forces"
    );
}

/// Test: Physical projectile speeds require finite flight time and disjoint with 0 damage
/// when the target is loaded into a transport craft mid-flight.
#[test]
fn test_projectile_speed_and_cargo_pickup_disjoint() {
    let width = 32;
    let height = 32;
    let map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0xD15);

    let rhino_id = world
        .catalog
        .id_by_slug("rhino_beetle")
        .expect("rhino_beetle");
    let pulse_id = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");

    // Spawn shooter at (10.0, 16.0)
    let shooter_id = world
        .spawn_unit(
            rhino_id,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(16)),
        )
        .expect("spawn shooter");

    // Spawn target at (15.0, 16.0) - distance 5.0
    let target_id = world
        .spawn_unit(
            pulse_id,
            PlayerId(1),
            SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(16)),
        )
        .expect("spawn target");

    let initial_hp = world.entities.get(&target_id).unwrap().hp;

    // Issue AttackTarget
    world
        .entities
        .get_mut(&shooter_id)
        .unwrap()
        .issue_order(UnitOrder::attack(target_id), false)
        .expect("valid authored fixture order or buff");

    // Step until projectile is launched
    let mut proj_launched = false;
    let mut tick = 1;
    while tick <= 20 {
        world.step(&empty_bundle(tick));
        if !world.projectiles.is_empty() {
            proj_launched = true;
            break;
        }
        tick += 1;
    }

    assert!(proj_launched, "Projectile must be launched by shooter");
    assert_eq!(
        world.projectiles.len(),
        1,
        "Exactly one projectile in flight"
    );

    // Mid-flight pickup uses a real same-owner carrier outside this battle's acquisition range.
    let passenger = &world.entities[&target_id];
    let transport_id = world
        .spawn_unit(
            passenger.unit_type_id,
            passenger.owner,
            SimVec2::new(SimScalar::from_num(30), SimScalar::from_num(30)),
        )
        .expect("valid isolated carrier placement");
    world
        .try_load_unit_into_transport(target_id, transport_id)
        .expect("real carrier must accept passenger");
    assert!(
        world
            .entities
            .get(&target_id)
            .unwrap()
            .is_loaded_in_transport(),
        "Target unit must have is_loaded_in_transport = true"
    );

    // Step until projectile impacts / despawns (at speed 0.64, distance ~4.0 takes ~7 ticks)
    for t in (tick + 1)..=(tick + 15) {
        world.step(&empty_bundle(t));
    }

    // Verify projectile has resolved (finished flight)
    assert!(
        world.projectiles.is_empty(),
        "Active projectile must have resolved"
    );

    // Verify target received 0 damage (disjointed!)
    let target_hp_after = world.entities.get(&target_id).unwrap().hp;
    assert_eq!(
        target_hp_after, initial_hp,
        "Disjointed projectile must inflict 0 damage to unit inside transport"
    );
}

/// Test: All weapons in the unit and structure catalog can target both Light and Armored attributes.
#[test]
fn test_all_catalog_weapons_can_target_armored_and_light_units() {
    let catalog = sim_fixtures::shipped_catalogs().units;
    for arch in catalog.archetypes() {
        if let Some(ref weapon) = arch.weapon {
            assert!(
                weapon.target_flags.contains(AttributeFlags::LIGHT),
                "Weapon for archetype {:?} ({}) must be able to target LIGHT units",
                arch.unit_type_id,
                arch.name
            );
            assert!(
                weapon.target_flags.contains(AttributeFlags::ARMORED),
                "Weapon for archetype {:?} ({}) must be able to target ARMORED units",
                arch.unit_type_id,
                arch.name
            );
        }
    }
}

/// Distance, in world units, the fan-out squad walks before it is judged: 80 ticks at 0.09 per
/// tick, the budget the test was written with.
const MARCH_DISTANCE: f32 = 7.2;

/// Ticks a unit moving at `max_speed` world units per tick needs to walk [`MARCH_DISTANCE`],
/// rounded up.
fn march_ticks_for(max_speed: SimScalar) -> u32 {
    assert!(
        max_speed > SimScalar::ZERO,
        "the marching unit must be mobile"
    );
    SimScalar::from_f32_lossy(MARCH_DISTANCE)
        .checked_div(max_speed)
        .expect("invariant: max_speed is positive, asserted on the line above")
        .saturating_ceil()
        .saturating_to_u32()
}

/// Test: units ordered to a point an immobile friend occupies fan out round it and settle without
/// overlap or gridlock. Restated at the switch-over (plan `2026-11-20-contact-solver` WP6,
/// Amendment 4 item 4, evidence §6.4): the property is judged on the settled clump, not on a
/// spread at a fixed tick. Every unit completes
/// its order touching the clump (an edge gap below a quarter of a world unit, the harness's near
/// pair); the clump grows on the side the units come from, about as far as it grows wide (they
/// take the free places at its edge, `movement::cleanroom::free_places`: nobody walks round the
/// friend to the far side, so no unit stands beyond the point, and none farther from it than
/// three and a half bodies, where a queue of the eight would reach eight);
/// and no pair overlaps beyond D-α's 1 % at rest. Restated again with the free places (owner
/// question Q0284): before them the units pushed round the point until the clump wrapped it, with
/// no empty arc of 220° or more.
#[test]
fn test_move_command_units_fan_out_and_surround_target_point() {
    let width = 64;
    let height = 64;
    let map = GameMap::new(width, height, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0xFA00);

    let pulse_id = world.catalog.id_by_slug("pulse_bot").expect("pulse_bot");
    let target_pos = SimVec2::new(SimScalar::from_num(30), SimScalar::from_num(30));

    // An immobile friend occupies the point.
    let center_id = world
        .spawn_unit(pulse_id, PlayerId(0), target_pos)
        .expect("spawn center");
    world.entities.get_mut(&center_id).unwrap().is_immobile = true;

    // Eight units in a line at x = 22, y = 26 to 34, each with its own Move to the point.
    let mut squad = Vec::new();
    for i in 0..8 {
        let spawn_pos = SimVec2::new(
            SimScalar::from_num(22),
            SimScalar::from_num(26) + SimScalar::from_num(i) * SimScalar::from_f32_lossy(1.1),
        );
        let id = world
            .spawn_unit(pulse_id, PlayerId(0), spawn_pos)
            .expect("spawn unit");
        world
            .entities
            .get_mut(&id)
            .unwrap()
            .issue_order(UnitOrder::Move { target: target_pos }, false)
            .expect("valid authored fixture order or buff");
        squad.push(id);
    }

    // Long enough to settle: the march, as long again, and the friends' way back to their places.
    let march_ticks = march_ticks_for(
        world
            .catalog
            .get(pulse_id)
            .unwrap()
            .default_locomotion
            .max_speed,
    );
    for tick in 1..=2 * march_ticks + 400 {
        world.step(&empty_bundle(tick));
    }

    let radius = world
        .catalog
        .get(pulse_id)
        .unwrap()
        .collision_radius
        .to_f32();
    let mut clump = squad.clone();
    clump.push(center_id);
    let position = |id: &EntityId| world.entities.get(id).unwrap().position;
    for &id in &squad {
        let entity = world.entities.get(&id).unwrap();
        assert!(
            entity.order_queue.is_empty(),
            "unit {id:?} did not complete its order"
        );
        // 1. It touches the clump round the point.
        let nearest_gap = clump
            .iter()
            .filter(|&&other| other != id)
            .map(|other| (position(other) - position(&id)).length().to_f32() - 2.0 * radius)
            .fold(f32::MAX, f32::min);
        assert!(
            nearest_gap < 0.25,
            "unit {id:?} is off the clump by {nearest_gap}"
        );
        // 2. It stands on the side it came from, the west, and near the point.
        let offset = position(&id) - target_pos;
        assert!(
            offset.x.to_f32() < radius,
            "unit {id:?} stands beyond the point, at {offset:?}"
        );
        let off = offset.length().to_f32();
        assert!(
            off < 7.0 * radius,
            "unit {id:?} stands {off} from the point"
        );
    }
    // 3. No pair overlaps beyond D-α at rest (1 % of the radius sum).
    for i in 0..clump.len() {
        for j in (i + 1)..clump.len() {
            let distance = (position(&clump[i]) - position(&clump[j]))
                .length()
                .to_f32();
            let overlap = (2.0 * radius - distance) / (2.0 * radius);
            assert!(
                overlap <= 0.01,
                "{:?} and {:?} overlap by {overlap}",
                clump[i],
                clump[j]
            );
        }
    }
}

/// The armed, mobile ground archetype of lowest id that detects nothing and walks no faster than
/// it can be chased, chosen by capability (charter §3.3), for the B-295 fixtures below.
fn plain_ground_fighter(world: &sim_core::SimWorld) -> UnitTypeId {
    world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && !a.is_detector()
                && a.weapon_against(MoverType::Ground, None).is_some()
        })
        .map(|a| a.unit_type_id)
        .min()
        .expect("invariant: the shipped catalog has an armed ground archetype that detects nothing")
}

/// A 112 × 32 flat world with a walker of player 0 attack-moving east to x = 100 and an enemy
/// of player 1 of the same archetype at x = 10 (inside the walker's scan range), with `enemy_hp`
/// life; returns the world, the walker and the enemy.
fn attack_mover_and_enemy(enemy_hp: i32) -> (sim_core::SimWorld, EntityId, EntityId) {
    let map = GameMap::new(112, 32, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: valid map");
    let mut world = sim_fixtures::world(map, 0xB295);
    let kind = plain_ground_fighter(&world);
    let at = |x: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(16));
    let walker = world
        .spawn_unit(kind, PlayerId(0), at(4))
        .expect("spawn walker");
    let enemy = world
        .spawn_unit(kind, PlayerId(1), at(10))
        .expect("spawn enemy");
    world.entities.get_mut(&enemy).expect("spawned").hp = SimScalar::from_num(enemy_hp);
    world
        .entities
        .get_mut(&walker)
        .expect("spawned")
        .issue_order(UnitOrder::AttackMove { target: at(100) }, false)
        .expect("valid authored fixture order");
    (world, walker, enemy)
}

/// B-295 (the showcase case, P0 #9 from tick 341): an attack-mover whose acquired target died
/// resumes its walk naming no target. Before the fix the ended attack's `current_target` stayed,
/// so the walker walked on naming a dead unit.
#[test]
fn an_attack_mover_whose_target_died_resumes_with_no_stale_target() {
    let (mut world, walker, enemy) = attack_mover_and_enemy(1);
    let mut attacked = false;
    let mut resumed = None;
    for tick in 1..=400 {
        world.step(&empty_bundle(tick));
        let unit = &world.entities[&walker];
        match unit.order_queue.front() {
            Some(UnitOrder::AttackTarget { target, .. }) => {
                assert_eq!(*target, enemy, "tick {tick}: the only enemy");
                attacked = true;
            }
            Some(UnitOrder::AttackMove { .. }) if attacked => {
                resumed = Some((tick, unit.current_target));
                break;
            }
            _ => {}
        }
    }
    assert!(attacked, "the walker engaged the enemy");
    assert!(!world.entities.contains_key(&enemy), "the enemy died");
    let (tick, named) = resumed.expect("the attack-move resumed");
    assert_eq!(
        named, None,
        "tick {tick}: the resumed walk names the dead target"
    );
}

/// B-295 (an unavailable target): an attack-mover whose acquired target became concealed and
/// undetected ends the attack and names no target while it walks on, so nothing reads it as
/// engaged with that live, unavailable unit. Before the fix it kept naming it, and while it
/// stood it counted as anchored in combat.
#[test]
fn an_attack_mover_whose_target_cloaked_resumes_with_no_stale_target() {
    let (mut world, walker, enemy) = attack_mover_and_enemy(10_000);
    let mut engaged_at = None;
    for tick in 1..=200 {
        world.step(&empty_bundle(tick));
        if matches!(
            world.entities[&walker].order_queue.front(),
            Some(UnitOrder::AttackTarget { target, .. }) if *target == enemy
        ) {
            engaged_at = Some(tick);
            break;
        }
    }
    let engaged_at = engaged_at.expect("the walker engaged the enemy");
    assert_eq!(world.entities[&walker].current_target, Some(enemy));
    world.entities.get_mut(&enemy).expect("alive").is_cloaked = true;
    world.step(&empty_bundle(engaged_at + 1));
    let unit = &world.entities[&walker];
    assert!(
        matches!(unit.order_queue.front(), Some(UnitOrder::AttackMove { .. })),
        "the attack on the concealed enemy ended: {:?}",
        unit.order_queue
    );
    assert!(
        world.entities[&enemy].is_alive(),
        "the enemy lives, concealed"
    );
    assert_eq!(
        unit.current_target, None,
        "the walk names the concealed enemy"
    );
}

/// B-303 (plan `2026-11-28-unified-crowd-horizon` §27.6 test 5): a unit attacking an enemy that
/// is then concealed and undetected, and re-ordered by its player to attack-move on the same
/// tick, names no target: the replaced attack takes its `current_target` with it (`D-B303`),
/// and with no candidate in scan acquisition gives it none. Before the fix the re-issued
/// attack-move kept naming the concealed enemy, as nothing in the `Seek` engagement overwrites
/// a name when no enemy is visible.
#[test]
fn a_reissued_attack_move_with_nothing_in_scan_names_no_target() {
    let (mut world, walker, enemy) = attack_mover_and_enemy(10_000);
    let mut engaged_at = None;
    for tick in 1..=200 {
        world.step(&empty_bundle(tick));
        if matches!(
            world.entities[&walker].order_queue.front(),
            Some(UnitOrder::AttackTarget { target, .. }) if *target == enemy
        ) {
            engaged_at = Some(tick);
            break;
        }
    }
    let engaged_at = engaged_at.expect("the walker engaged the enemy");
    assert_eq!(world.entities[&walker].current_target, Some(enemy));
    world.entities.get_mut(&enemy).expect("alive").is_cloaked = true;
    let goal = SimVec2::new(SimScalar::from_num(100), SimScalar::from_num(16));
    world.step(&TickBundle {
        tick: Tick(engaged_at + 1),
        commands: vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![walker],
            order: UnitOrder::AttackMove { target: goal },
            queue: false,
        }],
        state_checksum: None,
    });
    let unit = &world.entities[&walker];
    assert!(
        matches!(unit.order_queue.front(), Some(UnitOrder::AttackMove { .. })),
        "the attack-move replaced the attack: {:?}",
        unit.order_queue
    );
    assert!(
        world.entities[&enemy].is_alive(),
        "the enemy lives, concealed"
    );
    assert_eq!(
        unit.current_target, None,
        "the re-issued attack-move names the concealed enemy"
    );
}
