//! # Integration Test: the frontal arc (plan `2026-11-05-sc2-deviation-fixes` `WP8c`, B-19)
//!
//! # Responsibility
//! The `SplashShape::Arc` capability played through `SimWorld::step` on a small flat map, and
//! the shipped row that uses it:
//! - A-1: an arc of 180° centred on the struck target strikes the enemies whose disc meets the
//!   half disc in front of the search point along the attack, and spares those wholly behind it
//!   that a circle of the same zones strikes (`StarCraft` II `AreaArray` `Arc` with `SearchFlags`
//!   `OffsetAreaByAngle`, `swarm` EffectData:2272–2281, `core` EffectData:129).
//! - A-2: at the boundary ray, a disc 2⁻¹⁶ world units inside the half plane is struck and one
//!   2⁻¹⁶ beyond it is not, and a narrower arc spares a unit beside the attack a wider one
//!   strikes.
//! - A-3: an arc with `offset_by_unit_radius` is searched from the target's edge facing the
//!   attacker, so a unit beside that edge is struck.
//! - A-5 (B-257): the search's `SplashVisual` carries the arc's facing and half-angle for its
//!   look; a circle's carries none.
//! - A-4: the shipped catalog's arc rows carry the 5.0.14 Ultralisk cleave's values: one zone of
//!   radius 2 at fraction 0.33 in an arc of 180°, centred on the target's near edge, on a melee
//!   weapon (found by property, not by name).
//!
//! # How it fits
//! The rule lives in `SplashSpec::reach_distance` (`sim_types`) and `combat_resolution.rs`'s
//! area strike; this file plays it through the public API. The scratch weapon is a copy of a
//! shipped target-centred splash weapon, made instant with plain numbers and given one zone, so
//! each expectation follows from the copy's own values. Bodies are scratch clones of a shipped
//! mobile ground unit, unarmed and unarmoured. Nothing is chosen by name (charter §3.3).
//!
//! # Invariants
//! - Every tick played raises no simulation diagnostic.
//! - Boundaries are set 2⁻¹⁶ world units either side of an exact fixed-point reach.

#![allow(clippy::expect_used, clippy::panic, clippy::too_many_lines)]

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    ArcView, AttributeBonuses, AttributeFlags, CombatEventVisual, EntityId, MoverType,
    PlayerCommand, PlayerId, ShapeKind, SimAngle, SimScalar, SimVec2, SplashArc, SplashImpact,
    SplashShape, SplashZone, Tick, TickBundle, UnitOrder, UnitTypeId, WeaponSpec, WeaponVisualKind,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The collision radius of every scratch body and of the scratch attacker, world units.
const BODY: f64 = 0.25;
/// Where the attacker stands, both coordinates.
const CENTRE: f64 = 20.0;
/// The scratch weapon's damage: no bonus, no armour, so a strike deals `fraction × DAMAGE`.
const DAMAGE: i32 = 10;
/// The scratch zone's radius in world units.
const REACH: i32 = 2;

