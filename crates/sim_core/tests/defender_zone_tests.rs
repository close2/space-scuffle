//! A zoned mode through the public tick (plan `2026-12-08-liberator-defender-viking-landing`
//! D-3, §7 P-9 to P-18 and P-32; B-27: 5.0.14's Defender Mode).
//!
//! The defender is a scratch archetype: the first shipped flyer armed only against air, granted
//! a zoned mode with 5.0.14's Defender Mode values (a radius-5 circle, a leash of 9, a reveal of
//! 5.5, a 73-tick entering and 28-tick leaving channel, a range-10 ground cannon firing a
//! missile every 29 ticks and no air weapon), so no rule here names a unit. The targets are
//! shipped rows found by property.

use sim_core::catalog::UnitArchetype;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AttributeFlags, EntityId, ModeDirection,
    ModeZoneSpec, MoverType, PlayerCommand, PlayerId, ShapeKind, SimAngle, SimScalar, SimVec2,
    StanceOrders, StructureRule, TargetFilter, TargetPlane, Tick, TickBundle, UnitModeSpec,
    UnitOrder, UnitTypeId, VisibilityState, WeaponSpec, ZoneSampling,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The defending player.
const ME: PlayerId = PlayerId(0);
/// The enemy.
const THEM: PlayerId = PlayerId(1);
/// Ticks of the entering channel (5.0.14 `LiberatorMorphtoAG`, 4.0417 s).
const ENTER_TICKS: u16 = 73;
/// Ticks of the leaving channel (`LiberatorMorphtoAA`, 1.5417 s).
const LEAVE_TICKS: u16 = 28;
/// The zone's radius.
const RADIUS: i32 = 5;
/// The switch's cast range.
const CAST_RANGE: i32 = 5;
/// The mode's name.
const MODE: &str = "scratch_defence";

/// A flat 64 × 64 world.
fn flat(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    Ok(sim_fixtures::world(map, seed))
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The first shipped flyer, by id, armed against air and not against ground, without modes.
fn flyer_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Air
                && arch.air_weapon.is_some()
                && arch.ground_weapon.is_none()
                && arch.weapon.is_none()
                && arch.modes.is_empty()
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "a flyer armed only against air".into())
}

/// The scratch cannon: the flyer's air weapon reshaped into 5.0.14's `LiberatorAGWeapon`.
fn cannon(air: &WeaponSpec) -> WeaponSpec {
    let mut weapon = air.clone();
    "Scratch Cannon".clone_into(&mut weapon.name);
    weapon.target_flags = AttributeFlags::all();
    weapon.min_range = SimScalar::ZERO;
    weapon.max_range = SimScalar::from_num(10);
    // Half-angles: 360 degrees is a half-angle of 180.
    weapon.firing_arc = SimAngle::DEG_180;
    weapon.acquire_arc = SimAngle::DEG_180;
    weapon.base_damage = SimScalar::from_num(75);
    weapon.attribute_bonuses = sim_types::AttributeBonuses::default();
    weapon.attacks_count = 1;
    weapon.strike_interval_ticks = 0;
    weapon.period_ticks = 29;
    weapon.damage_point_ticks = 2;
    weapon.random_delay_min = SimScalar::ZERO;
    weapon.random_delay_max = SimScalar::ZERO;
    weapon.splash = None;
    weapon.projectile_speed = Some(SimScalar::from_num(2.24));
    weapon.missile_movers = Vec::new();
    weapon
}

