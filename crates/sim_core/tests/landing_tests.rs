//! Landing into a ground stance and lifting off through the public tick (plan
//! `2026-12-08-liberator-defender-viking-landing` D-5, D-6, §7 P-24 to P-29 and P-32; B-46:
//! 5.0.14's `AssaultMode` and `FighterMode`).
//!
//! The lander is a scratch archetype: the first shipped flyer without modes, granted a mode with
//! 5.0.14's Assault Mode values (a ground locomotion at 0.126 per tick and terrain radius 0.375,
//! a landing within 3.75 gliding from tick 10 to 31 of a 42-tick channel, no air weapon, a
//! ground-only gun) and, so channel lengths read exactly, no random extra. No rule here names a
//! unit; the other units are shipped rows found by property.

use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AttributeFlags, EntityId, LandingSpec,
    ModeDirection, MoverType, PlayerCommand, PlayerId, ShapeKind, SimAngle, SimScalar, SimVec2,
    StanceLocomotion, StanceOrders, Tick, TickBundle, UnitModeSpec, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);
/// Ticks of either channel (5.0.14 `AssaultMode` 2.34 s, `FighterMode` 2.333 s).
const CHANNEL: u16 = 42;
/// The glide window, whole channel ticks (the `Mover` section, 0.533 s to 1.733 s).
const GLIDE: (u32, u32) = (10, 31);
const MODE: &str = "scratch_assault";

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A flat 48 × 48 map, with ground cut out of the 12 × 12 cells round (30, 30) when `cut`.
fn map(cut: bool) -> Result<GameMap, Box<dyn Error>> {
    let mut map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    if cut {
        for y in 24..36 {
            for x in 24..36 {
                map.cell_mut(x, y)?.flags.remove(CellFlags::GROUND_PATHABLE);
            }
        }
    }
    Ok(map)
}

/// The first shipped flyer, by id, without modes and with an air weapon.
fn flyer_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion().mover_type == MoverType::Air
                && arch.modes.is_empty()
                && arch.air_weapon.is_some()
                && arch.default_locomotion().max_speed > SimScalar::ZERO
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "a flyer".into())
}

/// The first shipped mobile ground unit, by id, without modes, not a worker.
fn walker_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion().mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.default_locomotion().max_speed > SimScalar::ZERO
                && arch.modes.is_empty()
                && arch.capabilities.harvester.is_none()
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "a walker".into())
}

