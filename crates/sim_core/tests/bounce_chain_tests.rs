//! # Integration Test: bounce chains (plan `2026-11-05-sc2-deviation-fixes` `WP8d`, B-20)
//!
//! # Responsibility
//! The `WeaponSpec::bounce` capability played through `SimWorld::step` on a small flat map
//! (`StarCraft` II's `GlaiveWurm` chain, `liberty` EffectData:2185–2241):
//! - G-1: a chain of two steps strikes its target with the weapon's damage, then the nearest
//!   other enemy with the first step's, then the nearest enemy not yet aimed at with the
//!   second's, and nothing more.
//! - G-2: the chain never returns to a unit it struck: with one other enemy, it ends after one
//!   bounce.
//! - G-3: a unit is reached when its edge lies within the search radius: 2⁻¹⁶ inside is struck,
//!   2⁻¹⁶ beyond is not.
//! - G-4: allies and units outside the weapon's target flags are never chosen.
//! - G-5: a bounce's strike takes the struck unit's armour.
//! - G-6: a missile whose target dies in flight lands on the point it flew to and bounces
//!   from there.
//! - G-7: the shipped bounce rows carry the 5.0.14 glaive's values (found by property, not by
//!   name).
//!
//! # How it fits
//! The rule lives in `combat_resolution/bounce.rs`; this file plays it through the public API.
//! The scratch weapon is a copy of a shipped constant-speed missile weapon with plain numbers,
//! a long period (one attack per scene) and a chain of two steps; bodies are scratch clones of a
//! shipped mobile ground unit, unarmed and unarmoured. Nothing is chosen by name (charter §3.3).
//!
//! # Invariants
//! - Every tick played raises no simulation diagnostic.

#![allow(clippy::expect_used, clippy::too_many_lines)]

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttributeBonuses, AttributeFlags, BounceSpec, BounceStep, EntityId, MoverType, PlayerCommand,
    PlayerId, ShapeKind, SimAngle, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
    WeaponSpec,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The collision radius of every scratch body and of the scratch attacker, world units.
const BODY: f64 = 0.25;
/// Where the attacker stands, both coordinates.
const CENTRE: f64 = 20.0;
/// The scratch weapon's own damage.
const DAMAGE: i32 = 10;
/// The first and second bounces' damage.
const FIRST: i32 = 4;
const SECOND: i32 = 2;
/// The chain's search radius, world units.
const REACH: i32 = 3;
/// Every scratch body's life.
const LIFE: i32 = 1000;

