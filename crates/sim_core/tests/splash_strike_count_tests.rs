//! # Integration Test: one area search per strike (plan `2026-11-05-sc2-deviation-fixes` Amendment 30, B-18)
//!
//! # Responsibility
//! The rule that an area is searched once per strike a hit carries, played through
//! `SimWorld::step` on small maps. In `StarCraft` II 5.0.14 the Colossus' shot is two sweeps,
//! each a persistent with its own `noMarkers` marker (`liberty` EffectData:2357–2418), so a unit
//! on the sweep's line is struck once per sweep, twice per shot; in general a strike is one run
//! of its damage chain and the area belongs to that chain (A30.1). The properties of A30.4:
//! - P-1: a two-strike instant shot with a target-centred line across the attack strikes a
//!   bystander on the line twice, each strike mitigated by armour on its own; the target takes
//!   two direct strikes; a bystander off every search takes none.
//! - P-2: the rule does not ask the shape: a circle and an arc of the same weapon do the same.
//! - P-3: for `attacks_count` k in {1, 2, 3} a bystander in reach takes exactly k strikes; with
//!   k = 1 it takes the one strike it took before the rule.
//! - P-4: the marker is per strike: a bystander that several search points of one line reach
//!   takes exactly k strikes, not k × points.
//! - P-7: retaliation does not compound: every surviving unit's order queue and weapon target
//!   after a two-strike shot equal those after a one-strike shot.
//! - P-8: an attacker-centred two-strike area strikes its target and a bystander twice each, and
//!   its other-level strike strikes a target on another level twice.
//! - P-9: a two-strike missile with an area searches twice on an impact on its target and on a
//!   lost target's point.
//! - P-10: the shipped catalog loads, and no shipped weapon of several strikes carries a spaced
//!   line (the load rule's refusal is tested in `catalog/validation.rs`).
//! - P-11: one `SplashVisual` per search point per shot, whatever the strike count.
//!
//! P-5 (a bystander killed by the first strike is left out of the second search) and P-6 (two
//! strikes of one hit equal two one-strike hits landed in sequence) dispatch shots directly and
//! live in the unit tests of `combat_resolution.rs`.
//!
//! # How it fits
//! The rule lives in `combat_resolution.rs` (`apply_splash`, `strike_target_on_other_level`);
//! this file plays it through the public API. The scratch weapon is a copy of the shipped
//! circular splash weapon with the largest reach, made instant (or a plain missile for P-9) with
//! plain numbers and one zone, so each expectation follows from the copy's own values. Bodies
//! are scratch clones of a shipped mobile ground unit. Nothing is chosen by name (charter §3.3).
//!
//! # Invariants
//! - Every tick played raises no simulation diagnostic.
//! - Every expected loss is a whole number of strikes of `DAMAGE` less the body's armour.

#![allow(clippy::expect_used, clippy::panic, clippy::too_many_lines)]

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttributeBonuses, AttributeFlags, CombatEventVisual, EntityId, MoverType, PlayerCommand,
    PlayerId, ProjectileTargetLossBehavior, RenderSnapshot, ShapeKind, SimAngle, SimScalar,
    SimVec2, SplashArc, SplashCliff, SplashImpact, SplashLine, SplashLineAxis, SplashLineOrigin,
    SplashShape, SplashZone, Tick, TickBundle, UnitOrder, UnitTypeId, WeaponSpec, WeaponVisualKind,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The collision radius of the scratch attacker and of every scratch body unless a test sets
/// another, world units.
const BODY: f64 = 0.25;
/// Where the attacker stands on the flat map, both coordinates.
const CENTRE: f64 = 20.0;
/// The scratch weapon's damage per strike: no bonus and no upgrade.
const DAMAGE: i32 = 10;
/// The first column of the plateau on the cliff map (level 1 from here east).
const EDGE: u32 = 24;
/// The row the cliff scene stands on.
const ROW: f64 = 20.0;
/// Life of every scratch body: no test kills one.
const LIFE: i32 = 1000;