/// Grants the flyer the zoned mode at ability 0 and returns its kind.
fn grant_defence(world: &mut SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    let kind = flyer_kind(world)?;
    let arch = world.catalog.get_mut(kind)?;
    let air = arch.air_weapon.clone().ok_or("an air weapon")?;
    arch.modes = vec![UnitModeSpec {
        mode_name: MODE.to_owned(),
        cast_ticks: ENTER_TICKS,
        leave_cast_ticks: LEAVE_TICKS,
        cast_random_delay_max_ticks: SimScalar::ZERO,
        leave_random_delay_max_ticks: SimScalar::ZERO,
        is_immobile: true,
        unpushable: true,
        is_cloaked: false,
        burrowed: false,
        collision_class: None,
        sight_radius_override: None,
        detection_radius_override: None,
        ground_weapon_override: Some(Some(cannon(&air))),
        air_weapon_override: Some(None),
        energy_cost_per_second: SimScalar::ZERO,
        orders: StanceOrders {
            stop: true,
            hold_position: false,
            attack: sim_types::AttackCommand::Attack,
        },
        locomotion: None,
        landing: None,
        scan_range_override: None,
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
        zone: Some(ModeZoneSpec {
            radius: SimScalar::from_num(RADIUS),
            filter: TargetFilter {
                planes: vec![TargetPlane::Ground],
                structures: StructureRule::Exclude,
                ..TargetFilter::default()
            },
            leash: SimScalar::from_num(9),
            reveal_radius: Some(SimScalar::from_num(5.5)),
            sampling: ZoneSampling {
                delay_ticks: 71,
                period_ticks: 4,
                mark_ticks: 6,
            },
            break_delay_ticks: 2,
        }),
    }];
    arch.abilities = vec![AbilitySpec {
        name: "Scratch Defence".to_owned(),
        target_kind: AbilityTargetKind::ToggleMode,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: SimScalar::from_num(CAST_RANGE),
        effect: AbilityEffectSpec::SwitchMode {
            mode_name: MODE.to_owned(),
        },
        leave_name: Some("Scratch Fighter".to_owned()),
        cast_backswing_ticks: 0,
        single_caster: false,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    }];
    Ok(kind)
}

/// The first shipped mobile ground unit, by id, that is no worker and has no mode.
fn ground_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.modes.is_empty()
                && arch.capabilities.harvester.is_none()
                && arch.max_shields == SimScalar::ZERO
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "a ground unit".into())
}

/// The first shipped unarmed mobile ground unit, by id: an ally that shoots nothing.
fn unarmed_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.stance_armed(None)
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "an unarmed ground unit".into())
}

/// The switch of ability 0 in `direction` at `target`.
fn switch(direction: ModeDirection, target: Option<SimVec2>) -> UnitOrder {
    UnitOrder::SwitchMode {
        ability_index: 0,
        direction,
        target,
    }
}

/// Steps `world` once with `orders` (units, order, Shift) of player 0.
fn step(world: &mut SimWorld, orders: Vec<(Vec<EntityId>, UnitOrder, bool)>) {
    let commands = orders
        .into_iter()
        .map(|(entities, order, queue)| PlayerCommand {
            player_id: ME,
            entities,
            order,
            queue,
        })
        .collect();
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

/// Steps `world` once with one command of `player` to `unit`.
fn step_as(world: &mut SimWorld, player: PlayerId, unit: EntityId, order: UnitOrder) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: vec![PlayerCommand {
            player_id: player,
            entities: vec![unit],
            order,
            queue: false,
        }],
        state_checksum: None,
    });
}

/// Steps `world` `ticks` times without commands.
fn run(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step(world, Vec::new());
    }
}

/// Holds `id` in place for the rest of the test (a target that must not wander).
fn hold(world: &mut SimWorld, id: EntityId) -> TestResult {
    world
        .entities
        .get_mut(&id)
        .ok_or("unit")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    Ok(())
}

/// A world with a defender of player 0 at `from` ordered into its mode at `point`, stepped
/// until its mode has settled; the world, the defender and its kind.
fn defending(
    seed: u64,
    from: SimVec2,
    point: SimVec2,
) -> Result<(SimWorld, EntityId, UnitTypeId), Box<dyn Error>> {
    let mut world = flat(seed)?;
    let kind = grant_defence(&mut world)?;
    let defender = world.spawn_unit(kind, ME, from)?;
    step(
        &mut world,
        vec![(
            vec![defender],
            switch(ModeDirection::Enter, Some(point)),
            false,
        )],
    );
    for _ in 0..400 {
        let entity = &world.entities[&defender];
        if entity.active_mode.is_some() && entity.channeling_remaining_ticks == 0 {
            return Ok((world, defender, kind));
        }
        run(&mut world, 1);
    }
    Err("the defender never settled".into())
}