fn s(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

fn at(x: SimScalar, y: SimScalar) -> SimVec2 {
    SimVec2::new(x, y)
}

/// One 2⁻¹⁶ world unit.
fn epsilon() -> SimScalar {
    SimScalar::from_raw(1 << 16)
}

/// A world on a flat 48 × 48 map with the shipped catalogs and no random weapon delays.
fn world() -> SimWorld {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a valid size");
    let mut world = sim_fixtures::world(map, 0x0B20);
    sim_fixtures::without_random_delays(&mut world.catalog);
    world
}

/// A unit type id no archetype of `world`'s catalog uses.
fn free_id(world: &SimWorld) -> UnitTypeId {
    (1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| world.catalog.get(*id).is_err())
        .expect("invariant: a free unit type id")
}

/// The first shipped constant-speed missile weapon without area, spawn or launch, copied as a
/// scratch weapon: `DAMAGE` with no bonus or upgrade, able to strike anything, aimed all round,
/// one attack per 250 ticks, a missile of 1 world unit per tick, and a chain of `REACH` with the
/// steps `FIRST` and `SECOND`.
fn scratch_weapon(world: &SimWorld) -> WeaponSpec {
    let mut weapon = world
        .catalog
        .archetypes()
        .flat_map(|arch| [&arch.weapon, &arch.ground_weapon, &arch.air_weapon])
        .flatten()
        .find(|weapon| {
            weapon.projectile_speed.is_some()
                && weapon.missile_movers.is_empty()
                && weapon.splash.is_none()
                && weapon.impact_spawn.is_none()
                && weapon.magazine_launch.is_none()
                && !weapon.suicide_on_attack
        })
        .cloned()
        .expect("invariant: the shipped catalog has a plain missile weapon");
    weapon.target_flags = AttributeFlags::all();
    weapon.min_range = SimScalar::ZERO;
    weapon.max_range = SimScalar::from_i32(3);
    weapon.firing_arc = SimAngle::from_degrees(360);
    weapon.acquire_arc = SimAngle::from_degrees(360);
    weapon.base_damage = SimScalar::from_i32(DAMAGE);
    weapon.attribute_bonuses = AttributeBonuses::NONE;
    weapon.attacks_count = 1;
    weapon.first_strike_delay_ticks = 0;
    weapon.strike_interval_ticks = 0;
    weapon.period_ticks = 250;
    weapon.weapon_class = None;
    weapon.upgrade_bonus_per_level = SimScalar::ZERO;
    weapon.bonus_upgrade_per_level = SimScalar::ZERO;
    weapon.projectile_speed = Some(SimScalar::ONE);
    weapon.structure_strike = None;
    weapon.melee = false;
    let step = |damage| BounceStep {
        damage: SimScalar::from_i32(damage),
        upgrade_per_level: SimScalar::ZERO,
    };
    weapon.bounce = Some(BounceSpec {
        search_radius: SimScalar::from_i32(REACH),
        steps: vec![step(FIRST), step(SECOND)],
    });
    weapon
}

/// Registers a clone of the first shipped mobile ground unit under a free id: collision radius
/// [`BODY`], `LIFE` life, no shields, `armour` life armour, `attributes` and no capabilities;
/// `weapon` arms it.
fn register(
    world: &mut SimWorld,
    slug: &str,
    weapon: Option<WeaponSpec>,
    armour: i32,
    attributes: AttributeFlags,
) -> UnitTypeId {
    let mut arch: UnitArchetype = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
        })
        .expect("invariant: the shipped catalog has a mobile ground unit")
        .clone();
    let free = free_id(world);
    arch.unit_type_id = free;
    slug.clone_into(&mut arch.slug);
    slug.clone_into(&mut arch.name);
    arch.collision_radius = s(BODY);
    arch.default_locomotion.terrain_radius = s(BODY);
    arch.separation_radius = s(BODY);
    arch.max_hp = SimScalar::from_i32(LIFE);
    arch.max_shields = SimScalar::ZERO;
    arch.life_armor = SimScalar::from_i32(armour);
    arch.shield_armor = SimScalar::ZERO;
    arch.hp_regen_per_tick = SimScalar::ZERO;
    arch.attributes = attributes;
    arch.weapon.clone_from(&weapon);
    arch.ground_weapon = weapon;
    arch.air_weapon = None;
    arch.modes = Vec::new();
    arch.capabilities.overclock = None;
    arch.capabilities.barrier = None;
    arch.capabilities.attack_dash = None;
    world.catalog.register(arch);
    free
}

/// Life `id` lost, or all of it once it is gone.
fn lost(world: &SimWorld, id: EntityId) -> SimScalar {
    SimScalar::from_i32(LIFE)
        - world
            .entities
            .get(&id)
            .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
}

/// Plays one tick with `commands` and asserts it raised no diagnostic.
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

/// One body of a scene: where it stands relative to the target's centre, its owner, its armour
/// and its attributes.
#[derive(Clone, Copy)]
struct Body {
    at: SimVec2,
    owner: PlayerId,
    armour: i32,
    attributes: AttributeFlags,
}

/// A red, unarmoured, Light body at `at` relative to the target.
fn enemy(at: SimVec2) -> Body {
    Body {
        at,
        owner: RED,
        armour: 0,
        attributes: AttributeFlags::LIGHT,
    }
}