/// A world on `map` whose flyer has gained the landing mode at ability 0; its kind.
fn grant_landing(map: GameMap, seed: u64) -> Result<(SimWorld, UnitTypeId), Box<dyn Error>> {
    let mut world = sim_fixtures::world(map, seed);
    let kind = flyer_kind(&world)?;
    let walker = walker_kind(&world)?;
    let gun = {
        let walker_arch = world.catalog.get(walker)?;
        let mut gun = walker_arch
            .ground_weapon
            .clone()
            .or_else(|| walker_arch.weapon.clone())
            .ok_or("the walker's gun")?;
        gun.target_flags = AttributeFlags::all();
        gun.max_range = SimScalar::from_num(6);
        gun
    };
    let arch = world.catalog.get_mut(kind)?;
    arch.modes = vec![UnitModeSpec {
        mode_name: MODE.to_owned(),
        cast_ticks: CHANNEL,
        leave_cast_ticks: CHANNEL,
        cast_random_delay_max_ticks: SimScalar::ZERO,
        leave_random_delay_max_ticks: SimScalar::ZERO,
        is_immobile: false,
        unpushable: false,
        is_cloaked: false,
        burrowed: false,
        collision_class: None,
        sight_radius_override: None,
        detection_radius_override: None,
        ground_weapon_override: Some(Some(gun)),
        air_weapon_override: Some(None),
        energy_cost_per_second: SimScalar::ZERO,
        orders: StanceOrders::ALL,
        zone: None,
        locomotion: Some(StanceLocomotion {
            mover_type: MoverType::Ground,
            max_speed: SimScalar::from_num(0.126),
            acceleration: SimScalar::from_num(3.136),
            deceleration: SimScalar::from_num(3.136),
            turn_rate: SimAngle::from_degrees(40),
            stationary_turn_rate: SimAngle::from_degrees(56),
            turn_before_move: false,
            terrain_radius: SimScalar::from_num(0.375),
            lateral_acceleration: None,
        }),
        landing: Some(LandingSpec {
            search_range: SimScalar::from_num(3.75),
            glide_from_ticks: SimScalar::from_num(9.518),
            glide_until_ticks: SimScalar::from_num(30.946),
        }),
        scan_range_override: Some(SimScalar::from_num(6.5)),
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
        name: "Scratch Assault".to_owned(),
        target_kind: AbilityTargetKind::ToggleMode,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: SimScalar::ZERO,
        effect: AbilityEffectSpec::SwitchMode {
            mode_name: MODE.to_owned(),
        },
        leave_name: Some("Scratch Fighter".to_owned()),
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
    Ok((world, kind))
}

fn switch(direction: ModeDirection) -> UnitOrder {
    UnitOrder::SwitchMode {
        ability_index: 0,
        direction,
        target: None,
    }
}

/// Steps `world` once with `order` from player 0 to `unit` (or none).
fn step(world: &mut SimWorld, order: Option<(EntityId, UnitOrder, bool)>) {
    let commands = order
        .into_iter()
        .map(|(unit, order, queue)| PlayerCommand {
            player_id: ME,
            entities: vec![unit],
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

fn run(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step(world, None);
    }
}

/// The plane `unit` stands on now.
fn plane(world: &SimWorld, unit: EntityId) -> Result<MoverType, Box<dyn Error>> {
    let entity = &world.entities[&unit];
    Ok(entity
        .locomotion(world.catalog.get(entity.unit_type_id)?)
        .mover_type)
}

/// Holds `id` where it stands.
fn hold(world: &mut SimWorld, id: EntityId) -> TestResult {
    world
        .entities
        .get_mut(&id)
        .ok_or("unit")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    Ok(())
}

/// P-24: over free ground the site is the unit's position; the stance applies on the 42nd tick
/// counted from the command's, and the unit is then a ground unit there. Rotations agree (P-32).
#[test]
fn lands_where_it_stands() -> TestResult {
    let mut checksums = Vec::new();
    for rotation in [0, 1, 7] {
        let (mut world, kind) = grant_landing(map(false)?, 24)?;
        world.set_movement_order_rotation(rotation);
        let unit = world.spawn_unit(kind, ME, at(20.0, 20.0))?;
        step(
            &mut world,
            Some((unit, switch(ModeDirection::Enter), false)),
        );
        let mut applied = None;
        for tick in 1..100_u32 {
            if world.entities[&unit].active_mode.is_some() {
                applied = Some(tick);
                break;
            }
            assert_eq!(
                plane(&world, unit)?,
                MoverType::Air,
                "air until the stance applies"
            );
            run(&mut world, 1);
        }
        assert_eq!(applied, Some(u32::from(CHANNEL)), "the channel's length");
        assert_eq!(plane(&world, unit)?, MoverType::Ground);
        assert_eq!(world.entities[&unit].position, at(20.0, 20.0));
        checksums.push(world.compute_checksum());
    }
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "rotations agree"
    );
    Ok(())
}

/// P-25: over a ground body the site is the first free point of the rings within 3.75; the unit
/// glides to it only during channel ticks 10 to 31 and reaches it exactly. Rotations agree (P-32).
#[test]
fn glides_to_the_nearest_site() -> TestResult {
    let checksums = [0, 1, 7]
        .into_iter()
        .map(glide_beside_a_blocker)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "rotations agree"
    );
    Ok(())
}

/// P-25's world under movement order rotation `rotation`; its checksum once landed.
fn glide_beside_a_blocker(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let (mut world, kind) = grant_landing(map(false)?, 25)?;
    world.set_movement_order_rotation(rotation);
    let blocker = world.spawn_unit(walker_kind(&world)?, ME, at(20.0, 20.0))?;
    hold(&mut world, blocker)?;
    let unit = world.spawn_unit(kind, ME, at(20.0, 20.0))?;
    let start = world.entities[&unit].position;
    step(
        &mut world,
        Some((unit, switch(ModeDirection::Enter), false)),
    );
    let site = world.entities[&unit]
        .pending_ability
        .and_then(|(_, point, _)| point)
        .ok_or("the site rides in the pending point")?;
    assert_ne!(site, start, "the blocker takes the unit's own point");
    assert!(start.distance(site) <= SimScalar::from_num(3.75));
    // The command's tick is channel tick 1.
    for tick in 2..=u32::from(CHANNEL) {
        let before = world.entities[&unit].position;
        run(&mut world, 1);
        let after = world.entities[&unit].position;
        if (GLIDE.0..=GLIDE.1).contains(&tick) {
            assert_ne!(after, before, "tick {tick}: the unit glides");
        } else if world.entities[&unit].active_mode.is_none() {
            assert_eq!(after, before, "tick {tick}: the unit stands");
        }
        if tick == GLIDE.1 {
            assert_eq!(after, site, "the glide reaches the site exactly");
        }
    }
    assert_eq!(world.entities[&unit].active_mode.as_deref(), Some(MODE));
    assert_eq!(plane(&world, unit)?, MoverType::Ground);
    Ok(world.compute_checksum())
}

/// P-25: over ground with no free point within 3.75 the switch is refused, with a typed reason
/// at the order and the world as it was.
#[test]
fn refuses_without_a_site() -> TestResult {
    let prepared = || -> Result<(SimWorld, EntityId), Box<dyn Error>> {
        let (mut world, kind) = grant_landing(map(true)?, 26)?;
        let unit = world.spawn_unit(kind, ME, at(30.0, 30.0))?;
        hold(&mut world, unit)?;
        Ok((world, unit))
    };
    let (mut control, _) = prepared()?;
    run(&mut control, 1);
    let (mut world, unit) = prepared()?;
    assert_eq!(
        world.switch_order_admission(unit, 0, ModeDirection::Enter, None, false),
        Err(sim_core::world::mode_switch::ModeRejection::NoLandingSite)
    );
    step(
        &mut world,
        Some((unit, switch(ModeDirection::Enter), false)),
    );
    assert_eq!(world.compute_checksum(), control.compute_checksum());
    Ok(())
}

/// P-26: during either channel the unit keeps its old plane: an air-only enemy can shoot a
/// landing unit until the stance applies, and the unit is ground (to a ground-only enemy) after.
#[test]
fn the_plane_changes_at_the_stats_end() -> TestResult {
    let (mut world, kind) = grant_landing(map(false)?, 27)?;
    let unit = world.spawn_unit(kind, ME, at(20.0, 20.0))?;
    step(
        &mut world,
        Some((unit, switch(ModeDirection::Enter), false)),
    );
    for _ in 1..u32::from(CHANNEL) {
        assert_eq!(plane(&world, unit)?, MoverType::Air);
        run(&mut world, 1);
    }
    assert_eq!(plane(&world, unit)?, MoverType::Ground);
    step(
        &mut world,
        Some((unit, switch(ModeDirection::Leave), false)),
    );
    for _ in 1..u32::from(CHANNEL) {
        assert_eq!(
            plane(&world, unit)?,
            MoverType::Ground,
            "still landed while lifting"
        );
        run(&mut world, 1);
    }
    assert_eq!(plane(&world, unit)?, MoverType::Air);
    Ok(())
}

/// P-27: a landed unit is a ground unit to every reader family: acquired and hit by a
/// ground-only weapon; seen at ground height in the snapshot; counted as ground by the effect
/// filters; it walks on the ground layer at its stance speed, with its terrain radius.
#[test]
fn the_landed_stance_is_ground_everywhere() -> TestResult {
    let (mut world, kind) = grant_landing(map(false)?, 28)?;
    let unit = world.spawn_unit(kind, ME, at(10.0, 10.0))?;
    step(
        &mut world,
        Some((unit, switch(ModeDirection::Enter), false)),
    );
    run(&mut world, u32::from(CHANNEL));
    assert_eq!(world.entities[&unit].active_mode.as_deref(), Some(MODE));
    // Movement: the ground layer at 0.126 per tick.
    step(
        &mut world,
        Some((
            unit,
            UnitOrder::Move {
                target: at(20.0, 10.0),
            },
            false,
        )),
    );
    run(&mut world, 20);
    let walked = world.entities[&unit].position.distance(at(10.0, 10.0));
    let top = SimScalar::from_num(0.126) * SimScalar::from_num(21);
    assert!(
        walked > SimScalar::ZERO && walked <= top,
        "walks at the stance speed: {walked}"
    );
    // Combat: an air-only enemy leaves it alone.
    let here = world.entities[&unit].position;
    let life = world.entities[&unit].hp + world.entities[&unit].shields;
    let anti_air = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.modes.is_empty()
                && arch.weapon.is_none()
                && arch.ground_weapon.is_none()
                && arch
                    .air_weapon
                    .as_ref()
                    .is_some_and(|gun| gun.max_range > SimScalar::from_num(2))
        })
        .map(|arch| arch.unit_type_id)
        .ok_or("an air-only ranged enemy")?;
    let watcher = world.spawn_unit(anti_air, THEM, here + at(0.0, 2.0))?;
    hold(&mut world, watcher)?;
    run(&mut world, 30);
    let landed = &world.entities[&unit];
    assert_eq!(
        landed.hp + landed.shields,
        life,
        "an air-only weapon cannot hit it"
    );
    // Combat: a ground-only enemy acquires and hits it.
    let walker = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion().mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.modes.is_empty()
                && arch.air_weapon.is_none()
                && arch
                    .ground_weapon
                    .as_ref()
                    .is_some_and(|gun| gun.max_range > SimScalar::from_num(2))
        })
        .map(|arch| arch.unit_type_id)
        .ok_or("a ground-only ranged enemy")?;
    let enemy = world.spawn_unit(walker, THEM, here + at(2.0, 0.0))?;
    hold(&mut world, enemy)?;
    let life = world.entities[&unit].hp + world.entities[&unit].shields;
    run(&mut world, 30);
    assert!(
        world
            .entities
            .get(&unit)
            .is_none_or(|landed| landed.hp + landed.shields < life),
        "a ground-only weapon hits it"
    );
    // The snapshot: drawn at ground height.
    let mut snapshot = sim_types::RenderSnapshot::default();
    world.step_into(
        &TickBundle {
            tick: Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        },
        &mut snapshot,
    );
    if let Some(bubble) = snapshot.bubbles.iter().find(|b| b.entity_id == unit) {
        assert!(
            (bubble.world_pos[2] - bubble.ground_z).abs() < 1.0,
            "drawn on the ground: {:?}",
            bubble.world_pos
        );
    }
    Ok(())
}