/// The defender's collision radius.
fn radius_of(world: &SimWorld, kind: UnitTypeId) -> Result<SimScalar, Box<dyn Error>> {
    Ok(world.catalog.get(kind)?.collision_radius)
}

/// P-9: ordered at a point `d` away, the defender flies until the point is within the cast
/// range plus its radius and starts its channel there; within that reach it starts at once.
/// `mode_zone` is the ordered point exactly from the channel's start.
#[test]
fn flies_into_reach_then_channels() -> TestResult {
    for rotation in [0, 1, 7] {
        let mut world = flat(9)?;
        world.set_movement_order_rotation(rotation);
        let kind = grant_defence(&mut world)?;
        let reach = SimScalar::from_num(CAST_RANGE) + radius_of(&world, kind)?;
        let far = world.spawn_unit(kind, ME, at(10.0, 20.0))?;
        let near = world.spawn_unit(kind, ME, at(10.0, 40.0))?;
        let far_point = at(30.0, 20.0);
        let near_point =
            at(10.0, 40.0) + SimVec2::new(reach - SimScalar::from_num(0.01), SimScalar::ZERO);
        step(
            &mut world,
            vec![
                (
                    vec![far],
                    switch(ModeDirection::Enter, Some(far_point)),
                    false,
                ),
                (
                    vec![near],
                    switch(ModeDirection::Enter, Some(near_point)),
                    false,
                ),
            ],
        );
        let started = |world: &SimWorld, id| world.entities[&id].channeling_remaining_ticks > 0;
        assert!(started(&world, near), "within reach it starts at once");
        assert_eq!(world.entities[&near].mode_zone, Some(near_point));
        assert!(!started(&world, far), "out of reach it flies first");
        let mut began = None;
        for tick in 0..300 {
            run(&mut world, 1);
            if started(&world, far) {
                began = Some(tick);
                break;
            }
            assert_eq!(
                world.entities[&far].mode_zone, None,
                "no point before the channel"
            );
        }
        assert!(began.is_some(), "the far defender started its channel");
        let entity = &world.entities[&far];
        assert_eq!(entity.mode_zone, Some(far_point), "the point is exact");
        let gap = entity.position.distance(far_point);
        assert!(gap <= reach, "channel starts within reach: {gap} > {reach}");
        assert!(
            gap > reach - SimScalar::from_num(1),
            "and not far inside it: {gap}"
        );
    }
    Ok(())
}

/// P-10: immobile from the channel's start; the stance (no air weapon, the cannon) applies after
/// exactly 73 updates, the leaving one after 28; neither draws from the world's generator.
#[test]
fn channel_lengths_follow_the_morphs() -> TestResult {
    let mut world = flat(10)?;
    let kind = grant_defence(&mut world)?;
    let defender = world.spawn_unit(kind, ME, at(20.0, 20.0))?;
    let word = world.rng.get_word_pos();
    step(
        &mut world,
        vec![(
            vec![defender],
            switch(ModeDirection::Enter, Some(at(22.0, 20.0))),
            false,
        )],
    );
    assert!(
        world.entities[&defender].is_immobile,
        "anchored from the start"
    );
    let mut ticks = 0;
    while world.entities[&defender].active_mode.is_none() {
        run(&mut world, 1);
        ticks += 1;
        assert!(ticks < 200, "the mode never applied");
    }
    assert_eq!(ticks, u32::from(ENTER_TICKS), "the entering channel");
    let arch: UnitArchetype = world.catalog.get(kind)?.clone();
    let entity = &world.entities[&defender];
    assert!(
        entity.stance_weapons(&arch).air == Some(None),
        "no air weapon"
    );
    assert!(entity.active_siege_weapon().is_some(), "the cannon");
    step(
        &mut world,
        vec![(vec![defender], switch(ModeDirection::Leave, None), false)],
    );
    // The leaving switch is cast in the command phase, so its tick's upkeep counts.
    let mut leave = 1;
    while world.entities[&defender].active_mode.is_some() {
        run(&mut world, 1);
        leave += 1;
        assert!(leave < 200, "the mode never ended");
    }
    assert_eq!(leave, u32::from(LEAVE_TICKS), "the leaving channel");
    assert_eq!(world.rng.get_word_pos(), word, "no draw from the generator");
    Ok(())
}