fn s(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

/// One 2⁻¹⁶ world unit: the margin each boundary test sets either side of a reach.
fn epsilon() -> SimScalar {
    SimScalar::from_raw(1 << 16)
}

fn at(x: SimScalar, y: SimScalar) -> SimVec2 {
    SimVec2::new(x, y)
}

/// A world on a flat 48 × 48 map with the shipped catalogs and no random weapon delays.
fn world() -> SimWorld {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a valid size");
    let mut world = sim_fixtures::world(map, 0x0B19);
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

/// The first shipped target-centred splash weapon, copied as a scratch weapon: instant with no
/// delivery look, aimed all round, `DAMAGE` with no bonus or upgrade, able to strike anything,
/// one zone of radius `REACH` at the whole strike, not offset by the target's radius, enemies
/// only, its area shaped `shape`; its range reaches a target 2 world units away edge to edge.
fn scratch_weapon(world: &SimWorld, shape: SplashShape) -> WeaponSpec {
    let mut weapon = world
        .catalog
        .archetypes()
        .flat_map(|arch| [&arch.weapon, &arch.ground_weapon, &arch.air_weapon])
        .flatten()
        .find(|weapon| {
            weapon
                .splash
                .as_ref()
                .is_some_and(|splash| splash.impact == SplashImpact::Target)
        })
        .cloned()
        .expect("invariant: the shipped catalog has a target-centred splash weapon");
    weapon.visual_kind = WeaponVisualKind::None;
    weapon.target_flags = AttributeFlags::all();
    weapon.min_range = SimScalar::ZERO;
    weapon.max_range = SimScalar::from_i32(3);
    weapon.firing_arc = SimAngle::from_degrees(360);
    weapon.acquire_arc = SimAngle::from_degrees(360);
    weapon.base_damage = SimScalar::from_i32(DAMAGE);
    weapon.attribute_bonuses = AttributeBonuses::NONE;
    weapon.attacks_count = 1;
    weapon.weapon_class = None;
    weapon.upgrade_bonus_per_level = SimScalar::ZERO;
    weapon.bonus_upgrade_per_level = SimScalar::ZERO;
    weapon.projectile_speed = None;
    weapon.suicide_on_attack = false;
    weapon.structure_strike = None;
    weapon.melee = false;
    let splash = weapon.splash.as_mut().expect("chosen for its splash");
    splash.zones = vec![SplashZone {
        radius: SimScalar::from_i32(REACH),
        fraction: SimScalar::ONE,
    }];
    splash.shape = shape;
    splash.offset_by_unit_radius = false;
    splash.friendly_fire = false;
    splash.target_radius_below = None;
    weapon
}

/// An arc `degrees` wide in all.
fn arc(degrees: i32) -> SplashShape {
    SplashShape::Arc(SplashArc {
        half_angle: SimAngle::from_degrees(degrees / 2),
    })
}

/// Registers a clone of the first shipped mobile ground unit under a free id: collision radius
/// [`BODY`], 1000 life, no shields, no armour, Light only and without capabilities; `weapon`
/// arms it.
fn register(world: &mut SimWorld, slug: &str, weapon: Option<WeaponSpec>) -> UnitTypeId {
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
    arch.max_hp = SimScalar::from_i32(1000);
    arch.max_shields = SimScalar::ZERO;
    arch.life_armor = SimScalar::ZERO;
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

/// Plays one tick with `commands`, asserts it raised no diagnostic and returns the arcs of the
/// tick's `SplashVisual` events, one entry per event.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) -> Vec<Option<ArcView>> {
    let tick = Tick(world.current_tick);
    let snapshot = world.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    snapshot
        .combat_events
        .iter()
        .filter_map(|event| match event {
            CombatEventVisual::SplashVisual { arc, .. } => Some(*arc),
            _ => None,
        })
        .collect()
}

/// A scene: blue's attacker at the centre armed with `shape`'s scratch weapon (offset by the
/// target's radius when `offset`), red's target 2 world units east (edge to edge 1.5), and a
/// red bystander at each of `others`, given relative to the target's centre. Orders the attack,
/// plays until the target is struck (at most 80 ticks), and returns the life each bystander lost.
fn strike(shape: SplashShape, offset: bool, others: &[SimVec2]) -> Vec<SimScalar> {
    strike_with_events(shape, offset, others).0
}

/// [`strike`], with the arcs of the `SplashVisual` events of the tick the target was struck on.
fn strike_with_events(
    shape: SplashShape,
    offset: bool,
    others: &[SimVec2],
) -> (Vec<SimScalar>, Vec<Option<ArcView>>) {
    let mut world = world();
    let mut weapon = scratch_weapon(&world, shape);
    weapon
        .splash
        .as_mut()
        .expect("a splash weapon")
        .offset_by_unit_radius = offset;
    let gunner = register(&mut world, "arc_gunner", Some(weapon));
    let body = register(&mut world, "arc_body", None);
    let origin = at(s(CENTRE), s(CENTRE));
    let attacker = world.spawn_unit(gunner, BLUE, origin).expect("open ground");
    let target_at = at(s(CENTRE + 2.0), s(CENTRE));
    let target = world.spawn_unit(body, RED, target_at).expect("open ground");
    let bystanders: Vec<EntityId> = others
        .iter()
        .map(|&relative| {
            world
                .spawn_unit(body, RED, target_at + relative)
                .expect("open ground")
        })
        .collect();
    let full = SimScalar::from_i32(1000);
    let order = PlayerCommand {
        player_id: BLUE,
        entities: vec![attacker],
        order: UnitOrder::attack(target),
        queue: false,
    };
    let mut splashes = step_with(&mut world, vec![order]);
    for _ in 0..80 {
        if vitals(&world, target) < full {
            break;
        }
        splashes = step_with(&mut world, Vec::new());
    }
    assert_eq!(
        full - vitals(&world, target),
        SimScalar::from_i32(DAMAGE),
        "the target takes the direct strike once"
    );
    let losses = bystanders
        .iter()
        .map(|&id| full - vitals(&world, id))
        .collect();
    (losses, splashes)
}

/// A-1: the half disc strikes ahead and beside, and spares the unit behind the target that a
/// circle of the same zone strikes.
#[test]
fn b19_a_half_disc_strikes_in_front_of_the_target_and_spares_behind_it() {
    let radius = s(BODY);
    let reach = SimScalar::from_i32(REACH);
    // Ahead along the attack and beside the target to the north and south, each with its edge
    // 1 world unit from the target's centre.
    let ahead = at(s(1.25), SimScalar::ZERO);
    let north = at(SimScalar::ZERO, s(1.25));
    let south = at(SimScalar::ZERO, -s(1.25));
    // Behind: its disc ends 2⁻¹⁶ short of the line through the target across the attack.
    let behind = at(-(radius + epsilon()), reach);
    let others = [ahead, north, south, behind];
    let hit = SimScalar::from_i32(DAMAGE);
    let zero = SimScalar::ZERO;
    assert_eq!(
        strike(arc(180), false, &others),
        vec![hit, hit, hit, zero],
        "the half disc"
    );
    assert_eq!(
        strike(SplashShape::Circle, false, &others),
        vec![hit, hit, hit, hit],
        "the circle of the same zone"
    );
}

/// A-2: a disc 2⁻¹⁶ inside the half plane is struck, one 2⁻¹⁶ beyond it is not; a narrower arc
/// spares a unit beside the attack a wider one strikes.
#[test]
fn b19_the_arc_boundary_is_exact_and_its_width_counts() {
    let radius = s(BODY);
    let inside = at(-(radius - epsilon()), s(1.0));
    let outside = at(-(radius + epsilon()), s(1.0));
    let hit = SimScalar::from_i32(DAMAGE);
    assert_eq!(
        strike(arc(180), false, &[inside, outside]),
        vec![hit, SimScalar::ZERO]
    );
    // 1.5 to the north of the target, its edge 1.25 from the search point: 90° off the attack.
    let beside = at(SimScalar::ZERO, s(1.5));
    assert_eq!(strike(arc(180), false, &[beside]), vec![hit]);
    assert_eq!(strike(arc(90), false, &[beside]), vec![SimScalar::ZERO]);
}

/// A-3: an arc offset by the target's radius is searched from the target's near edge, so a unit
/// beside that edge, behind the target's centre, is struck; centred on the target's centre it is
/// not.
#[test]
fn b19_an_offset_arc_is_searched_from_the_targets_near_edge() {
    let radius = s(BODY);
    // Its centre 0.3 behind the target's centre and 1 to the side: its disc ends 0.05 short of
    // the line through the target's centre across the attack, and reaches 0.2 beyond the line
    // through the near edge (0.25 behind the centre).
    let beside_edge = at(-(radius + s(0.05)), s(1.0));
    let hit = SimScalar::from_i32(DAMAGE);
    assert_eq!(strike(arc(180), true, &[beside_edge]), vec![hit]);
    assert_eq!(
        strike(arc(180), false, &[beside_edge]),
        vec![SimScalar::ZERO]
    );
}

/// A-5 (B-257): the search's `SplashVisual` carries the arc for its look: facing from the
/// struck point back towards the attacker (west, a half turn) and the arc's half-angle, offset
/// or not; a circle's carries none.
#[test]
fn b257_an_arcs_splash_event_carries_its_facing_and_half_angle() {
    for offset in [false, true] {
        let (_, splashes) = strike_with_events(arc(180), offset, &[]);
        let [Some(arc)] = splashes.as_slice() else {
            panic!("one splash event with an arc, offset {offset}: {splashes:?}");
        };
        let facing = arc.facing_rad.rem_euclid(std::f32::consts::TAU);
        assert!(
            (facing - std::f32::consts::PI).abs() < 1e-4,
            "towards the attacker: {facing}"
        );
        assert!((arc.half_angle_rad - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    }
    let (_, narrow) = strike_with_events(arc(90), false, &[]);
    let [Some(narrow)] = narrow.as_slice() else {
        panic!("one splash event with an arc: {narrow:?}");
    };
    assert!((narrow.half_angle_rad - std::f32::consts::FRAC_PI_4).abs() < 1e-4);
    let (_, circle) = strike_with_events(SplashShape::Circle, false, &[]);
    assert_eq!(circle, vec![None], "a circle publishes no arc");
}

/// A-4: every shipped arc centred on its target carries the 5.0.14 Ultralisk cleave's
/// `KaiserBladesDamage` area: one zone of radius 2 at fraction 0.33, 180° wide (the 45° entry of
/// the same radius and fraction lies inside it), centred on the target's near edge
/// (`OffsetByUnitRadius` from `DU_WEAP`), on a melee weapon; and at least one row carries one.
/// Every arc centred on its attacker is the Hellbat's `HellionTankSearch` (plan
/// `2026-12-15-hellbat-archon-battlecruiser` V-1): 45° wide, one zone of radius 2 beyond the
/// attacker's own radius at fraction 1, not offset.
#[test]
fn b19_the_shipped_arcs_are_the_ultralisk_cleave() {
    let world = world();
    let arcs: Vec<_> = world
        .catalog
        .archetypes()
        .flat_map(|arch| [&arch.weapon, &arch.ground_weapon, &arch.air_weapon])
        .flatten()
        .filter_map(|weapon| {
            weapon
                .splash
                .as_ref()
                .filter(|splash| matches!(splash.shape, SplashShape::Arc(_)))
                .map(|splash| (weapon, splash))
        })
        .collect();
    assert!(!arcs.is_empty(), "the shipped catalog carries an arc");
    let (at_attacker, arcs): (Vec<_>, Vec<_>) = arcs
        .into_iter()
        .partition(|(_, splash)| splash.impact == SplashImpact::Attacker);
    assert!(!at_attacker.is_empty(), "the Hellbat analogue's cone");
    for (weapon, splash) in at_attacker {
        assert_eq!(
            splash.shape,
            SplashShape::Arc(SplashArc {
                // 22.5° either side: 65 536 × 22.5 ÷ 360 binary units.
                half_angle: SimAngle::from_raw(4096)
            }),
            "{}",
            weapon.name
        );
        assert_eq!(splash.zones.len(), 1, "{}", weapon.name);
        assert_eq!(splash.zones[0].fraction, SimScalar::ONE);
        assert!(!splash.offset_by_unit_radius);
    }
    for (weapon, splash) in arcs {
        assert!(weapon.melee, "{}", weapon.name);
        assert_eq!(
            splash.shape,
            SplashShape::Arc(SplashArc {
                half_angle: SimAngle::from_degrees(90)
            })
        );
        assert_eq!(
            splash.zones,
            vec![SplashZone {
                radius: SimScalar::from_i32(2),
                fraction: SimScalar::from_f32_lossy(0.33),
            }]
        );
        assert!(splash.offset_by_unit_radius);
        assert_eq!(splash.impact, SplashImpact::Target);
    }
}