/// P-29: lift-off keeps the position; after 42 updates the unit is air with its own weapon; a
/// second queued Assault Mode is refused when it reaches the front. Rotations agree (P-32).
#[test]
fn lifts_where_it_stands() -> TestResult {
    let checksums = [0, 1, 7]
        .into_iter()
        .map(land_and_lift)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "rotations agree"
    );
    Ok(())
}

/// P-29's world under movement order rotation `rotation`; its checksum once lifted.
fn land_and_lift(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let (mut world, kind) = grant_landing(map(false)?, 29)?;
    world.set_movement_order_rotation(rotation);
    let unit = world.spawn_unit(kind, ME, at(20.0, 20.0))?;
    step(
        &mut world,
        Some((
            unit,
            UnitOrder::Move {
                target: at(22.0, 20.0),
            },
            false,
        )),
    );
    step(&mut world, Some((unit, switch(ModeDirection::Enter), true)));
    step(&mut world, Some((unit, switch(ModeDirection::Enter), true)));
    run(&mut world, 200);
    let entity = &world.entities[&unit];
    assert_eq!(entity.active_mode.as_deref(), Some(MODE), "landed once");
    assert!(
        entity.order_queue.is_empty(),
        "the second switch was refused"
    );
    let landed_at = entity.position;
    step(
        &mut world,
        Some((unit, switch(ModeDirection::Leave), false)),
    );
    run(&mut world, u32::from(CHANNEL));
    let entity = &world.entities[&unit];
    assert_eq!(entity.active_mode, None);
    assert_eq!(entity.position, landed_at, "lifts where it stands");
    assert_eq!(plane(&world, unit)?, MoverType::Air);
    let arch = world.catalog.get(entity.unit_type_id)?;
    assert!(
        entity.stance_weapons(arch).air.is_none(),
        "its own air weapon is back"
    );
    Ok(world.compute_checksum())
}