/// P-11: from the farthest point the switch is cast (cast range plus the defender's radius from
/// the point, eight directions), the cannon reaches a ground target of the smallest and of the
/// largest shipped ground radius at eight points on the circle's edge.
#[test]
fn the_cannon_reaches_the_whole_circle() -> TestResult {
    let mut world = flat(11)?;
    let kind = grant_defence(&mut world)?;
    let arch = world.catalog.get(kind)?;
    let cannon = arch.modes[0]
        .ground_weapon_override
        .clone()
        .flatten()
        .ok_or("cannon")?;
    let own = arch.collision_radius;
    let radii: Vec<SimScalar> = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && matches!(a.shape, ShapeKind::UnitSphere)
        })
        .map(|a| a.collision_radius)
        .collect();
    let smallest = radii.iter().copied().min().ok_or("radii")?;
    let largest = radii.iter().copied().max().ok_or("radii")?;
    let point = at(32.0, 32.0);
    let cast_from = SimScalar::from_num(CAST_RANGE) + own;
    for caster in 0_u16..8 {
        let angle = SimAngle::from_raw(caster * 8_192);
        let from = point + SimVec2::new(angle.cos(), angle.sin()) * cast_from;
        for target in 0_u16..8 {
            let angle = SimAngle::from_raw(target * 8_192 + 4_096);
            let on_edge =
                point + SimVec2::new(angle.cos(), angle.sin()) * SimScalar::from_num(RADIUS);
            for radius in [smallest, largest] {
                let reach = cannon.max_range + own + radius;
                assert!(
                    from.distance(on_edge) <= reach,
                    "caster {caster}, target {target}, radius {radius}"
                );
            }
        }
    }
    Ok(())
}