fn s(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(s(x), s(y))
}

/// A 48 × 48 world with the shipped catalogs and no random weapon delays; with `cliff`, every
/// cell from column [`EDGE`] east stands on level 1 (a sheer cliff, no ramp).
fn world(cliff: bool) -> SimWorld {
    let mut map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a valid size");
    if cliff {
        for y in 0..48 {
            for x in EDGE..48 {
                map.cell_mut(x, y)
                    .expect("invariant: inside the map")
                    .cliff_level = CliffLevel(1);
            }
        }
    }
    let mut world = sim_fixtures::world(map, 0xB018);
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

/// The shipped circular splash weapon with the largest reach (the first of equals), copied as
/// a scratch weapon: instant with no delivery look, aimed all round, range 3, `DAMAGE` with no
/// bonus, upgrade or structure strike, able to strike anything, `strikes` strikes landing
/// together, one zone of radius `reach` at the whole strike, centred on the target's centre,
/// always open, every level, enemies only, its area shaped `shape`.
fn scratch_weapon(world: &SimWorld, shape: SplashShape, reach: f64, strikes: u8) -> WeaponSpec {
    let mut best: Option<&WeaponSpec> = None;
    for weapon in world
        .catalog
        .archetypes()
        .flat_map(|arch| [&arch.weapon, &arch.ground_weapon, &arch.air_weapon])
        .flatten()
    {
        let Some(splash) = weapon.splash.as_ref() else {
            continue;
        };
        if splash.shape != SplashShape::Circle {
            continue;
        }
        let larger = best
            .and_then(|best| best.splash.as_ref())
            .is_none_or(|best| splash.reach() > best.reach());
        if larger {
            best = Some(weapon);
        }
    }
    let mut weapon = best
        .cloned()
        .expect("invariant: the shipped catalog has a circular splash weapon");
    weapon.visual_kind = WeaponVisualKind::None;
    weapon.target_flags = AttributeFlags::all();
    weapon.min_range = SimScalar::ZERO;
    weapon.max_range = SimScalar::from_i32(3);
    weapon.firing_arc = SimAngle::from_degrees(360);
    weapon.acquire_arc = SimAngle::from_degrees(360);
    weapon.base_damage = SimScalar::from_i32(DAMAGE);
    weapon.attribute_bonuses = AttributeBonuses::NONE;
    weapon.attacks_count = strikes;
    weapon.first_strike_delay_ticks = 0;
    weapon.strike_interval_ticks = 0;
    weapon.weapon_class = None;
    weapon.upgrade_bonus_per_level = SimScalar::ZERO;
    weapon.bonus_upgrade_per_level = SimScalar::ZERO;
    weapon.projectile_speed = None;
    weapon.missile_movers = Vec::new();
    weapon.magazine_launch = None;
    weapon.impact_spawn = None;
    weapon.strafe = None;
    weapon.bounce = None;
    weapon.suicide_on_attack = false;
    weapon.structure_strike = None;
    weapon.melee = false;
    let splash = weapon.splash.as_mut().expect("chosen for its splash");
    splash.zones = vec![SplashZone {
        radius: s(reach),
        fraction: SimScalar::ONE,
    }];
    splash.shape = shape;
    splash.offset_by_unit_radius = false;
    splash.friendly_fire = false;
    splash.impact = SplashImpact::Target;
    splash.target_radius_below = None;
    splash.cliff = SplashCliff::Any;
    splash.strike_target_on_other_level = false;
    weapon
}

/// A line of searches across the attack, centred on the struck target, at `offsets` world
/// units, all landing on the strike's tick (the Colossus analogue's shape, with plain numbers).
fn across_line(offsets: &[f64]) -> SplashShape {
    SplashShape::Line(SplashLine {
        count: None,
        origin: SplashLineOrigin::Target,
        axis: SplashLineAxis::Across,
        offsets: offsets.iter().map(|&offset| s(offset)).collect(),
        period_ticks: 0,
    })
}

/// An arc 180° wide: a half disc in front of the search point.
fn half_disc() -> SplashShape {
    SplashShape::Arc(SplashArc {
        half_angle: SimAngle::from_degrees(90),
    })
}

/// Registers a clone of the first shipped mobile ground unit under a free id: collision radius
/// `radius` (world units), [`LIFE`] life, no shields, life armour `armour`, Light only, armed
/// with `weapon` and without capabilities.
fn register(
    world: &mut SimWorld,
    slug: &str,
    radius: SimScalar,
    armour: i32,
    weapon: Option<WeaponSpec>,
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
    arch.collision_radius = radius;
    arch.default_locomotion.terrain_radius = radius.min(s(BODY));
    arch.separation_radius = radius;
    arch.max_hp = SimScalar::from_i32(LIFE);
    arch.max_shields = SimScalar::ZERO;
    arch.life_armor = SimScalar::from_i32(armour);
    arch.shield_armor = SimScalar::ZERO;
    arch.hp_regen_per_tick = SimScalar::ZERO;
    arch.attributes = AttributeFlags::LIGHT;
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

/// Hull and shield points of `id`, or 0 once it is gone.
fn vitals(world: &SimWorld, id: EntityId) -> SimScalar {
    world
        .entities
        .get(&id)
        .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
}

/// Plays one tick with `commands`, asserts it raised no diagnostic and returns its snapshot.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) -> RenderSnapshot {
    let tick = Tick(world.current_tick);
    let snapshot = world.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    snapshot
}

/// The number of `SplashVisual` events in `snapshot`.
fn splash_visuals(snapshot: &RenderSnapshot) -> usize {
    snapshot
        .combat_events
        .iter()
        .filter(|event| matches!(event, CombatEventVisual::SplashVisual { .. }))
        .count()
}

/// The attack order of blue's `attacker` on `target`.
fn attack(attacker: EntityId, target: EntityId) -> PlayerCommand {
    PlayerCommand {
        player_id: BLUE,
        entities: vec![attacker],
        order: UnitOrder::attack(target),
        queue: false,
    }
}

/// Orders `attacker` (blue) onto `target` and plays until any of `watched` loses vitals, at
/// most 80 ticks. Returns the life each of `watched` lost and the snapshot of that tick.
fn first_strike(
    world: &mut SimWorld,
    attacker: EntityId,
    target: EntityId,
    watched: &[EntityId],
) -> (Vec<SimScalar>, RenderSnapshot) {
    let before: Vec<_> = watched.iter().map(|&id| vitals(world, id)).collect();
    let mut snapshot = step_with(world, vec![attack(attacker, target)]);
    for _ in 0..80 {
        if watched
            .iter()
            .zip(&before)
            .any(|(&id, &full)| vitals(world, id) < full)
        {
            break;
        }
        snapshot = step_with(world, Vec::new());
    }
    let losses = watched
        .iter()
        .zip(&before)
        .map(|(&id, &full)| full - vitals(world, id))
        .collect();
    (losses, snapshot)
}

/// A flat scene: blue's attacker at the centre armed with `weapon`, red's target 2 world units
/// east (edge to edge 1.5), and a red bystander at each `(dx, dy, radius)` of `others`, given
/// relative to the target's centre (`+y` is the across axis of an attack due east). Every red
/// body has life armour `armour` and carries `armed`.
struct Scene {
    world: SimWorld,
    attacker: EntityId,
    target: EntityId,
    bystanders: Vec<EntityId>,
}

fn scene(
    weapon: WeaponSpec,
    armour: i32,
    armed: Option<&WeaponSpec>,
    others: &[(f64, f64, f64)],
) -> Scene {
    let mut world = world(false);
    let gunner = register(&mut world, "strike_count_gunner", s(BODY), 0, Some(weapon));
    let attacker = world
        .spawn_unit(gunner, BLUE, at(CENTRE, CENTRE))
        .expect("open ground");
    let target_at = at(CENTRE + 2.0, CENTRE);
    let kind = register(
        &mut world,
        "strike_count_body",
        s(BODY),
        armour,
        armed.cloned(),
    );
    let target = world.spawn_unit(kind, RED, target_at).expect("open ground");
    let bystanders = others
        .iter()
        .map(|&(dx, dy, radius)| {
            let kind = if (radius - BODY).abs() < f64::EPSILON {
                kind
            } else {
                register(
                    &mut world,
                    "strike_count_wide_body",
                    s(radius),
                    armour,
                    armed.cloned(),
                )
            };
            world
                .spawn_unit(kind, RED, target_at + at(dx, dy))
                .expect("open ground")
        })
        .collect();
    Scene {
        world,
        attacker,
        target,
        bystanders,
    }
}

/// Plays `weapon`'s first shot in [`scene`] with unarmed bodies of armour `armour`. Returns the
/// life the target lost, then each bystander, and the `SplashVisual` count of the strike's tick.
fn shot(weapon: WeaponSpec, armour: i32, others: &[(f64, f64, f64)]) -> (Vec<SimScalar>, usize) {
    let Scene {
        mut world,
        attacker,
        target,
        bystanders,
    } = scene(weapon, armour, None, others);
    let mut watched = vec![target];
    watched.extend(bystanders);
    let (losses, snapshot) = first_strike(&mut world, attacker, target, &watched);
    (losses, splash_visuals(&snapshot))
}

/// `count` strikes of `DAMAGE` on a body of life armour `armour`, each mitigated on its own.
fn strikes(count: i32, armour: i32) -> SimScalar {
    SimScalar::from_i32(count * (DAMAGE - armour))
}

/// P-1: the Colossus analogue's shape with plain numbers. A unit on the line beside the target
/// takes two strikes of 10 − 1, not one, and not one strike of 20 − 1; the target takes its two
/// direct strikes; a unit off every search is untouched.
#[test]
fn p1_a_two_strike_line_strikes_a_unit_on_it_twice_with_armour_per_strike() {
    let probe = world(false);
    let weapon = scratch_weapon(&probe, across_line(&[-1.0, 0.0, 1.0]), 0.15, 2);
    // Centred on the search points at ±1 across the attack, and one beyond the line's end
    // whose edge lies 1.25 from the nearest search point.
    let others = [(0.0, 1.0, BODY), (0.0, -1.0, BODY), (0.0, 2.5, BODY)];
    let (losses, _) = shot(weapon, 1, &others);
    assert_eq!(losses[0], strikes(2, 1), "the target: two direct strikes");
    assert_eq!(losses[1], strikes(2, 1), "on the line, north: both strikes");
    assert_eq!(losses[2], strikes(2, 1), "on the line, south: both strikes");
    assert_eq!(losses[3], SimScalar::ZERO, "off every search");
}

/// P-2: the rule does not ask the shape: a circle and a half disc of the same two-strike weapon
/// strike a unit in reach twice and spare one beyond it.
#[test]
fn p2_a_circle_and_an_arc_strike_a_unit_in_reach_once_per_strike() {
    for shape in [SplashShape::Circle, half_disc()] {
        let probe = world(false);
        let weapon = scratch_weapon(&probe, shape.clone(), 1.0, 2);
        // Beside the target, its edge 0.75 from the search point; and 2.5 away, its edge 2.25.
        let others = [(0.0, 1.0, BODY), (0.0, 2.5, BODY)];
        let (losses, _) = shot(weapon, 1, &others);
        assert_eq!(losses[0], strikes(2, 1), "{shape:?}: the target");
        assert_eq!(losses[1], strikes(2, 1), "{shape:?}: in reach, twice");
        assert_eq!(losses[2], SimScalar::ZERO, "{shape:?}: beyond the reach");
    }
}

/// P-3: a hit of k strikes strikes a unit in reach exactly k times; with k = 1 the unit takes
/// the single strike it took before the rule.
#[test]
fn p3_a_unit_in_reach_takes_one_strike_per_strike_of_the_hit() {
    for k in 1..=3_u8 {
        let probe = world(false);
        let weapon = scratch_weapon(&probe, SplashShape::Circle, 1.0, k);
        let (losses, _) = shot(weapon, 0, &[(0.0, 1.0, BODY), (0.0, 2.5, BODY)]);
        let count = i32::from(k);
        assert_eq!(losses[0], strikes(count, 0), "k = {k}: the target");
        assert_eq!(losses[1], strikes(count, 0), "k = {k}: in reach");
        assert_eq!(losses[2], SimScalar::ZERO, "k = {k}: beyond the reach");
    }
    let probe = world(false);
    let weapon = scratch_weapon(&probe, SplashShape::Circle, 1.0, 1);
    let (losses, _) = shot(weapon, 0, &[(0.0, 1.0, BODY)]);
    assert_eq!(
        losses[1],
        SimScalar::from_i32(DAMAGE),
        "a single-strike weapon strikes once, as before"
    );
}

/// P-4: the marker is per strike. On a line of searches 0.25 apart, a unit of radius 0.375 is
/// reached by several of them, and takes one strike per strike of the hit, not one per search.
#[test]
fn p4_a_unit_several_searches_reach_takes_one_strike_per_strike() {
    let offsets: Vec<f64> = (-5..=5).map(|step| f64::from(step) * 0.25).collect();
    let reach = 0.15;
    let radius = 0.375;
    let centre = 0.75;
    let reaching = offsets
        .iter()
        .filter(|&&offset| ((offset - centre).abs() - radius).max(0.0) <= reach)
        .count();
    assert!(reaching >= 2, "several searches reach the unit: {reaching}");
    for k in 1..=2_u8 {
        let probe = world(false);
        let weapon = scratch_weapon(&probe, across_line(&offsets), reach, k);
        let (losses, _) = shot(weapon, 0, &[(0.0, centre, radius)]);
        assert_eq!(
            losses[1],
            strikes(i32::from(k), 0),
            "k = {k}: one strike per strike, {reaching} searches reaching"
        );
    }
}

/// The order queue and weapon target of every unit standing after the first strike of a
/// `strikes`-strike circle on a scene whose red bodies are armed with a weapon of their own
/// (they retaliate) except the last bystander (unarmed, it flees).
fn responses(strikes: u8) -> Vec<(EntityId, Vec<UnitOrder>, Option<EntityId>)> {
    let probe = world(false);
    let weapon = scratch_weapon(&probe, SplashShape::Circle, 1.0, strikes);
    let armed = scratch_weapon(&probe, SplashShape::Circle, 0.5, 1);
    let Scene {
        mut world,
        attacker,
        target,
        bystanders,
    } = scene(
        weapon,
        0,
        Some(&armed),
        &[(0.0, 1.0, BODY), (0.0, -1.0, BODY)],
    );
    // The unarmed bystander: a body of another kind beside the target.
    let unarmed = register(&mut world, "strike_count_unarmed", s(BODY), 0, None);
    let target_at = world.entities[&target].position;
    let fleeing = world
        .spawn_unit(unarmed, RED, target_at + at(0.9, 0.0))
        .expect("open ground");
    let mut watched = vec![target, fleeing];
    watched.extend(&bystanders);
    let (losses, _) = first_strike(&mut world, attacker, target, &watched);
    assert!(
        losses.iter().all(|&loss| loss > SimScalar::ZERO),
        "every red unit is struck: {losses:?}"
    );
    world
        .entities
        .iter()
        .filter(|(_, entity)| entity.hp > SimScalar::ZERO)
        .map(|(&id, entity)| {
            (
                id,
                entity.order_queue.iter().cloned().collect(),
                entity.weapon_target,
            )
        })
        .collect()
}

/// P-7: a second landing does not compound retaliation: after a two-strike shot every
/// surviving unit's orders and weapon target equal those after a one-strike shot.
#[test]
fn p7_retaliation_does_not_compound() {
    let once = responses(1);
    let twice = responses(2);
    assert!(
        once.iter()
            .any(|(_, orders, target)| !orders.is_empty() || target.is_some()),
        "the control: the strike raised a response"
    );
    assert_eq!(once, twice);
}

/// An attacker-centred two-strike burst (range and reach 1.5) on the flat map: the target 1
/// east of the attacker and a bystander 1 north of it each take both strikes.
#[test]
fn p8_an_attacker_centred_area_strikes_each_unit_once_per_strike() {
    for k in 1..=2_u8 {
        let mut world = world(false);
        let mut weapon = scratch_weapon(&world, SplashShape::Circle, 1.5, k);
        weapon.max_range = s(1.5);
        weapon.splash.as_mut().expect("a splash weapon").impact = SplashImpact::Attacker;
        let gunner = register(&mut world, "strike_count_burst", s(BODY), 0, Some(weapon));
        let attacker = world
            .spawn_unit(gunner, BLUE, at(CENTRE, CENTRE))
            .expect("open ground");
        let kind = register(&mut world, "strike_count_body", s(BODY), 0, None);
        let target = world
            .spawn_unit(kind, RED, at(CENTRE + 1.0, CENTRE))
            .expect("open ground");
        let beside = world
            .spawn_unit(kind, RED, at(CENTRE, CENTRE + 1.0))
            .expect("open ground");
        let (losses, _) = first_strike(&mut world, attacker, target, &[target, beside]);
        let count = i32::from(k);
        assert_eq!(losses[0], strikes(count, 0), "k = {k}: the target");
        assert_eq!(losses[1], strikes(count, 0), "k = {k}: beside the attacker");
    }
}

/// P-8: the other-level strike of an attacker-centred area kept to its level strikes a target
/// below the cliff once per strike: a blue burst on the plateau 0.4 from the edge at a red
/// target 1.0 west of it, below.
#[test]
fn p8_the_other_level_strike_strikes_once_per_strike() {
    for k in 1..=2_u8 {
        let mut world = world(true);
        let mut weapon = scratch_weapon(&world, SplashShape::Circle, 1.5, k);
        weapon.max_range = s(1.5);
        let splash = weapon.splash.as_mut().expect("a splash weapon");
        splash.impact = SplashImpact::Attacker;
        splash.cliff = SplashCliff::Same;
        splash.strike_target_on_other_level = true;
        let edge = f64::from(EDGE);
        let gunner = register(&mut world, "strike_count_burst", s(BODY), 0, Some(weapon));
        let attacker = world
            .spawn_unit(gunner, BLUE, at(edge + 0.4, ROW))
            .expect("open ground");
        let kind = register(&mut world, "strike_count_body", s(BODY), 0, None);
        let target = world
            .spawn_unit(kind, RED, at(edge - 0.6, ROW))
            .expect("open ground");
        let (losses, _) = first_strike(&mut world, attacker, target, &[target]);
        assert_eq!(
            losses[0],
            strikes(i32::from(k), 0),
            "k = {k}: the target below, by the other-level strike"
        );
    }
}

/// The scratch weapon made a plain missile of 0.2 world units per tick that lands on the last
/// point it tracked when its target is lost.
fn missile(world: &SimWorld, strikes: u8) -> WeaponSpec {
    let mut weapon = scratch_weapon(world, SplashShape::Circle, 1.0, strikes);
    weapon.projectile_speed = Some(s(0.2));
    weapon.visual_kind = WeaponVisualKind::Projectile;
    weapon.target_loss_behavior = ProjectileTargetLossBehavior::ImpactLastKnownPosition;
    weapon.max_projectile_lifetime_ticks = 400;
    weapon
}

/// One missile of `strikes` strikes at the target of a scene with a bystander 1 north of it;
/// with `lost`, the target dies in flight and the missile lands on its last point. Returns the
/// life the target and the bystander lost when the missile landed.
fn missile_shot(strikes: u8, lost: bool) -> (SimScalar, SimScalar) {
    let probe = world(false);
    let weapon = missile(&probe, strikes);
    let Scene {
        mut world,
        attacker,
        target,
        bystanders,
    } = scene(weapon, 0, None, &[(0.0, 1.0, BODY)]);
    let bystander = bystanders[0];
    step_with(&mut world, vec![attack(attacker, target)]);
    for _ in 0..80 {
        if !world.projectiles.is_empty() {
            break;
        }
        step_with(&mut world, Vec::new());
    }
    assert!(!world.projectiles.is_empty(), "the missile is in flight");
    let before = (vitals(&world, target), vitals(&world, bystander));
    if lost {
        world.entities.get_mut(&target).expect("alive").hp = SimScalar::ZERO;
    }
    for _ in 0..80 {
        step_with(&mut world, Vec::new());
        if world.projectiles.is_empty() {
            break;
        }
    }
    assert!(world.projectiles.is_empty(), "the missile landed");
    let target_loss = if lost {
        SimScalar::ZERO
    } else {
        before.0 - vitals(&world, target)
    };
    (target_loss, before.1 - vitals(&world, bystander))
}

/// P-9: a two-strike missile with an area searches once per strike where it lands, on its
/// target and on a lost target's point.
#[test]
fn p9_a_two_strike_missile_searches_once_per_strike_where_it_lands() {
    for k in 1..=2_u8 {
        let count = i32::from(k);
        let (target, bystander) = missile_shot(k, false);
        assert_eq!(target, strikes(count, 0), "k = {k}: on its target");
        assert_eq!(bystander, strikes(count, 0), "k = {k}: beside its target");
        let (_, bystander) = missile_shot(k, true);
        assert_eq!(
            bystander,
            strikes(count, 0),
            "k = {k}: beside a lost target's point"
        );
    }
}

/// P-10: the shipped catalog loads under the rule that a spaced line belongs to a single-strike
/// weapon, and every shipped weapon of several strikes searches its line (if any) on one tick.
#[test]
fn p10_no_shipped_weapon_of_several_strikes_spaces_its_line() {
    let probe = world(false);
    let weapons: Vec<&WeaponSpec> = probe
        .catalog
        .archetypes()
        .flat_map(|arch| {
            [&arch.weapon, &arch.ground_weapon, &arch.air_weapon]
                .into_iter()
                .flatten()
                .chain(arch.modes.iter().flat_map(|mode| {
                    [&mode.ground_weapon_override, &mode.air_weapon_override]
                        .into_iter()
                        .flatten()
                        .flatten()
                }))
        })
        .collect();
    let mut lines_of_several_strikes = 0;
    for weapon in weapons {
        if let Some(SplashShape::Line(line)) = weapon.splash.as_ref().map(|splash| &splash.shape) {
            if weapon.attacks_count >= 2 {
                lines_of_several_strikes += 1;
            }
            assert!(
                weapon.attacks_count < 2 || line.period_ticks == 0,
                "{}: a spaced line on a weapon of {} strikes",
                weapon.name,
                weapon.attacks_count
            );
        }
    }
    assert!(
        lines_of_several_strikes > 0,
        "the control: the shipped catalog has a line of several strikes"
    );
}

/// P-11: one `SplashVisual` per search point per shot, whatever the strike count: three for a
/// line of three searches, one for a circle.
#[test]
fn p11_one_splash_visual_per_search_point_per_shot() {
    for k in 1..=2_u8 {
        let probe = world(false);
        let weapon = scratch_weapon(&probe, across_line(&[-1.0, 0.0, 1.0]), 0.15, k);
        let (_, visuals) = shot(weapon, 0, &[]);
        assert_eq!(visuals, 3, "k = {k}: a line of three searches");
        let weapon = scratch_weapon(&probe, SplashShape::Circle, 1.0, k);
        let (_, visuals) = shot(weapon, 0, &[]);
        assert_eq!(visuals, 1, "k = {k}: a circle");
    }
}