/// A scene: blue's attacker at the centre armed with the scratch weapon (edited by `edit`), red's
/// target 2 world units east, and `others` around the target. Orders the attack and plays 60
/// ticks, enough for the missile and both bounces; `before_landing` runs on the tick the
/// missile is released. Returns the life the target and each other body lost.
fn scene(
    edit: fn(&mut WeaponSpec),
    others: &[Body],
    before_landing: Option<fn(&mut SimWorld, EntityId)>,
) -> (SimScalar, Vec<SimScalar>) {
    let mut world = world();
    let mut weapon = scratch_weapon(&world);
    edit(&mut weapon);
    let gunner = register(
        &mut world,
        "glaive_gunner",
        Some(weapon),
        0,
        AttributeFlags::LIGHT,
    );
    let plain = register(&mut world, "glaive_body", None, 0, AttributeFlags::LIGHT);
    let origin = at(s(CENTRE), s(CENTRE));
    let attacker = world.spawn_unit(gunner, BLUE, origin).expect("open ground");
    let target_at = at(s(CENTRE + 2.0), s(CENTRE));
    let target = world
        .spawn_unit(plain, RED, target_at)
        .expect("open ground");
    let bodies: Vec<EntityId> = others
        .iter()
        .enumerate()
        .map(|(index, body)| {
            let kind = if body.armour == 0 && body.attributes == AttributeFlags::LIGHT {
                plain
            } else {
                register(
                    &mut world,
                    &format!("glaive_body_{index}"),
                    None,
                    body.armour,
                    body.attributes,
                )
            };
            world
                .spawn_unit(kind, body.owner, target_at + body.at)
                .expect("open ground")
        })
        .collect();
    let order = PlayerCommand {
        player_id: BLUE,
        entities: vec![attacker],
        order: UnitOrder::attack(target),
        queue: false,
    };
    step_with(&mut world, vec![order]);
    let mut hook = before_landing;
    for _ in 0..60 {
        step_with(&mut world, Vec::new());
        if !world.projectiles.is_empty() {
            if let Some(hook) = hook.take() {
                hook(&mut world, target);
            }
        }
    }
    assert!(world.projectiles.is_empty(), "every missile has landed");
    (
        lost(&world, target),
        bodies.iter().map(|&id| lost(&world, id)).collect(),
    )
}

fn damage(value: i32) -> SimScalar {
    SimScalar::from_i32(value)
}

/// G-1: the target, then the nearest other enemy, then the nearest enemy not yet aimed at; the
/// farthest of three is not struck.
#[test]
fn b20_a_chain_strikes_three_units_nearest_first() {
    let near = enemy(at(s(1.0), SimScalar::ZERO));
    // 1.5 beyond `near`, 2.5 from the target: the nearest to `near` once the target is spent.
    let next = enemy(at(s(2.5), SimScalar::ZERO));
    let far = enemy(at(SimScalar::ZERO, s(2.75)));
    let (target, others) = scene(|_| {}, &[far, next, near], None);
    assert_eq!(
        target,
        damage(DAMAGE),
        "the target takes the weapon's strike once"
    );
    assert_eq!(
        others,
        vec![SimScalar::ZERO, damage(SECOND), damage(FIRST)],
        "the first bounce goes to the nearest, the second to the nearest of the rest"
    );
}

/// G-2: with one other enemy, the chain bounces once and never back to the target.
#[test]
fn b20_a_chain_never_returns_to_a_unit_it_struck() {
    let near = enemy(at(s(1.0), SimScalar::ZERO));
    let (target, others) = scene(|_| {}, &[near], None);
    assert_eq!(target, damage(DAMAGE));
    assert_eq!(others, vec![damage(FIRST)]);
}

/// G-3: a unit whose edge lies 2⁻¹⁶ inside the search radius is struck; 2⁻¹⁶ beyond, not.
#[test]
fn b20_the_search_reaches_a_units_edge_exactly() {
    let edge = SimScalar::from_i32(REACH) + s(BODY);
    let inside = enemy(at(SimScalar::ZERO, edge - epsilon()));
    let outside = enemy(at(SimScalar::ZERO, -(edge + epsilon())));
    let (_, others) = scene(|_| {}, &[inside], None);
    assert_eq!(others, vec![damage(FIRST)]);
    let (_, others) = scene(|_| {}, &[outside], None);
    assert_eq!(others, vec![SimScalar::ZERO]);
}