/// P-12: an enemy ground unit inside the circle is acquired and shot, 75 per hit, one hit per
/// 29 ticks; one just outside the circle but in the cannon's reach is never acquired, and an
/// explicit attack on it is not carried out; an enemy structure inside, an air unit over the
/// circle, a cloaked unit without detection and an ally are never shot. Movement order
/// rotations agree.
#[test]
fn only_ground_units_inside_are_targets() -> TestResult {
    let mut checksums = Vec::new();
    for rotation in [0, 1, 7] {
        let point = at(30.0, 30.0);
        let (mut world, defender, kind) = defending(12, at(26.0, 30.0), point)?;
        world.set_movement_order_rotation(rotation);
        // Unarmed ground units, so only the defender shoots.
        let ground = unarmed_kind(&world)?;
        // Without regeneration, so each hit reads exactly.
        world.catalog.get_mut(ground)?.hp_regen_per_tick = SimScalar::ZERO;
        let structure = world
            .catalog
            .archetypes()
            .find(|a| {
                matches!(a.shape, ShapeKind::BuildingDome { .. })
                    && a.ground_weapon.is_none()
                    && a.weapon.is_none()
            })
            .map(|a| a.unit_type_id)
            .ok_or("a structure")?;
        let inside = world.spawn_unit(ground, THEM, at(32.0, 31.0))?;
        let outside = world.spawn_unit(
            ground,
            THEM,
            point
                - SimVec2::new(
                    SimScalar::ZERO,
                    SimScalar::from_num(RADIUS) + SimScalar::from_num(0.01),
                ),
        )?;
        let flyer = world.spawn_unit(kind, THEM, at(29.0, 29.0))?;
        let cloaked = world.spawn_unit(ground, THEM, at(30.0, 32.0))?;
        let ally = world.spawn_unit(ground, ME, at(28.0, 30.0))?;
        let tough = world.entities.get_mut(&defender).ok_or("defender")?;
        tough.max_hp = SimScalar::from_num(100_000);
        tough.hp = SimScalar::from_num(100_000);
        let per_hit = SimScalar::from_num(75) - world.catalog.get(ground)?.life_armor;
        let base = world.spawn_structure(structure, THEM, 31, 27)?;
        for id in [inside, outside, flyer, cloaked, ally] {
            hold(&mut world, id)?;
        }
        world
            .entities
            .get_mut(&cloaked)
            .ok_or("cloaked")?
            .is_cloaked = true;
        // Enough life to count several hits.
        let sturdy = world.entities.get_mut(&inside).ok_or("inside")?;
        sturdy.max_hp = SimScalar::from_num(1_000);
        sturdy.hp = SimScalar::from_num(1_000);
        let life = |world: &SimWorld, id: EntityId| world.entities.get(&id).map(|e| e.hp);
        let before: Vec<_> = [outside, flyer, cloaked, ally, base]
            .iter()
            .map(|&id| life(&world, id))
            .collect();
        let inside_life = life(&world, inside).ok_or("inside")?;
        step(
            &mut world,
            vec![(vec![defender], UnitOrder::attack(outside), false)],
        );
        let mut hits = Vec::new();
        let mut last = inside_life;
        for tick in 0..200 {
            run(&mut world, 1);
            let Some(now) = life(&world, inside) else {
                break;
            };
            if now < last {
                assert_eq!(last - now, per_hit, "75 per hit, less the target's armour");
                hits.push(tick);
                last = now;
            }
        }
        assert!(hits.len() >= 2, "the inside enemy is shot: {hits:?}");
        assert_eq!(hits[1] - hits[0], 29, "one hit per 29 ticks");
        let after: Vec<_> = [outside, flyer, cloaked, ally, base]
            .iter()
            .map(|&id| life(&world, id))
            .collect();
        assert_eq!(before, after, "nothing else is shot");
        checksums.push(world.compute_checksum());
    }
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "rotations agree"
    );
    Ok(())
}

/// P-13, restated by plan `2026-12-14-morph-sections` D-3 (B-332): the launch reads the target's
/// mark, not its position. A target carried out of the circle during the swing is fired on only
/// while the mark of the last search that found it runs (at most `mark_ticks`); once it has run
/// out no missile launches at it. A missile launched before it leaves lands.
#[test]
fn the_circle_is_checked_at_launch() -> TestResult {
    let point = at(30.0, 30.0);
    let (mut world, defender, _) = defending(13, at(26.0, 30.0), point)?;
    let ground = ground_kind(&world)?;
    let target = world.spawn_unit(ground, THEM, at(31.0, 30.0))?;
    hold(&mut world, target)?;
    // Sturdy, so the missile of the running mark does not kill it.
    let sturdy = world.entities.get_mut(&target).ok_or("target")?;
    sturdy.max_hp = SimScalar::from_num(100_000);
    sturdy.hp = SimScalar::from_num(100_000);
    // Wait for a swing to begin, then carry the target out before its launch.
    for _ in 0..100 {
        run(&mut world, 1);
        if matches!(
            world.entities[&defender].weapon_phase,
            sim_core::WeaponPhase::Windup { .. }
        ) {
            break;
        }
    }
    assert!(matches!(
        world.entities[&defender].weapon_phase,
        sim_core::WeaponPhase::Windup { .. }
    ));
    world.entities.get_mut(&target).ok_or("target")?.position = at(30.0, 36.0);
    // The last mark ran out within `mark_ticks` (6) of the move; a missile of the running mark
    // lands within the next 20 ticks.
    run(&mut world, 6);
    assert!(
        !world.entities[&defender]
            .zone_marks
            .as_ref()
            .ok_or("zone marks")?
            .marks(target),
        "the mark ran out"
    );
    for _ in 0..20 {
        if world.projectiles.is_empty() {
            break;
        }
        run(&mut world, 1);
    }
    let life = world.entities[&target].hp;
    for _ in 0..40 {
        run(&mut world, 1);
        assert!(world.projectiles.is_empty(), "no missile launched");
    }
    assert_eq!(world.entities[&target].hp, life, "not shot outside");
    // Back inside: a missile launches; the target leaves while it flies and is still hit.
    world.entities.get_mut(&target).ok_or("target")?.position = at(31.0, 30.0);
    for _ in 0..100 {
        run(&mut world, 1);
        if !world.projectiles.is_empty() {
            break;
        }
    }
    assert!(!world.projectiles.is_empty(), "a missile launched");
    world.entities.get_mut(&target).ok_or("target")?.position = at(30.0, 35.3);
    run(&mut world, 20);
    assert!(
        world
            .entities
            .get(&target)
            .is_none_or(|target| target.hp < life),
        "the launched missile lands"
    );
    Ok(())
}