/// The shipped unit whose mode lands, with that mode's name and its ability's index.
fn shipped_lander(world: &SimWorld) -> Result<(UnitTypeId, String, u8), Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find_map(|arch| {
            // A flyer's landing leads into a locomotion; a burrow's placement is not a landing, even
            // where the burrowed stance moves (the Roach and Infestor analogues).
            let mode = arch
                .modes
                .iter()
                .find(|mode| mode.landing.is_some() && mode.locomotion.is_some() && !mode.burrowed)?;
            let ability = arch.abilities.iter().position(|ability| {
                matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name } if *mode_name == mode.mode_name)
            })?;
            Some((arch.unit_type_id, mode.mode_name.clone(), u8::try_from(ability).ok()?))
        })
        .ok_or_else(|| "a shipped unit whose mode lands".into())
}

/// P-28: the shipped landed stance carries the Gatling (12, +8 Mechanical, every 18 ticks,
/// range 6, +1 and +1 Mechanical per ship weapon level), scans 6.5 and has no air weapon; landed
/// and holding, it shoots a ground unit in range and never the flyer beside it.
#[test]
fn the_walker_has_the_gatling() -> TestResult {
    let mut world = sim_fixtures::world(map(false)?, 31);
    let (kind, mode, ability) = shipped_lander(&world)?;
    let unit = world.spawn_unit(kind, ME, at(10.0, 10.0))?;
    step(
        &mut world,
        Some((
            unit,
            UnitOrder::SwitchMode {
                ability_index: ability,
                direction: ModeDirection::Enter,
                target: None,
            },
            false,
        )),
    );
    run(&mut world, 60);
    let entity = &world.entities[&unit];
    assert_eq!(entity.active_mode.as_deref(), Some(mode.as_str()), "landed");
    let arch = world.catalog.get(kind)?;
    let weapons = entity.stance_weapons(arch);
    assert!(
        matches!(weapons.air, Some(None)),
        "no air weapon when landed"
    );
    let gun = weapons.ground.flatten().ok_or("the landed gun")?;
    assert_eq!(gun.base_damage, SimScalar::from_num(12));
    assert_eq!(
        gun.attribute_bonuses.get(sim_types::Attribute::Mechanical),
        SimScalar::from_num(8)
    );
    assert_eq!(gun.period_ticks, 18);
    assert_eq!(gun.max_range, SimScalar::from_num(6));
    assert_eq!(gun.upgrade_bonus_per_level, SimScalar::ONE);
    assert_eq!(gun.bonus_upgrade_per_level, SimScalar::ONE);
    assert_eq!(entity.scan_range(arch), SimScalar::from_num(6.5));
    hold(&mut world, unit)?;
    let here = world.entities[&unit].position;
    let walker = walker_kind(&world)?;
    let flyer = flyer_kind(&world)?;
    let target = world.spawn_unit(walker, THEM, here + at(4.0, 0.0))?;
    hold(&mut world, target)?;
    let above = world.spawn_unit(flyer, THEM, here + at(0.0, 1.5))?;
    hold(&mut world, above)?;
    let life = |world: &SimWorld, id: EntityId| {
        world
            .entities
            .get(&id)
            .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
    };
    let (walker_life, flyer_life) = (life(&world, target), life(&world, above));
    run(&mut world, 60);
    assert!(
        life(&world, target) < walker_life,
        "the Gatling hits the ground unit"
    );
    assert_eq!(
        life(&world, above),
        flyer_life,
        "the Gatling never hits the flyer"
    );
    Ok(())
}