/// G-4: an ally beside the target and an enemy outside the weapon's target flags are skipped
/// for the farther enemy the flags admit.
#[test]
fn b20_allies_and_units_outside_the_flags_are_never_chosen() {
    let ally = Body {
        owner: BLUE,
        ..enemy(at(s(0.75), SimScalar::ZERO))
    };
    let armoured = Body {
        attributes: AttributeFlags::ARMORED,
        ..enemy(at(SimScalar::ZERO, s(0.75)))
    };
    let admitted = enemy(at(SimScalar::ZERO, -s(2.0)));
    let (_, others) = scene(
        |weapon| weapon.target_flags = AttributeFlags::LIGHT,
        &[ally, armoured, admitted],
        None,
    );
    assert_eq!(
        others,
        vec![SimScalar::ZERO, SimScalar::ZERO, damage(FIRST)]
    );
}

/// G-5: a bounce's strike takes the struck unit's life armour.
#[test]
fn b20_a_bounce_takes_armour() {
    let plated = Body {
        armour: 1,
        ..enemy(at(s(1.0), SimScalar::ZERO))
    };
    let (_, others) = scene(|_| {}, &[plated], None);
    assert_eq!(others, vec![damage(FIRST - 1)]);
}

/// G-6: a target that dies while the missile flies leaves the missile to land on the point it flew
/// to, and the chain bounces from that point with its first step.
#[test]
fn b20_a_missile_that_lost_its_target_bounces_from_its_landing_point() {
    let near = enemy(at(s(1.0), SimScalar::ZERO));
    let (_, others) = scene(
        |_| {},
        &[near],
        Some(|world, target| {
            if let Some(unit) = world.entities.get_mut(&target) {
                unit.hp = SimScalar::ZERO;
            }
        }),
    );
    assert_eq!(others, vec![damage(FIRST)]);
}
/// G-7: every shipped bounce chain carries the 5.0.14 glaive's values: a search of 3
/// (`GlaiveWurmE1`, `GlaiveWurmE2` `AreaArray Radius 3`, `liberty` EffectData:2194–2220), then 3
/// and 1 damage (`GlaiveWurmU2`, `GlaiveWurmU3` `Amount`, :2232–2241) gaining 0.333 and 0.111
/// per level (`liberty` UpgradeData:671–672), on a weapon of 9 (`GlaiveWurmU1`, :2227–2231)
/// gaining 1 (:670); and at least one shipped weapon bounces.
#[test]
fn b20_the_shipped_chains_are_the_glaives() {
    let world = world();
    let weapons: Vec<&WeaponSpec> = world
        .catalog
        .archetypes()
        .flat_map(|arch| [&arch.weapon, &arch.ground_weapon, &arch.air_weapon])
        .flatten()
        .filter(|weapon| weapon.bounce.is_some())
        .collect();
    assert!(!weapons.is_empty(), "a shipped weapon bounces");
    let close = |a: SimScalar, b: f32| (a.to_f32() - b).abs() < 1e-4;
    for weapon in weapons {
        let bounce = weapon.bounce.as_ref().expect("filtered");
        assert!(close(bounce.search_radius, 3.0), "{}", weapon.name);
        let steps: Vec<(f32, f32)> = bounce
            .steps
            .iter()
            .map(|step| (step.damage.to_f32(), step.upgrade_per_level.to_f32()))
            .collect();
        assert_eq!(steps.len(), 2, "{}: {steps:?}", weapon.name);
        assert!(
            close(bounce.steps[0].damage, 3.0) && close(bounce.steps[0].upgrade_per_level, 0.333),
            "{}: {steps:?}",
            weapon.name
        );
        assert!(
            close(bounce.steps[1].damage, 1.0) && close(bounce.steps[1].upgrade_per_level, 0.111),
            "{}: {steps:?}",
            weapon.name
        );
        assert!(close(weapon.base_damage, 9.0) && close(weapon.upgrade_bonus_per_level, 1.0));
        assert!(weapon.splash.is_none() && weapon.projectile_speed.is_some());
    }
}