/// The visibility of the cell holding `pos` to `player`.
fn visibility(world: &SimWorld, player: PlayerId, pos: SimVec2) -> VisibilityState {
    let (x, y) = (pos.x.saturating_to_u32(), pos.y.saturating_to_u32());
    player.slot().map_or(VisibilityState::Unexplored, |slot| {
        world.vision_maps[slot].visibility_at(x, y)
    })
}

/// P-14: from the channel's start the owner sees cells within 5.5 of the point that its units'
/// sight does not reach; the reveal ends with the zone.
#[test]
fn the_point_is_revealed_while_the_zone_holds() -> TestResult {
    let mut world = flat(14)?;
    let kind = grant_defence(&mut world)?;
    // A short-sighted scratch defender, so the reveal reaches past its sight.
    world.catalog.get_mut(kind)?.sight_radius = SimScalar::from_num(8);
    let sight = world.catalog.get(kind)?.sight_radius;
    let defender = world.spawn_unit(kind, ME, at(10.0, 32.0))?;
    let reach = SimScalar::from_num(CAST_RANGE) + radius_of(&world, kind)?;
    let point = at(10.0, 32.0) + SimVec2::new(reach - SimScalar::from_num(0.1), SimScalar::ZERO);
    let probe = point + SimVec2::new(SimScalar::from_num(5.2), SimScalar::ZERO);
    assert!(
        probe.distance(at(10.0, 32.0)) > sight + SimScalar::ONE,
        "the probe lies beyond the defender's sight"
    );
    run(&mut world, 1);
    assert_ne!(visibility(&world, ME, probe), VisibilityState::Visible);
    step(
        &mut world,
        vec![(
            vec![defender],
            switch(ModeDirection::Enter, Some(point)),
            false,
        )],
    );
    assert!(world.entities[&defender].channeling_remaining_ticks > 0);
    run(&mut world, 1);
    assert_eq!(
        visibility(&world, ME, probe),
        VisibilityState::Visible,
        "revealed"
    );
    run(&mut world, u32::from(ENTER_TICKS));
    step(
        &mut world,
        vec![(vec![defender], switch(ModeDirection::Leave, None), false)],
    );
    run(&mut world, 1);
    assert_ne!(
        visibility(&world, ME, probe),
        VisibilityState::Visible,
        "the reveal ends"
    );
    Ok(())
}

/// P-15: Fighter Mode clears the point at its channel's start, and no missile launches after;
/// after the leaving channel the unit moves and its air weapon is back.
#[test]
fn fighter_mode_ends_the_zone() -> TestResult {
    let point = at(30.0, 30.0);
    let (mut world, defender, kind) = defending(15, at(26.0, 30.0), point)?;
    let ground = ground_kind(&world)?;
    let target = world.spawn_unit(ground, THEM, at(31.0, 30.0))?;
    hold(&mut world, target)?;
    step(
        &mut world,
        vec![(vec![defender], switch(ModeDirection::Leave, None), false)],
    );
    assert_eq!(
        world.entities[&defender].mode_zone, None,
        "cleared at the channel's start"
    );
    let life = world.entities[&target].hp;
    let launched = world.projectiles.len();
    run(&mut world, u32::from(LEAVE_TICKS));
    assert!(
        world.projectiles.len() <= launched,
        "nothing launches after"
    );
    assert!(world.entities[&target].hp <= life);
    let arch = world.catalog.get(kind)?.clone();
    let entity = &world.entities[&defender];
    assert_eq!(entity.active_mode, None);
    assert!(
        entity.stance_weapons(&arch).air.is_none(),
        "the air weapon is back"
    );
    let start = entity.position;
    step(
        &mut world,
        vec![(
            vec![defender],
            UnitOrder::Move {
                target: at(40.0, 40.0),
            },
            false,
        )],
    );
    run(&mut world, 10);
    assert_ne!(world.entities[&defender].position, start, "it moves again");
    Ok(())
}

/// P-16, restated by plan `2026-12-14-morph-sections` D-4 (B-332): a displacement (the effect
/// Abduct starts) on the defender breaks the zone on the tick it starts, and a defender moved
/// 9.01 from the point does too; at exactly 9 it holds. A broken zone keeps its point but stops
/// searching and revealing, and its leaving channel starts `break_delay_ticks` (2) later, when
/// the point is cleared.
#[test]
fn abduct_and_the_leash_end_the_zone() -> TestResult {
    let point = at(30.0, 30.0);
    // The leash.
    for (offset, holds) in [(9.0, true), (9.01, false)] {
        let (mut world, defender, _) = defending(16, at(26.0, 30.0), point)?;
        world
            .entities
            .get_mut(&defender)
            .ok_or("defender")?
            .position = point - SimVec2::new(SimScalar::from_num(offset), SimScalar::ZERO);
        run(&mut world, 1);
        let entity = &world.entities[&defender];
        let broken = entity
            .zone_marks
            .as_ref()
            .is_some_and(|zone| zone.break_in.is_some());
        assert_eq!(broken, !holds, "offset {offset}");
        assert!(entity.mode_zone.is_some(), "offset {offset}");
        assert_eq!(entity.channeling_remaining_ticks, 0, "offset {offset}");
        run(&mut world, 1);
        assert_eq!(world.entities[&defender].channeling_remaining_ticks, 0);
        run(&mut world, 1);
        let entity = &world.entities[&defender];
        assert_eq!(entity.mode_zone.is_some(), holds, "offset {offset}");
        assert_eq!(
            entity.channeling_remaining_ticks > 0,
            !holds,
            "offset {offset}"
        );
    }
    // Abduct: the shipped Abduct caster of the enemy pulls the defender.
    let (mut world, defender, _) = defending(16, at(26.0, 30.0), point)?;
    let caster_kind = world
        .catalog
        .archetypes()
        .find(|a| a.abilities.iter().any(|ability| ability.name == "Abduct"))
        .map(|a| a.unit_type_id)
        .ok_or("an Abduct caster")?;
    let caster = world.spawn_unit(caster_kind, THEM, at(26.0, 34.0))?;
    world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_num(200);
    run(&mut world, 1);
    let index = world
        .catalog
        .get(caster_kind)?
        .abilities
        .iter()
        .position(|ability| ability.name == "Abduct")
        .ok_or("Abduct")?;
    // Cast inside a tick, as a command is, so the zone is judged on the tick the pull starts.
    step_as(
        &mut world,
        THEM,
        caster,
        UnitOrder::CastAbility {
            ability_index: u8::try_from(index)?,
            target_pos: None,
            target_entity: Some(defender),
        },
    );
    let mut pulled = false;
    for _ in 0..60 {
        let entity = &world.entities[&defender];
        if entity.displacement.is_some() {
            pulled = true;
            assert!(
                entity
                    .zone_marks
                    .as_ref()
                    .is_some_and(|zone| zone.break_in.is_some()),
                "the zone breaks on the tick the pull starts"
            );
            run(&mut world, 2);
            let entity = &world.entities[&defender];
            assert_eq!(entity.mode_zone, None, "the point clears after the delay");
            assert!(
                entity.channeling_remaining_ticks > 0,
                "the leaving channel starts after the delay"
            );
            break;
        }
        assert!(
            entity
                .zone_marks
                .as_ref()
                .is_some_and(|zone| zone.break_in.is_none()),
            "the zone holds until the pull"
        );
        run(&mut world, 1);
    }
    assert!(pulled, "the abduction pulled the defender");
    Ok(())
}

/// P-17: Move, then the switch and a second switch with Shift: it moves, defends, and the
/// second is refused when it reaches the front.
#[test]
fn a_queued_defence_after_a_move() -> TestResult {
    let mut checksums = Vec::new();
    for rotation in [0, 1, 7] {
        let mut world = flat(17)?;
        world.set_movement_order_rotation(rotation);
        let kind = grant_defence(&mut world)?;
        let defender = world.spawn_unit(kind, ME, at(10.0, 10.0))?;
        let point = at(20.0, 20.0);
        step(
            &mut world,
            vec![
                (
                    vec![defender],
                    UnitOrder::Move {
                        target: at(14.0, 10.0),
                    },
                    false,
                ),
                (
                    vec![defender],
                    switch(ModeDirection::Enter, Some(point)),
                    true,
                ),
                (
                    vec![defender],
                    switch(ModeDirection::Enter, Some(point)),
                    true,
                ),
            ],
        );
        assert_eq!(world.entities[&defender].order_queue.len(), 3);
        for _ in 0..400 {
            run(&mut world, 1);
        }
        let entity = &world.entities[&defender];
        assert_eq!(entity.active_mode.as_deref(), Some(MODE), "it defends");
        assert_eq!(entity.mode_zone, Some(point));
        assert!(
            entity.order_queue.is_empty(),
            "the second switch was refused"
        );
        checksums.push(world.compute_checksum());
    }
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "rotations agree"
    );
    Ok(())
}

/// P-18: three selected defenders given the switch on one point each approach and defend it.
#[test]
fn every_selected_defender_defends() -> TestResult {
    let mut checksums = Vec::new();
    for rotation in [0, 1, 7] {
        let mut world = flat(18)?;
        world.set_movement_order_rotation(rotation);
        let kind = grant_defence(&mut world)?;
        let group: Vec<EntityId> = [8.0, 11.0, 14.0]
            .iter()
            .map(|&y| world.spawn_unit(kind, ME, at(10.0, y)))
            .collect::<Result<_, _>>()?;
        let point = at(30.0, 11.0);
        step(
            &mut world,
            vec![(
                group.clone(),
                switch(ModeDirection::Enter, Some(point)),
                false,
            )],
        );
        run(&mut world, 400);
        for id in &group {
            let entity = &world.entities[id];
            assert_eq!(entity.active_mode.as_deref(), Some(MODE), "{id:?} defends");
            assert_eq!(entity.mode_zone, Some(point), "{id:?}");
        }
        checksums.push(world.compute_checksum());
    }
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "rotations agree"
    );
    Ok(())
}

/// D-1 with a zone: entering needs a point, and a point is refused on the way out.
#[test]
fn a_zoned_switch_needs_its_point() -> TestResult {
    let mut world = flat(19)?;
    let kind = grant_defence(&mut world)?;
    let defender = world.spawn_unit(kind, ME, at(10.0, 10.0))?;
    assert_eq!(
        world.switch_order_admission(defender, 0, ModeDirection::Enter, None, false),
        Err(sim_core::world::mode_switch::ModeRejection::PointRequired)
    );
    assert_eq!(
        world.switch_order_admission(defender, 0, ModeDirection::Leave, Some(at(1.0, 1.0)), false),
        Err(sim_core::world::mode_switch::ModeRejection::PointNotTaken)
    );
    assert_eq!(
        world.switch_order_admission(
            defender,
            0,
            ModeDirection::Enter,
            Some(at(40.0, 40.0)),
            false
        ),
        Ok(true),
        "any point on the map: the unit walks"
    );
    Ok(())
}
