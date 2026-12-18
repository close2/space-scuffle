//! Dynamic checksum sensitivity and replay verification through public APIs.
//!
//! Independent single-field mutations expose omissions before divergent state has
//! produced visible movement or damage. Replay checks compare full entities as well
//! as digests; catalog identities are selected by capabilities, never hardcoded.

#![allow(clippy::expect_used, clippy::too_many_lines, clippy::type_complexity)]

use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_types::Supply;
#[path = "support/scratch_storm.rs"]
mod scratch_storm;

use scratch_storm::{open_storm, ScratchStorm};
use sim_core::{ActiveBuff, ActiveProjectile, Entity, SimWorld, WeaponPhase, WeaponSpec};
use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, PlayerVisionMap, RampDir, ResourceKind, ResourceNode,
    TerrainKind, VisionSource, Watchtower,
};
use sim_types::{
    AnimState, ArmorClassId, AttributeFlags, EntityId, MoverType, PlayerCommand, PlayerId,
    PlayerSlot, ProjectileTargetLossBehavior, SimAngle, SimScalar, SimVec2, SplashSpec, Tick,
    TickBundle, UnitOrder, UnitStatDeltas, WeaponClassId, WeaponVisualKind,
};
use sim_types::{Attribute, AttributeBonuses};
use std::collections::BTreeSet;

/// The first player slot, which every mutation below edits.
const P0: PlayerSlot = PlayerSlot::ALL[0];

fn point(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

fn world() -> SimWorld {
    let map = GameMap::from_cells(
        16,
        16,
        vec![MapCell::default_ground(CliffLevel(0)); 256],
        vec![ResourceNode {
            pos: point(12, 12),
            kind: ResourceKind::Mineral,
            remaining: 500,
            cell: (12, 12),
            placed: None,
        }],
        vec![Watchtower {
            id: EntityId(100),
            pos: point(8, 8),
            capture_radius: SimScalar::ONE,
            reveal_radius: SimScalar::from_i32(3),
            controlling_player: None,
        }],
    )
    .expect("fixture dimensions match its 256 cells");
    let mut world = sim_fixtures::world(map, 1234);
    let unit_type = world
        .catalog
        .archetypes()
        .find(|archetype| {
            archetype.default_locomotion.max_speed > SimScalar::ZERO && archetype.weapon.is_some()
        })
        .expect("catalog contains a mobile armed archetype")
        .unit_type_id;
    world
        .spawn_unit(unit_type, PlayerId(0), point(3, 3))
        .expect("selected archetype exists");
    world
}

fn weapon() -> WeaponSpec {
    world()
        .catalog
        .archetypes()
        .find_map(|archetype| archetype.weapon.clone())
        .expect("catalog contains an armed archetype")
}

fn projectile() -> ActiveProjectile {
    ActiveProjectile {
        id: 1,
        owner: PlayerId(0),
        attacker_id: Some(EntityId(1)),
        source_pos: point(1, 1),
        current_pos: point(2, 2),
        target_id: Some(EntityId(2)),
        target_pos: point(3, 3),
        target_mover: MoverType::Ground,
        speed: SimScalar::ONE,
        weapon_spec: weapon(),
        source_slug: Some("fixture-source".to_owned()),
        remaining_lifetime_ticks: 25,
        strikes: 1,
        target_teleport_count: 0,
        mover: None,
        phase: 0,
        travelled: SimScalar::ZERO,
        frame: SimAngle::ZERO,
        heading: SimAngle::ZERO,
        throw_draw: None,
        chain: Vec::new(),
        attacker_plane: MoverType::Ground,
    }
}

fn assert_mutations<T: Clone + PartialEq>(
    original: &T,
    mutations: &[(&str, fn(&mut T))],
    mut checksum: impl FnMut(&T) -> u64,
) {
    let baseline = checksum(original);
    for (name, mutate) in mutations {
        let mut changed = original.clone();
        mutate(&mut changed);
        assert!(changed != *original, "mutation must change {name}");
        assert_ne!(baseline, checksum(&changed), "checksum omitted {name}");
    }
}

// Each entry performs a real semantic-state mutation; this is not a second encoder.
macro_rules! mutations {
    ($ty:ty; $($field:ident => $value:expr),+ $(,)?) => {
        &[$({
            let mutate: fn(&mut $ty) = |state| { state.$field = $value; };
            (stringify!($field), mutate)
        }),+]
    };
}

/// Plan `2026-11-23-production-queue` D-1, D-6: every field of a queued job is hashed,
/// `in_production` included, each mutated alone on a job in an entity's queue.
#[test]
fn every_production_job_field_changes_the_world_checksum() {
    let mut world = world();
    let original = sim_core::production::ProductionJob {
        item: sim_core::production::ProductionItem::Unit(sim_types::UnitTypeId(0)),
        remaining_ticks: 7,
        total_ticks: 9,
        reserved_supply: Supply::whole(3),
        in_production: false,
        paid_minerals: 5,
        paid_gas: 6,
    };
    assert_mutations(
        &original,
        mutations! { sim_core::production::ProductionJob;
            item => sim_core::production::ProductionItem::Research(4),
            remaining_ticks => 8,
            total_ticks => 10,
            reserved_supply => Supply::whole(2),
            in_production => true,
            paid_minerals => 4,
            paid_gas => 5,
        },
        |job| {
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture has entity 1")
                .production_queue = [*job].into();
            world.compute_checksum()
        },
    );
}

/// Plan `2026-11-25-rallies` D-2, P-1: a structure's routes are hashed whole. Changing a
/// route's slot, adding a waypoint, changing a waypoint's target, adding a second route or
/// removing the route each change the checksum.
#[test]
fn every_rally_route_change_changes_the_world_checksum() {
    use sim_types::{RallyRoute, RallyTarget, ResourceNodeId};
    let mut world = world();
    let original = vec![RallyRoute::single(0, RallyTarget::Point(point(3, 5)))];
    assert_mutations(
        &original,
        &[
            ("the route's slot", |routes: &mut Vec<RallyRoute>| {
                routes[0].slot = 1;
            }),
            ("a second waypoint", |routes: &mut Vec<RallyRoute>| {
                routes[0].waypoints.push(RallyTarget::Unit(EntityId(2)));
            }),
            ("the waypoint's target", |routes: &mut Vec<RallyRoute>| {
                routes[0].waypoints[0] = RallyTarget::Point(point(3, 6));
            }),
            ("the waypoint's kind", |routes: &mut Vec<RallyRoute>| {
                routes[0].waypoints[0] = RallyTarget::Node(ResourceNodeId(0));
            }),
            ("a second route", |routes: &mut Vec<RallyRoute>| {
                routes.push(RallyRoute::single(1, RallyTarget::Unit(EntityId(2))));
            }),
            ("no route", |routes: &mut Vec<RallyRoute>| routes.clear()),
        ],
        |routes| {
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture has entity 1")
                .rallies
                .clone_from(routes);
            world.compute_checksum()
        },
    );
}

#[test]
fn every_public_entity_field_changes_the_world_checksum() {
    let mut world = world();
    let original = world.entities[&EntityId(1)].clone();
    let unit_type = original.unit_type_id;
    assert_mutations(
        &original,
        mutations! { Entity;
            id => EntityId(88),
            unit_type_id => sim_types::UnitTypeId(u16::MAX),
            owner => PlayerId(1),
            position => point(4, 3),
            pos_at_tick_start => point(3, 4),
            velocity => point(1, 2),
            // Plan `2026-12-03-slowing-and-no-deceleration` D-1: the unit's own motion.
            own_velocity => point(2, 1),
            heading => SimAngle::PI,
            turret_angle => SimAngle::PI,
            hp => SimScalar::from_i32(-1),
            shields => SimScalar::from_i32(-1),
            energy => SimScalar::from_i32(-1),
            ticks_since_last_damage => 7,
            order_queue => [UnitOrder::Stop].into(),
            current_funnel_waypoints => vec![point(5, 5)],
            weapon_phase => WeaponPhase::Cooldown,
            weapon_cooldown_remaining => 7,
            pending_strikes => Some(sim_core::PendingStrikes { target_id: EntityId(2), plane: MoverType::Ground, remaining: 1, ticks_until_next: 5, channeled: false }),
            pending_line => Some(sim_core::PendingLine { points: vec![point(1, 2)], ticks_until_next: 2, plane: MoverType::Ground, angle: SimAngle::PI, primary: EntityId(2), struck: vec![EntityId(3)], view: sim_core::PendingLineView { effect: sim_types::EffectSource::default(), line: None, count: 2 } }),
            active_buffs => vec![ActiveBuff { buff_id: 1, remaining_ticks: 2, speed_multiplier: SimScalar::ONE, attack_rate_multiplier: SimScalar::ONE }],
            production_queue => [sim_core::production::ProductionJob { item: sim_core::production::ProductionItem::Unit(sim_types::UnitTypeId(0)), remaining_ticks: 7, total_ticks: 9, reserved_supply: Supply::whole(3), in_production: true, paid_minerals: 5, paid_gas: 6 }].into(),
            task => sim_core::UnitTask { legs: 2, ..Default::default() },
            // Plan `2026-11-22-harvest-timing` D-5: the return-delay countdown.
            task => sim_core::UnitTask { return_ticks: 3, ..Default::default() },
            // Plan `2026-11-24-hidden-harvesters` D-3, P-8: the housing structure.
            task => sim_core::UnitTask { housed_in: Some(EntityId(2)), ..Default::default() },
            cargo => Some(sim_core::Cargo { kind: ResourceKind::Gas, amount: 5 }),
            construction => Some(sim_core::production::construction::Construction {
                remaining_ticks: 3,
                total_ticks: 4,
                hp_per_tick: SimScalar::ONE,
                final_hp_residue: SimScalar::ZERO,
                paid_minerals: 100,
                paid_gas: 0,
                last_worked_tick: None,
                raising: sim_core::production::construction::Raising::Builders,
                consumed_builder: None,
                shields_per_tick: SimScalar::ZERO,
                final_shields_residue: SimScalar::ZERO,
            }),
            // Plan `2026-12-10-faction-construction` §6: the raiser, the hidden builder and the shield gain.
            construction => Some(sim_core::production::construction::Construction {
                remaining_ticks: 3,
                total_ticks: 4,
                hp_per_tick: SimScalar::ONE,
                final_hp_residue: SimScalar::ZERO,
                paid_minerals: 100,
                paid_gas: 0,
                last_worked_tick: None,
                raising: sim_core::production::construction::Raising::Itself,
                consumed_builder: None,
                shields_per_tick: SimScalar::ZERO,
                final_shields_residue: SimScalar::ZERO,
            }),
            construction => Some(sim_core::production::construction::Construction {
                remaining_ticks: 3,
                total_ticks: 4,
                hp_per_tick: SimScalar::ONE,
                final_hp_residue: SimScalar::ZERO,
                paid_minerals: 100,
                paid_gas: 0,
                last_worked_tick: None,
                raising: sim_core::production::construction::Raising::Builders,
                consumed_builder: Some(sim_core::production::construction::ConsumedBuilder { unit: EntityId(2), release: true }),
                shields_per_tick: SimScalar::ZERO,
                final_shields_residue: SimScalar::ZERO,
            }),
            construction => Some(sim_core::production::construction::Construction {
                remaining_ticks: 3,
                total_ticks: 4,
                hp_per_tick: SimScalar::ONE,
                final_hp_residue: SimScalar::ZERO,
                paid_minerals: 100,
                paid_gas: 0,
                last_worked_tick: None,
                raising: sim_core::production::construction::Raising::Builders,
                consumed_builder: None,
                shields_per_tick: SimScalar::ONE,
                final_shields_residue: SimScalar::ZERO,
            }),
            construction => Some(sim_core::production::construction::Construction {
                remaining_ticks: 3,
                total_ticks: 4,
                hp_per_tick: SimScalar::ONE,
                final_hp_residue: SimScalar::ZERO,
                paid_minerals: 100,
                paid_gas: 0,
                last_worked_tick: None,
                raising: sim_core::production::construction::Raising::Builders,
                consumed_builder: None,
                shields_per_tick: SimScalar::ZERO,
                final_shields_residue: SimScalar::ONE,
            }),
            captured_supply_used => Supply::whole(99),
            captured_supply_provided => Supply::whole(99),
            // Plan `2026-11-23-production-queue` D-3, D-6: each rally variant is hashed.
            rallies => vec![sim_types::RallyRoute::single(0, sim_types::RallyTarget::Point(point(3, 5)))],
            rallies => vec![sim_types::RallyRoute::single(0, sim_types::RallyTarget::Unit(EntityId(2)))],
            rallies => vec![sim_types::RallyRoute::single(0, sim_types::RallyTarget::Node(sim_types::ResourceNodeId(0)))],
            is_mineral_walking => true,
            is_holding_position => true,
            current_anim => AnimState::Attack,
            last_hit_angle => SimAngle::PI,
            shield_hit_flash_ticks => 7,
            hull_hit_flash_ticks => 7,
            current_target => Some(EntityId(2)),
            // Plan `2026-11-24-fire-rules` D-8: the target the weapon chose inside an attack order.
            weapon_target => Some(EntityId(2)),
            is_immobile => true,
            unpushable => true,
            is_sieged => true,
            siege_weapon => Some(Box::new(weapon())),
            active_mode => Some("fixture-mode".to_owned()),
            channeling_remaining_ticks => 7,
            pending_ability => Some((1, Some(point(3, 4)), Some(EntityId(2)))),
            // Plan `2026-12-10-faction-construction` §6: the foundation a consumed builder is inside.
            inside_foundation => Some(EntityId(2)),
            ability_cooldowns => [1, 2, 3, 4],
            is_cloaked => true,
            max_hp => SimScalar::from_i32(-1),
            is_completed => false,
            is_invulnerable => true,
            cast_lock_ticks => 9,
            displacement => Some(sim_core::effects::Displacement {
                node: sim_types::EffectId(1),
                context: sim_types::EffectContext {
                    owner: PlayerId(1),
                    caster: Some(EntityId(2)),
                    ability: sim_types::AbilitySource::default(),
                    origin: point(1, 1),
                    source_point: point(2, 2),
                    target: sim_types::EffectTarget::Unit(EntityId(1)),
                    cast_point: None,
                },
                from: point(3, 3),
                to: point(4, 4),
                start_tick: Tick(5),
            }),
            // Plan `2026-11-23-vision-and-detection` D-7: the reveal counters, per player.
            attack_reveal_ticks => {
                let mut ticks = sim_types::PerPlayer::<u16>::default();
                ticks[PlayerSlot::ALL[1]] = 54;
                ticks
            },
            // Plan `2026-11-24-weapon-validation` D-7: the teleport count.
            teleport_count => 1,
            // Plan `2026-12-07-transport-unload-cadence` D-3, P-16: the carrier's unload period.
            unload_cooldown => 18,
            // Its Amendment 1, P-A21: the boarding place and the unload here, its presence and
            // its idle ticks.
            boarding_seq => 3,
            unload_here => Some(sim_core::UnloadHere { idle_ticks: 0, boarded_before: 0 }),
            unload_here => Some(sim_core::UnloadHere { idle_ticks: 7, boarded_before: 0 }),
            // Plan `2026-12-09-nydus-network` P-21 (schema 87): the door's load period and the
            // stream's boarding bound.
            load_cooldown => 4,
            unload_here => Some(sim_core::UnloadHere { idle_ticks: 0, boarded_before: 5 }),
            // Plan `2026-12-07-transport-unload-cadence` P-16: the Unload All At point.
            order_queue => [UnitOrder::UnloadAt { target: point(6, 2) }].into(),
        },
        |entity| {
            world.entities.insert(EntityId(1), entity.clone());
            world.compute_checksum()
        },
    );
    assert_ne!(unit_type, sim_types::UnitTypeId(u16::MAX));
}

/// A one-phase mover admitting any distance, for W-6 (plan `2026-11-27-weapon-delivery` D-6).
fn mover() -> sim_types::MissileMover {
    sim_types::MissileMover {
        up_to_range: None,
        phases: vec![sim_types::MissilePhase {
            speed: None,
            acceleration: SimScalar::HALF,
            max_speed: SimScalar::from_i32(2),
            ends: None,
            throw: None,
            turn_rate: None,
        }],
    }
}

/// [`mover`] with its phase changed by `edit`.
fn with_phase(edit: fn(&mut sim_types::MissilePhase)) -> sim_types::MissileMover {
    let mut changed = mover();
    for phase in &mut changed.phases {
        edit(phase);
    }
    changed
}

/// T-10 (plan `2026-11-27-missile-throws-and-escorts` §5): a projectile whose mover's phase
/// differs from another's in one value of its throw or turn rate alone, the option tags
/// included, gives a different world checksum; the same phase gives the same checksum.
#[test]
fn a_phases_throw_and_turn_rate_each_change_the_world_checksum() {
    use sim_types::{AngleBand, MissilePhase, ThrowSpec};
    let mut world = world();
    let mut checksum = |phase: MissilePhase| {
        let mut flying = projectile();
        let mut mover = mover();
        mover.phases = vec![phase];
        flying.weapon_spec.missile_movers = vec![mover];
        flying.mover = Some(0);
        world.projectiles = vec![flying];
        world.compute_checksum()
    };
    let band = AngleBand {
        inner: SimAngle::from_raw(10),
        outer: SimAngle::from_raw(20),
    };
    let throw = ThrowSpec {
        yaw: SimAngle::from_raw(100),
        horizontal: SimScalar::HALF,
        yaw_band: None,
        pitch_band: None,
        rise: SimScalar::HALF,
        gravity: SimScalar::ZERO,
    };
    let base = MissilePhase {
        throw: Some(throw),
        ..mover().phases[0]
    };
    let reference = checksum(base);
    assert_eq!(checksum(base), reference, "the same phase hashes the same");
    let variants: Vec<(&str, MissilePhase)> = vec![
        (
            "no throw",
            MissilePhase {
                throw: None,
                ..base
            },
        ),
        (
            "yaw",
            MissilePhase {
                throw: Some(ThrowSpec {
                    yaw: SimAngle::from_raw(101),
                    ..throw
                }),
                ..base
            },
        ),
        (
            "horizontal",
            MissilePhase {
                throw: Some(ThrowSpec {
                    horizontal: SimScalar::ONE,
                    ..throw
                }),
                ..base
            },
        ),
        (
            "yaw band",
            MissilePhase {
                throw: Some(ThrowSpec {
                    yaw_band: Some(band),
                    ..throw
                }),
                ..base
            },
        ),
        (
            "pitch band",
            MissilePhase {
                throw: Some(ThrowSpec {
                    pitch_band: Some(band),
                    ..throw
                }),
                ..base
            },
        ),
        (
            "band inner",
            MissilePhase {
                throw: Some(ThrowSpec {
                    yaw_band: Some(AngleBand {
                        inner: SimAngle::from_raw(11),
                        ..band
                    }),
                    ..throw
                }),
                ..base
            },
        ),
        (
            "rise",
            MissilePhase {
                throw: Some(ThrowSpec {
                    rise: SimScalar::ONE,
                    ..throw
                }),
                ..base
            },
        ),
        (
            "gravity",
            MissilePhase {
                throw: Some(ThrowSpec {
                    gravity: SimScalar::ONE,
                    ..throw
                }),
                ..base
            },
        ),
        (
            "turn rate",
            MissilePhase {
                turn_rate: Some(SimAngle::from_raw(1)),
                ..base
            },
        ),
    ];
    for (what, phase) in variants {
        assert_ne!(checksum(phase), reference, "{what} is hashed");
    }
    let with_band = |outer: u16| MissilePhase {
        throw: Some(ThrowSpec {
            yaw_band: Some(AngleBand {
                outer: SimAngle::from_raw(outer),
                ..band
            }),
            ..throw
        }),
        ..base
    };
    assert_ne!(
        checksum(with_band(20)),
        checksum(with_band(21)),
        "the band's outer bound is hashed"
    );
    let turning = |raw: u16| MissilePhase {
        throw: None,
        turn_rate: Some(SimAngle::from_raw(raw)),
        ..base
    };
    assert_ne!(
        checksum(turning(1)),
        checksum(turning(2)),
        "the turn rate's value is hashed"
    );
}

/// M-6 (plan `2026-11-28-missile-movers-b52` D-5): two projectiles whose weapons differ only in
/// one phase end's variant, `Flown(1)` against `Remaining(1)`, give different world checksums.
#[test]
fn a_phase_ends_variant_alone_changes_the_world_checksum() {
    let mut world = world();
    let mut checksum = |end: sim_types::PhaseEnd| {
        let mut flying = projectile();
        let mut mover = mover();
        mover.phases.insert(
            0,
            sim_types::MissilePhase {
                ends: Some(end),
                ..mover.phases[0]
            },
        );
        flying.weapon_spec.missile_movers = vec![mover];
        flying.mover = Some(0);
        world.projectiles = vec![flying];
        world.compute_checksum()
    };
    assert_ne!(
        checksum(sim_types::PhaseEnd::Flown(SimScalar::ONE)),
        checksum(sim_types::PhaseEnd::Remaining(SimScalar::ONE)),
        "the variant tag is hashed"
    );
}

#[test]
fn every_projectile_field_and_live_effect_state_changes_the_world_checksum() {
    let mut world = world();
    assert_mutations(
        &projectile(),
        mutations! { ActiveProjectile;
            id => 2, owner => PlayerId(1), attacker_id => None,
            source_pos => point(2, 1), current_pos => point(3, 2), target_id => None,
            target_pos => point(4, 3), speed => SimScalar::from_i32(2),
            weapon_spec => { let mut changed = weapon(); changed.base_damage += SimScalar::ONE; changed },
            source_slug => None, remaining_lifetime_ticks => 24, strikes => 2,
            // Plan `2026-11-24-weapon-validation` D-7: the target's teleport count at launch.
            target_teleport_count => 1,
            // W-6 (plan `2026-11-27-weapon-delivery` D-6): the chosen mover, its phase and the
            // path flown since the release.
            mover => Some(0), mover => Some(1), phase => 1, travelled => SimScalar::HALF,
            // T-10 (plan `2026-11-27-missile-throws-and-escorts` D-2): the release's frame, the
            // heading flown and the banded throw's draw, each value alone.
            frame => SimAngle::from_raw(1), heading => SimAngle::from_raw(1),
            throw_draw => Some(sim_core::ThrowDraw { yaw: SimAngle::ZERO, horizontal: SimScalar::ONE }),
            throw_draw => Some(sim_core::ThrowDraw { yaw: SimAngle::from_raw(1), horizontal: SimScalar::ONE }),
            throw_draw => Some(sim_core::ThrowDraw { yaw: SimAngle::ZERO, horizontal: SimScalar::HALF }),
            // Plan `2026-11-05-sc2-deviation-fixes` WP8d: the bounce chain's units, its length
            // and an id alone.
            chain => vec![EntityId(2)],
            chain => vec![EntityId(2), EntityId(3)],
            // P-7 (plan `2026-12-08-control-spells` D-8): the attacker's plane at the release.
            attacker_plane => MoverType::Air, attacker_plane => MoverType::CliffWalker,
        },
        |projectile| {
            world.projectiles = vec![projectile.clone()];
            world.compute_checksum()
        },
    );
    // The effect engine replaced the hazard zones (plan `2026-11-10-spellcaster-mechanics` D-12).
    // Each field of its state is mutated by the unit test in `sim_core::checksum::encoding`;
    // through the public API, a storm open on empty ground (a persistent alone) and one on the
    // unit (its status and damage) each move the checksum.
    ScratchStorm::GAME.install(&mut world);
    world.projectiles.clear();
    let empty = world.compute_checksum();
    open_storm(&mut world, PlayerId(1), point(12, 3));
    assert_eq!(world.effects().persistents().len(), 1);
    assert_eq!(world.effects().statuses().len(), 0);
    let one_persistent = world.compute_checksum();
    assert_ne!(empty, one_persistent, "checksum omitted a persistent");
    open_storm(&mut world, PlayerId(1), point(3, 3));
    assert_eq!(world.effects().statuses().len(), 1);
    assert_ne!(
        one_persistent,
        world.compute_checksum(),
        "checksum omitted a status"
    );
}

/// The delay of a weapon's first strike (plan `2026-11-23-strike-delays` D-6) is hashed with the
/// weapon a projectile in flight carries.
#[test]
fn a_projectiles_first_strike_delay_changes_the_world_checksum() {
    let mut world = world();
    let mut checksum_with_delay = |delay: u16| {
        let mut projectile = projectile();
        projectile.weapon_spec.first_strike_delay_ticks = delay;
        world.projectiles = vec![projectile];
        world.compute_checksum()
    };
    assert_ne!(
        checksum_with_delay(0),
        checksum_with_delay(1),
        "checksum omitted the first strike's delay"
    );
}

/// Whether a weapon's unit may move while it attacks, and whether it fires outside an attack
/// order (plan `2026-11-23-turret-wind-up` D-9), are hashed with the weapon a projectile in flight
/// carries: each field alone changes the checksum.
#[test]
fn a_projectiles_movement_and_order_rules_change_the_world_checksum() {
    let mut world = world();
    let mut checksum_with = |movement: sim_types::AllowedMovement, outside: bool| {
        let mut projectile = projectile();
        projectile.weapon_spec.allowed_movement = movement;
        projectile.weapon_spec.fires_outside_attack_order = outside;
        world.projectiles = vec![projectile];
        world.compute_checksum()
    };
    let stopped = checksum_with(sim_types::AllowedMovement::Stopped, false);
    let slowing = checksum_with(sim_types::AllowedMovement::Slowing, false);
    let moving = checksum_with(sim_types::AllowedMovement::Moving, false);
    assert_ne!(stopped, slowing, "checksum omitted Slowing");
    assert_ne!(stopped, moving, "checksum omitted Moving");
    assert_ne!(slowing, moving, "checksum confused Slowing and Moving");
    assert_ne!(
        stopped,
        checksum_with(sim_types::AllowedMovement::Stopped, true),
        "checksum omitted whether the weapon fires outside an attack order"
    );
}

/// Whether a weapon may fire at targets other than its attack order's, and whether it locks its
/// turret while firing (plan `2026-11-24-fire-rules` D-8), are hashed with the weapon a projectile
/// in flight carries: each field alone changes the checksum.
#[test]
fn a_projectiles_fire_rules_change_the_world_checksum() {
    let mut world = world();
    let mut checksum_with = |others: bool, lock: bool| {
        let mut projectile = projectile();
        projectile.weapon_spec.fires_at_other_targets = others;
        projectile.weapon_spec.locks_turret_while_firing = lock;
        world.projectiles = vec![projectile];
        world.compute_checksum()
    };
    let defaults = checksum_with(false, false);
    let others = checksum_with(true, false);
    let lock = checksum_with(false, true);
    assert_ne!(defaults, others, "checksum omitted fires_at_other_targets");
    assert_ne!(defaults, lock, "checksum omitted locks_turret_while_firing");
    assert_ne!(others, lock, "checksum confused the two fire rules");
}

/// V-18 (plan `2026-11-27-launch-and-spell-visibility` D-5): a weapon's launch visibility is
/// hashed with the weapon a projectile in flight carries, each case and the reveal ticks apart;
/// the visibility of a spell node is catalog data and is not: two worlds whose spell tables differ
/// only there, each with the scratch storm open, hash alike.
#[test]
fn a_projectiles_launch_visibility_is_hashed_and_a_spell_nodes_is_not() {
    use sim_types::AttackVisibility;
    let mut flying = world();
    let mut checksum_with = |visibility: AttackVisibility| {
        let mut projectile = projectile();
        projectile.weapon_spec.launch_visibility = visibility;
        flying.projectiles = vec![projectile];
        flying.compute_checksum()
    };
    let checksums = [
        checksum_with(AttackVisibility::Snapshot),
        checksum_with(AttackVisibility::Hidden),
        checksum_with(AttackVisibility::Visible { reveal_ticks: 54 }),
        checksum_with(AttackVisibility::Visible { reveal_ticks: 55 }),
    ];
    let distinct: BTreeSet<u64> = checksums.iter().copied().collect();
    assert_eq!(distinct.len(), checksums.len(), "{checksums:x?}");

    let storm_with = |visibility: &str| {
        let mut world = world();
        let (statuses, effects) = ScratchStorm::GAME.tables();
        let pulse = "node: Damage((amount: 10.0))";
        assert!(effects.contains(pulse), "premise: the pulse is authored so");
        let effects = effects.replace(pulse, &format!("node: Damage((amount: 10.0{visibility}))"));
        let spells = sim_fixtures::spells_with(&statuses, &effects)
            .expect("invariant: the edited scratch tables are valid");
        world
            .catalog
            .set_spell_catalog(spells)
            .expect("invariant: the shipped abilities resolve in the merged tables");
        open_storm(&mut world, PlayerId(1), point(3, 3));
        world.compute_checksum()
    };
    let snapshot = storm_with("");
    assert_eq!(snapshot, storm_with(", visibility: Hidden"));
    assert_eq!(
        snapshot,
        storm_with(", visibility: Visible(reveal_ticks: 54)")
    );
}

/// T-13 of plan `2026-11-26-turret-tracking-weapon` (D-8): whether a weapon's turret tracks any
/// enemy is hashed with the weapon a projectile in flight carries, and the enemy a unit's turret
/// tracks is hashed in the world's table of tracked enemies (Amendment 1): each alone changes the
/// checksum.
#[test]
fn turret_tracking_changes_the_world_checksum() {
    let mut flying = world();
    let mut with_projectile = |tracks: bool| {
        let mut projectile = projectile();
        projectile.weapon_spec.turret_tracks_any_enemy = tracks;
        flying.projectiles = vec![projectile];
        flying.compute_checksum()
    };
    assert_ne!(
        with_projectile(false),
        with_projectile(true),
        "checksum omitted turret_tracks_any_enemy"
    );
    let mut world = world();
    let id = world.entities.keys().next().copied();
    let mut with_tracked = |tracked: Option<EntityId>| {
        if let Some(unit) = id {
            match tracked {
                Some(enemy) => world.tracked_targets.set(unit, enemy),
                None => world.tracked_targets.release(unit),
            }
        }
        world.compute_checksum()
    };
    let none = with_tracked(None);
    let some = with_tracked(Some(EntityId(2)));
    let other = with_tracked(Some(EntityId(3)));
    assert!(id.is_some(), "premise: the fixture world has an entity");
    assert_ne!(none, some, "checksum omitted the tracked enemies");
    assert_ne!(some, other, "checksum omitted the tracked entity's id");
}

#[test]
fn embedded_weapon_fields_and_splash_are_sensitive() {
    let mut world = world();
    let mut original = weapon();
    original.name = "fixture-weapon".to_owned();
    original.visual_kind = WeaponVisualKind::Hitscan;
    original.target_flags = AttributeFlags::LIGHT;
    original.min_range = SimScalar::ZERO;
    original.max_range = SimScalar::ONE;
    original.firing_arc = SimAngle::ZERO;
    original.has_turret = false;
    original.turret_turn_rate = SimAngle::ZERO;
    original.base_damage = SimScalar::ONE;
    original.attribute_bonuses = AttributeBonuses::NONE;
    original.allowed_movement = sim_types::AllowedMovement::Stopped;
    original.stops_without_deceleration = false;
    original.fires_outside_attack_order = false;
    original.fires_at_other_targets = false;
    original.locks_turret_while_firing = false;
    original.turret_tracks_any_enemy = false;
    original.attacks_count = 1;
    original.first_strike_delay_ticks = 0;
    original.strike_interval_ticks = 0;
    original.followup_max_distance = None;
    original.channeled = false;
    original.period_ticks = 1;
    original.damage_point_ticks = 0;
    original.backswing_ticks = 0;
    original.splash = None;
    original.projectile_speed = None;
    original.weapon_class = None;
    original.upgrade_bonus_per_level = SimScalar::ZERO;
    original.bonus_upgrade_per_level = SimScalar::ZERO;
    original.target_loss_behavior = ProjectileTargetLossBehavior::Fizzle;
    original.max_projectile_lifetime_ticks = 1;
    original.suicide_on_attack = false;
    original.structure_strike = None;
    original.attack_visibility = sim_types::AttackVisibility::Snapshot;
    original.missile_validation = sim_types::MissileValidation::default();
    original.launch_visibility = sim_types::AttackVisibility::Snapshot;
    original.missile_movers = Vec::new();
    original.strafe = Some(sim_types::StrafeSpec {
        loiter_radius: SimScalar::from_i32(3),
        loiter_inner_radius: SimScalar::from_i32(2),
    });
    original.bounce = Some(sim_types::BounceSpec {
        search_radius: SimScalar::from_i32(3),
        steps: vec![sim_types::BounceStep {
            damage: SimScalar::from_i32(3),
            upgrade_per_level: SimScalar::ONE,
        }],
    });
    let splash = SplashSpec {
        requires_weapon_range: false,
        zones: vec![
            sim_types::SplashZone {
                radius: SimScalar::ONE,
                fraction: SimScalar::ONE,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_i32(2),
                fraction: SimScalar::HALF,
            },
            sim_types::SplashZone {
                radius: SimScalar::from_i32(3),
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
    let line = sim_types::SplashLine {
        count: None,
        origin: sim_types::SplashLineOrigin::Attacker,
        axis: sim_types::SplashLineAxis::Along,
        offsets: vec![SimScalar::ONE],
        period_ticks: 0,
    };
    assert_mutations(
        &original,
        mutations! { WeaponSpec;
                name => "different-weapon".to_owned(), visual_kind => WeaponVisualKind::Projectile,
                target_flags => AttributeFlags::ARMORED, min_range => SimScalar::ONE,
                max_range => SimScalar::from_i32(2), firing_arc => SimAngle::PI, has_turret => true,
                turret_turn_rate => SimAngle::PI,
                allowed_movement => sim_types::AllowedMovement::Moving, fires_outside_attack_order => true,
                // Plan `2026-12-03-slowing-and-no-deceleration` D-4: `NoDeceleration`.
                stops_without_deceleration => true,
                fires_at_other_targets => true, locks_turret_while_firing => true,
                turret_tracks_any_enemy => true,
                base_damage => SimScalar::from_i32(2),
                attribute_bonuses => AttributeBonuses::NONE.with(Attribute::Massive, SimScalar::ONE), attacks_count => 2,
                first_strike_delay_ticks => 1, strike_interval_ticks => 1, followup_max_distance => Some(SimScalar::ONE), channeled => true,
                period_ticks => 2, damage_point_ticks => 1, backswing_ticks => 1,
                splash => Some(SplashSpec {
            requires_weapon_range: false,
            zones: vec![
                sim_types::SplashZone { radius: SimScalar::ONE, fraction: SimScalar::ONE },
                sim_types::SplashZone { radius: SimScalar::ONE, fraction: SimScalar::HALF },
                sim_types::SplashZone { radius: SimScalar::ONE, fraction: SimScalar::from_num(0.25) },
            ],
            shape: sim_types::SplashShape::Circle,
            friendly_fire: true,
            offset_by_unit_radius: false,
            impact: sim_types::SplashImpact::Target,
            target_radius_below: None,
            cliff: sim_types::SplashCliff::Same,
            strike_target_on_other_level: false,
        }),
                projectile_speed => Some(SimScalar::ONE), weapon_class => Some(WeaponClassId(3)),
                upgrade_bonus_per_level => SimScalar::ONE, bonus_upgrade_per_level => SimScalar::ONE,
                target_loss_behavior => ProjectileTargetLossBehavior::ImpactLastKnownPosition,
                max_projectile_lifetime_ticks => 2, suicide_on_attack => true,
                structure_strike => Some(sim_types::StructureStrike {
                    damage: SimScalar::ONE, upgrade_per_level: SimScalar::ONE, ignores_armor: true,
                }),
                // Plan `2026-11-23-vision-and-detection` D-7: each case, and the reveal ticks.
                attack_visibility => sim_types::AttackVisibility::Visible { reveal_ticks: 54 },
                attack_visibility => sim_types::AttackVisibility::Hidden,
                // Plan `2026-11-24-weapon-validation` D-7: each flag alone.
                missile_validation => sim_types::MissileValidation { weapon: false, teleport: true },
                missile_validation => sim_types::MissileValidation { weapon: true, teleport: false },
                // Plan `2026-11-27-launch-and-spell-visibility` D-5: each case, and the reveal ticks.
                launch_visibility => sim_types::AttackVisibility::Visible { reveal_ticks: 54 },
                launch_visibility => sim_types::AttackVisibility::Hidden,
                // W-6 (plan `2026-11-27-weapon-delivery` D-6): the movers, each value alone.
                missile_movers => vec![mover()],
                missile_movers => vec![sim_types::MissileMover { up_to_range: Some(SimScalar::ONE), ..mover() }],
                missile_movers => vec![sim_types::MissileMover { phases: vec![], ..mover() }],
                missile_movers => vec![mover(), mover()],
                missile_movers => vec![with_phase(|p| p.speed = Some(SimScalar::ONE))],
                missile_movers => vec![with_phase(|p| p.speed = Some(SimScalar::ZERO))],
                missile_movers => vec![with_phase(|p| p.acceleration = SimScalar::ONE)],
                missile_movers => vec![with_phase(|p| p.max_speed = SimScalar::from_i32(3))],
                missile_movers => vec![with_phase(|p| p.ends = Some(sim_types::PhaseEnd::Flown(SimScalar::ONE)))],
                // M-6 (plan `2026-11-28-missile-movers-b52` D-5): the end's variant alone.
                missile_movers => vec![with_phase(|p| p.ends = Some(sim_types::PhaseEnd::Remaining(SimScalar::ONE)))],
                // Plan `2026-12-03-movement-work-on-solver` D-S1: the strafe, and each radius alone.
                strafe => None,
                strafe => Some(sim_types::StrafeSpec { loiter_radius: SimScalar::from_i32(4), loiter_inner_radius: SimScalar::from_i32(2) }),
                strafe => Some(sim_types::StrafeSpec { loiter_radius: SimScalar::from_i32(3), loiter_inner_radius: SimScalar::ONE }),
                // Plan `2026-11-05-sc2-deviation-fixes` WP8d: the bounce chain, its radius, a step
                // more, and each value of a step alone.
                bounce => None,
                bounce => Some(sim_types::BounceSpec { search_radius: SimScalar::from_i32(4), steps: vec![sim_types::BounceStep { damage: SimScalar::from_i32(3), upgrade_per_level: SimScalar::ONE }] }),
                bounce => Some(sim_types::BounceSpec { search_radius: SimScalar::from_i32(3), steps: vec![sim_types::BounceStep { damage: SimScalar::from_i32(3), upgrade_per_level: SimScalar::ONE }; 2] }),
                bounce => Some(sim_types::BounceSpec { search_radius: SimScalar::from_i32(3), steps: vec![sim_types::BounceStep { damage: SimScalar::from_i32(2), upgrade_per_level: SimScalar::ONE }] }),
                bounce => Some(sim_types::BounceSpec { search_radius: SimScalar::from_i32(3), steps: vec![sim_types::BounceStep { damage: SimScalar::from_i32(3), upgrade_per_level: SimScalar::HALF }] }),
            },
        |weapon| {
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture entity exists")
                .siege_weapon = Some(Box::new(weapon.clone()));
            world.compute_checksum()
        },
    );
    assert_mutations(
        &splash,
        mutations! { SplashSpec;
            zones => vec![sim_types::SplashZone { radius: SimScalar::ONE, fraction: SimScalar::ONE }],
            shape => sim_types::SplashShape::Line(sim_types::SplashLine {
                count: None,
                origin: sim_types::SplashLineOrigin::Attacker,
                axis: sim_types::SplashLineAxis::Along,
                offsets: vec![SimScalar::ONE],
                period_ticks: 0,
            }),
            friendly_fire => true,
            offset_by_unit_radius => true,
            impact => sim_types::SplashImpact::Attacker,
            target_radius_below => Some(SimScalar::ONE),
            cliff => sim_types::SplashCliff::Any,
            strike_target_on_other_level => true,
        },
        |splash| {
            let mut weapon = original.clone();
            weapon.splash = Some(splash.clone());
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture entity exists")
                .siege_weapon = Some(Box::new(weapon));
            world.compute_checksum()
        },
    );
    assert_mutations(
        &line,
        mutations! { sim_types::SplashLine;
            origin => sim_types::SplashLineOrigin::Target,
            axis => sim_types::SplashLineAxis::Across,
            offsets => vec![SimScalar::HALF],
            period_ticks => 2,
        },
        |line| {
            let mut weapon = original.clone();
            let mut changed = splash.clone();
            changed.shape = sim_types::SplashShape::Line(line.clone());
            weapon.splash = Some(changed);
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture entity exists")
                .siege_weapon = Some(Box::new(weapon));
            world.compute_checksum()
        },
    );
    assert_mutations(
        &splash.zones[0],
        mutations! { sim_types::SplashZone;
            radius => SimScalar::ZERO, fraction => SimScalar::HALF,
        },
        |zone| {
            let mut weapon = original.clone();
            let mut changed = splash.clone();
            changed.zones[0] = *zone;
            weapon.splash = Some(changed);
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture entity exists")
                .siege_weapon = Some(Box::new(weapon));
            world.compute_checksum()
        },
    );
}

#[test]
fn phase_order_and_target_loss_payloads_remain_distinct() {
    let mut world = world();
    let phases = [
        WeaponPhase::Ready,
        WeaponPhase::Cooldown,
        WeaponPhase::RotatingToTarget {
            target_id: EntityId(1),
        },
        WeaponPhase::RotatingToTarget {
            target_id: EntityId(2),
        },
        WeaponPhase::Windup {
            target_id: EntityId(1),
            remaining_ticks: 1,
        },
        WeaponPhase::Windup {
            target_id: EntityId(2),
            remaining_ticks: 1,
        },
        WeaponPhase::Windup {
            target_id: EntityId(1),
            remaining_ticks: 2,
        },
        WeaponPhase::Backswing {
            target_id: EntityId(1),
            remaining_ticks: 1,
        },
        WeaponPhase::Backswing {
            target_id: EntityId(2),
            remaining_ticks: 1,
        },
        WeaponPhase::Backswing {
            target_id: EntityId(1),
            remaining_ticks: 2,
        },
    ];
    let mut checksums = BTreeSet::new();
    for phase in phases {
        world
            .entities
            .get_mut(&EntityId(1))
            .expect("fixture entity exists")
            .weapon_phase = phase;
        assert!(checksums.insert(world.compute_checksum()));
    }
    let unit_type = world.entities[&EntityId(1)].unit_type_id;
    let orders = [
        UnitOrder::Idle,
        UnitOrder::Move {
            target: point(1, 2),
        },
        UnitOrder::Move {
            target: point(2, 1),
        },
        UnitOrder::AttackMove {
            target: point(1, 2),
        },
        UnitOrder::AttackMove {
            target: point(2, 1),
        },
        UnitOrder::attack(EntityId(1)),
        UnitOrder::attack(EntityId(2)),
        UnitOrder::HoldPosition,
        UnitOrder::Stop,
        UnitOrder::UseStim,
        UnitOrder::ReturnCargo,
        UnitOrder::Produce { unit_type },
        UnitOrder::Produce {
            unit_type: sim_types::UnitTypeId(0),
        },
        UnitOrder::Harvest {
            target: sim_types::ResourceNodeId(1),
        },
        UnitOrder::Harvest {
            target: sim_types::ResourceNodeId(2),
        },
        UnitOrder::Construct {
            foundation: EntityId(1),
        },
        UnitOrder::Construct {
            foundation: EntityId(2),
        },
        UnitOrder::CancelConstruction,
        UnitOrder::Research { upgrade: 1 },
        UnitOrder::Research { upgrade: 2 },
        UnitOrder::CancelProduction { job_index: 0 },
        UnitOrder::CancelProduction { job_index: 1 },
        UnitOrder::Load {
            carrier: EntityId(1),
        },
        UnitOrder::Load {
            carrier: EntityId(2),
        },
        UnitOrder::UnloadAll,
        UnitOrder::Build {
            structure_type: unit_type,
            cell_x: 1,
            cell_y: 2,
        },
        UnitOrder::Build {
            structure_type: unit_type,
            cell_x: 2,
            cell_y: 2,
        },
        UnitOrder::Build {
            structure_type: unit_type,
            cell_x: 1,
            cell_y: 3,
        },
        UnitOrder::Build {
            structure_type: sim_types::UnitTypeId(0),
            cell_x: 1,
            cell_y: 2,
        },
        UnitOrder::CastAbility {
            ability_index: 0,
            target_pos: None,
            target_entity: None,
        },
        UnitOrder::CastAbility {
            ability_index: 1,
            target_pos: None,
            target_entity: None,
        },
        UnitOrder::CastAbility {
            ability_index: 0,
            target_pos: Some(SimVec2::ZERO),
            target_entity: None,
        },
        UnitOrder::CastAbility {
            ability_index: 0,
            target_pos: None,
            target_entity: Some(EntityId(0)),
        },
    ];
    checksums.clear();
    for order in orders {
        world
            .entities
            .get_mut(&EntityId(1))
            .expect("fixture entity exists")
            .order_queue = [order].into();
        assert!(checksums.insert(world.compute_checksum()));
    }
    checksums.clear();
    let mut projectile = projectile();
    for behavior in [
        ProjectileTargetLossBehavior::Fizzle,
        ProjectileTargetLossBehavior::ImpactLastKnownPosition,
        ProjectileTargetLossBehavior::RetargetNearest {
            search_radius: SimScalar::ZERO,
        },
        ProjectileTargetLossBehavior::RetargetNearest {
            search_radius: SimScalar::ONE,
        },
    ] {
        projectile.weapon_spec.target_loss_behavior = behavior;
        world.projectiles = vec![projectile.clone()];
        assert!(checksums.insert(world.compute_checksum()));
    }
}

#[test]
fn player_world_map_and_rng_state_are_observable() {
    let mutations: &[(&str, fn(&mut SimWorld))] = &[
        ("tick", |w| w.current_tick += 1),
        ("seed metadata", |w| w.rng_seed += 1),
        ("RNG key", |w| w.rng = ChaCha8Rng::seed_from_u64(999)),
        ("RNG stream", |w| w.rng.set_stream(1)),
        ("RNG position", |w| {
            w.rng.next_u32();
        }),
        ("entity generator", |w| w.next_entity_id += 1),
        ("projectile generator", |w| w.next_projectile_id += 1),
        // Plan `2026-12-07-transport-unload-cadence` Amendment 1, P-A21.
        ("boarding generator", |w| w.next_boarding_seq += 1),
        ("vision pathfinding", |w| w.vision_aware_pathfinding = false),
        ("minerals", |w| w.player_resources[P0].minerals += 1),
        ("gas", |w| w.player_resources[P0].gas += 1),
        ("supply used", |w| {
            let bank = &mut w.player_resources[P0];
            bank.supply_used = bank
                .supply_used
                .checked_add(Supply::ONE)
                .unwrap_or(Supply::ZERO);
        }),
        ("supply max", |w| {
            let bank = &mut w.player_resources[P0];
            bank.supply_max = bank
                .supply_max
                .checked_add(Supply::ONE)
                .unwrap_or(Supply::ZERO);
        }),
        ("uncapped supply", |w| {
            let bank = &mut w.player_resources[P0];
            bank.supply_provided_total = bank
                .supply_provided_total
                .checked_add(Supply::ONE)
                .unwrap_or(Supply::ZERO);
        }),
        ("weapon level", |w| {
            w.player_upgrades[P0]
                .weapon_levels
                .insert(WeaponClassId(3), 1);
        }),
        ("armor level", |w| {
            w.player_upgrades[P0]
                .armor_levels
                .insert(ArmorClassId(2), 1);
        }),
        ("shield level", |w| w.player_upgrades[P0].shield_level = 1),
        ("completed research", |w| {
            w.player_upgrades[P0]
                .completed_upgrade_slugs
                .insert("fixture-upgrade".to_owned());
        }),
        ("stat modifier", |w| {
            w.player_upgrades[P0]
                .unit_stat_modifiers
                .insert("fixture-unit".to_owned(), UnitStatDeltas::default());
        }),
        ("ability unlock", |w| {
            w.player_upgrades[P0].unlocked_abilities.insert(
                "fixture-unit".to_owned(),
                BTreeSet::from(["fixture-ability".to_owned()]),
            );
        }),
        ("cliff", |w| {
            w.map.cells_mut()[0].cliff_level = CliffLevel(1);
        }),
        ("ramp", |w| w.map.cells_mut()[0].ramp = Some(RampDir::North)),
        ("terrain", |w| {
            w.map.cells_mut()[0].terrain_kind = TerrainKind::Abyss;
        }),
        ("flags", |w| {
            w.map.cells_mut()[0].flags.insert(CellFlags::LOS_BLOCKER);
        }),
        ("occupancy", |w| {
            w.map.cells_mut()[0].occupying_structure = Some(EntityId(1));
        }),
        ("structure", |w| {
            w.map
                .place_structure(
                    EntityId(77),
                    (10, 10),
                    sim_map::StructureFootprint::square(1, 1),
                )
                .expect("clear fixture footprint");
        }),
        ("resource amount", |w| {
            w.map.resources_mut()[0].remaining -= 1;
        }),
        ("resource type", |w| {
            w.map.resources_mut()[0].kind = ResourceKind::Gas;
        }),
        ("resource position", |w| {
            w.map.resources_mut()[0].pos.x += SimScalar::ONE;
        }),
        ("resource cell", |w| w.map.resources_mut()[0].cell.0 += 1),
        ("resource release tick", |w| {
            w.resource_lines
                .set_release_tick(sim_types::ResourceNodeId(0), 1);
        }),
        ("watchtower ID", |w| {
            w.map.watchtowers_mut()[0].id = EntityId(101);
        }),
        ("watchtower position", |w| {
            w.map.watchtowers_mut()[0].pos.x += SimScalar::ONE;
        }),
        ("watchtower capture radius", |w| {
            w.map.watchtowers_mut()[0].capture_radius += SimScalar::ONE;
        }),
        ("watchtower reveal radius", |w| {
            w.map.watchtowers_mut()[0].reveal_radius += SimScalar::ONE;
        }),
        ("watchtower ownership", |w| {
            w.map.watchtowers_mut()[0].controlling_player = Some(PlayerId(0));
        }),
        ("fog history", |w| {
            w.vision_maps[P0] = PlayerVisionMap::new(16, 16);
        }),
        ("known obstacle", |w| w.known_blocked_cells[P0][0] = true),
        ("known obstacle length", |w| {
            w.known_blocked_cells[P0].pop();
        }),
        // Schema 93 (plan `2026-12-15-swarm-playable` Amendment 1).
        ("known unbuildable cell", |w| {
            w.known_unbuildable_cells[P0][0] = true;
        }),
        ("known unbuildable length", |w| {
            w.known_unbuildable_cells[P0].pop();
        }),
        ("navigation revision", |w| {
            w.pathfinder.recompute_clearance(&w.map);
        }),
    ];
    let baseline = world().compute_checksum();
    for (name, mutate) in mutations {
        let mut changed = world();
        mutate(&mut changed);
        assert_ne!(
            baseline,
            changed.compute_checksum(),
            "checksum omitted {name}"
        );
    }
}

/// P-15 (plan `2026-12-15-swarm-playable` §6, D-8): schema 93 (kept by 94) encodes a placed structure's open
/// footprint itself: two worlds whose cells are equal and whose structure differs only in
/// `ground_open` have different checksums.
#[test]
fn an_open_footprint_changes_the_world_checksum() {
    const { assert!(sim_core::checksum::CHECKSUM_SCHEMA_VERSION >= 93) };
    let placed = || {
        let mut world = world();
        world
            .map
            .place_structure(
                EntityId(77),
                (10, 10),
                sim_map::StructureFootprint::square(1, 1),
            )
            .expect("clear fixture footprint");
        world
    };
    let (closed, mut opened) = (placed(), placed());
    assert_eq!(closed.compute_checksum(), opened.compute_checksum());
    assert!(opened
        .map
        .open_structure_footprint(EntityId(77))
        .expect("placed above"));
    assert_ne!(closed.compute_checksum(), opened.compute_checksum());
    // The cell's restored walkability alone is hashed with the cells; put it back, so only the
    // structure's flag differs.
    let index = 10 * 16 + 10;
    let flags = closed.map.cells()[index].flags;
    opened.map.cells_mut()[index].flags = flags;
    assert_eq!(opened.map.cells(), closed.map.cells());
    assert_ne!(
        closed.compute_checksum(),
        opened.compute_checksum(),
        "checksum omitted PlacedStructure::ground_open"
    );
}

#[test]
fn stat_buff_and_pending_ability_payloads_are_sensitive() {
    let mut world = world();
    assert_mutations(
        &UnitStatDeltas::default(),
        mutations! { UnitStatDeltas;
            max_hp_delta => SimScalar::ONE, move_speed_delta => SimScalar::ONE,
            sight_delta => SimScalar::ONE, weapon_range_delta => SimScalar::ONE,
            armor_delta => SimScalar::ONE, attack_cooldown_delta => -1, bonus_damage_delta => SimScalar::ONE,
        },
        |delta| {
            world.player_upgrades[P0]
                .unit_stat_modifiers
                .insert("fixture-unit".to_owned(), *delta);
            world.compute_checksum()
        },
    );
    let buff = ActiveBuff {
        buff_id: 0,
        remaining_ticks: 0,
        speed_multiplier: SimScalar::ONE,
        attack_rate_multiplier: SimScalar::ONE,
    };
    assert_mutations(
        &buff,
        mutations! { ActiveBuff;
            buff_id => 1, remaining_ticks => 1, speed_multiplier => SimScalar::ZERO, attack_rate_multiplier => SimScalar::ZERO,
        },
        |buff| {
            world
                .entities
                .get_mut(&EntityId(1))
                .expect("fixture entity exists")
                .active_buffs = vec![buff.clone()];
            world.compute_checksum()
        },
    );
    let mut checksums = BTreeSet::new();
    for pending in [
        None,
        Some((0, None, None)),
        Some((1, None, None)),
        Some((0, Some(SimVec2::ZERO), None)),
        Some((0, None, Some(EntityId(0)))),
    ] {
        world
            .entities
            .get_mut(&EntityId(1))
            .expect("fixture entity exists")
            .pending_ability = pending;
        assert!(checksums.insert(world.compute_checksum()));
    }
}

#[test]
fn fog_counters_and_stale_clearance_are_detected() {
    let mut world = world();
    let source = VisionSource {
        pos: point(3, 3),
        mover_type: MoverType::Ground,
        sight_radius: SimScalar::ONE,
        detection_radius: SimScalar::ZERO,
    };
    world.vision_maps[P0].apply_vision_source(&world.map, &source);
    let once = world.compute_checksum();
    world.vision_maps[P0].apply_vision_source(&world.map, &source);
    assert_ne!(
        once,
        world.compute_checksum(),
        "visible counters must be included independently of visibility state"
    );
    let mut detector_vision = PlayerVisionMap::new(16, 16);
    detector_vision.set_all_fogged();
    detector_vision.apply_vision_source(
        &world.map,
        &VisionSource {
            detection_radius: SimScalar::ONE,
            ..source
        },
    );
    world.vision_maps[P0].begin_tick_update();
    world.vision_maps[P0].apply_vision_source(&world.map, &source);
    let without_detection = world.compute_checksum();
    assert_eq!(world.vision_maps[P0].states(), detector_vision.states());
    assert_eq!(
        world.vision_maps[P0].visible_counter(),
        detector_vision.visible_counter()
    );
    world.vision_maps[P0] = detector_vision;
    assert_ne!(
        without_detection,
        world.compute_checksum(),
        "detector counters must be included independently of visibility counters"
    );

    let mut other = self::world();
    let baseline = other.compute_checksum();
    let mut changed_map = other.map.clone();
    changed_map.cells_mut()[0]
        .flags
        .remove(CellFlags::GROUND_PATHABLE);
    other.pathfinder = sim_map::Pathfinder::new(&changed_map);
    assert_ne!(
        baseline,
        other.compute_checksum(),
        "clearance differs even though world terrain and navigation version are unchanged"
    );
}

#[test]
fn hashing_is_pure_and_ordering_contracts_are_respected() {
    let mut world = world();
    let baseline = world.compute_checksum();
    let mut expected_rng = world.rng.clone();
    for _ in 0..5 {
        assert_eq!(baseline, world.compute_checksum());
    }
    assert_eq!(
        expected_rng.next_u64(),
        world.rng.next_u64(),
        "hashing must not advance RNG"
    );
    let baseline = world.compute_checksum();
    world.last_checksum ^= u64::MAX;
    world.spatial_hash.clear();
    world
        .pending_events
        .push(sim_types::CombatEventVisual::HitscanTracer {
            from: [0.0; 3],
            to: [1.0; 3],
            owner: PlayerId(0),
            source: sim_types::EffectSource::default(),
            ends: None,
        });
    assert_eq!(
        baseline,
        world.compute_checksum(),
        "derived output and scratch storage are excluded"
    );

    let entity = world.entities[&EntityId(1)].clone();
    let mut second = entity.clone();
    second.id = EntityId(2);
    world.entities.insert(second.id, second.clone());
    let baseline = world.compute_checksum();
    world.entities.clear();
    world.entities.insert(second.id, second);
    world.entities.insert(entity.id, entity);
    assert_eq!(
        baseline,
        world.compute_checksum(),
        "map insertion order is irrelevant"
    );
    world
        .entities
        .get_mut(&EntityId(1))
        .expect("fixture entity exists")
        .order_queue = [UnitOrder::Stop, UnitOrder::HoldPosition].into();
    let forward = world.compute_checksum();
    world
        .entities
        .get_mut(&EntityId(1))
        .expect("fixture entity exists")
        .order_queue = [UnitOrder::HoldPosition, UnitOrder::Stop].into();
    assert_ne!(
        forward,
        world.compute_checksum(),
        "queue order affects future behavior"
    );
}

#[test]
fn capability_selected_replay_matches_full_state_for_2000_ticks() {
    let mut a = world();
    let mut b = world();
    let unit_type = a.entities[&EntityId(1)].unit_type_id;
    for world in [&mut a, &mut b] {
        world
            .spawn_unit(unit_type, PlayerId(1), point(12, 12))
            .expect("selected archetype exists");
    }
    let mut observed_movement = false;
    for tick in 1..=2000 {
        let mut commands = Vec::new();
        if tick == 1 {
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![EntityId(1)],
                order: UnitOrder::Move {
                    target: point(5, 5),
                },
                queue: false,
            });
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![EntityId(1)],
                order: UnitOrder::AttackMove {
                    target: point(12, 12),
                },
                queue: true,
            });
        }
        let bundle = TickBundle {
            tick: Tick(tick),
            commands,
            state_checksum: None,
        };
        let left = a.step(&bundle);
        let right = b.step(&bundle);
        assert_eq!(
            left.checksum, right.checksum,
            "replay digest at tick {tick}"
        );
        assert_eq!(a.entities, b.entities, "full entity state at tick {tick}");
        assert_eq!(
            a.projectiles, b.projectiles,
            "full projectile state at tick {tick}"
        );
        assert_eq!(a.effects(), b.effects(), "effect state at tick {tick}");
        assert_eq!(a.player_resources, b.player_resources);
        assert_eq!(a.player_upgrades, b.player_upgrades);
        observed_movement |= a
            .entities
            .get(&EntityId(1))
            .is_some_and(|entity| entity.position != point(3, 3));
    }
    assert!(
        observed_movement,
        "replay must exercise queued movement and attack commands"
    );
}

/// Plan `2026-11-18-contour-footprints` D-13: a placed structure's footprint shape is
/// authoritative map state. Two worlds whose only difference is the shape of one structure,
/// placed on the same cells, have different checksums; the same shape gives the same checksum.
#[test]
fn a_placed_structures_shape_is_hashed() {
    let place = |shape: sim_types::FootprintShape| {
        let mut world = world();
        world
            .map
            .place_structure(
                EntityId(77),
                (6, 6),
                sim_map::StructureFootprint {
                    width: 2,
                    height: 2,
                    shape,
                },
            )
            .expect("clear fixture footprint");
        world.compute_checksum()
    };
    let square = sim_types::FootprintShape::full(2, 2);
    let contour = sim_types::FootprintShape::Box {
        half_width_q: 4,
        half_height_q: 4,
        chamfer_q: 2,
    };
    assert_eq!(place(square), place(square));
    assert_ne!(place(square), place(contour));
}

/// Plan `2026-11-20-resource-footprints` D-11 (schema 32): a node's placed footprint and its
/// cells' resource occupant are hashed. Removing the fixture's field changes the checksum;
/// placing it again restores it.
#[test]
fn a_nodes_footprint_is_hashed() {
    let mut world = world();
    let standing = world.compute_checksum();
    assert!(
        world.map.resources()[0].placed.is_some(),
        "the world placed its field"
    );
    world
        .map
        .remove_resource_footprint(sim_types::ResourceNodeId(0))
        .expect("the field stands");
    let removed = world.compute_checksum();
    assert_ne!(removed, standing);
    let table = world
        .catalog
        .placement_rules()
        .resource_footprints()
        .clone();
    world
        .map
        .place_one_resource_footprint(sim_types::ResourceNodeId(0), &table)
        .expect("the field fits again");
    assert_eq!(world.compute_checksum(), standing);
}

/// Plan `2026-11-24-weapon-validation` Amendment 2 (B-195): each field of a unit's last seen
/// point of its attack order's target is hashed, each mutated alone.
#[test]
fn a_units_last_seen_point_changes_the_world_checksum() {
    let mut world = world();
    let mut original = world.entities[&EntityId(1)].clone();
    original.movement.last_seen = Some(sim_core::LastSeen {
        target: EntityId(2),
        point: point(5, 6),
        lost: false,
    });
    let unset = {
        let mut entity = original.clone();
        entity.movement.last_seen = None;
        world.entities.insert(EntityId(1), entity);
        world.compute_checksum()
    };
    world.entities.insert(EntityId(1), original.clone());
    assert_ne!(
        unset,
        world.compute_checksum(),
        "checksum omitted last_seen"
    );
    let fields: &[(&str, fn(&mut sim_core::LastSeen))] = &[
        ("target", |seen| seen.target = EntityId(3)),
        ("point", |seen| seen.point = point(6, 5)),
        ("lost", |seen| seen.lost = true),
    ];
    for (name, mutate) in fields {
        let mut entity = original.clone();
        if let Some(seen) = entity.movement.last_seen.as_mut() {
            mutate(seen);
        }
        assert!(entity != original, "mutation must change {name}");
        world.entities.insert(EntityId(1), entity);
        let changed = world.compute_checksum();
        world.entities.insert(EntityId(1), original.clone());
        assert_ne!(changed, world.compute_checksum(), "checksum omitted {name}");
    }
}

/// Plan `2026-12-03-movement-work-on-solver` I-A6: a unit's strafe exit is hashed in the world
/// checksum; unset and moved, each alone.
#[test]
fn a_strafe_exit_changes_the_world_checksum() {
    let mut world = world();
    let mut original = world.entities[&EntityId(1)].clone();
    original.movement.strafe_exit = Some(point(5, 6));
    let mutations: &[(&str, fn(&mut Entity))] = &[
        ("strafe_exit unset", |entity| {
            entity.movement.strafe_exit = None;
        }),
        ("strafe_exit moved", |entity| {
            entity.movement.strafe_exit = Some(point(6, 5));
        }),
    ];
    world.entities.insert(EntityId(1), original.clone());
    let base = world.compute_checksum();
    for (name, mutate) in mutations {
        let mut entity = original.clone();
        mutate(&mut entity);
        assert!(entity != original, "mutation must change {name}");
        world.entities.insert(EntityId(1), entity);
        assert_ne!(base, world.compute_checksum(), "checksum omitted {name}");
        world.entities.insert(EntityId(1), original.clone());
    }
}

/// Plan `2026-11-26-follow-order` P-1: a follow's target and kind, and the follower's rest point,
/// are hashed; each is mutated alone.
#[test]
fn a_follow_and_its_rest_change_the_world_checksum() {
    use sim_types::FollowKind;
    let mut world = world();
    let mut original = world.entities[&EntityId(1)].clone();
    original.order_queue.clear();
    original.order_queue.push_back(UnitOrder::Follow {
        target: EntityId(2),
        kind: FollowKind::Move,
    });
    original.movement.follow_rest = Some(point(5, 6));
    let mutations: &[(&str, fn(&mut Entity))] = &[
        ("target", |entity| {
            entity.order_queue[0] = UnitOrder::Follow {
                target: EntityId(3),
                kind: FollowKind::Move,
            };
        }),
        ("kind", |entity| {
            entity.order_queue[0] = UnitOrder::Follow {
                target: EntityId(2),
                kind: FollowKind::AcquireMove,
            };
        }),
        ("a move in its place", |entity| {
            entity.order_queue[0] = UnitOrder::Move {
                target: point(2, 0),
            };
        }),
        ("follow_rest unset", |entity| {
            entity.movement.follow_rest = None;
        }),
        ("follow_rest moved", |entity| {
            entity.movement.follow_rest = Some(point(6, 5));
        }),
    ];
    world.entities.insert(EntityId(1), original.clone());
    let base = world.compute_checksum();
    for (name, mutate) in mutations {
        let mut entity = original.clone();
        mutate(&mut entity);
        assert!(entity != original, "mutation must change {name}");
        world.entities.insert(EntityId(1), entity);
        assert_ne!(base, world.compute_checksum(), "checksum omitted {name}");
        world.entities.insert(EntityId(1), original.clone());
    }
}

/// Plan `2026-11-28-unified-crowd-horizon` §3, WP9 (schema 70, numbered by Amendment 7 `WP13`):
/// a unit's polar-horizon lateral preference `side_pref` is hashed in the world checksum;
/// positive and negative, each alone.
#[test]
fn a_side_pref_changes_the_world_checksum() {
    let mut world = world();
    let original = world.entities[&EntityId(1)].clone();
    let base = world.compute_checksum();
    let mut left = original.clone();
    left.movement.side_pref = 512;
    world.entities.insert(EntityId(1), left);
    let left_hash = world.compute_checksum();
    assert_ne!(base, left_hash, "checksum omitted positive side_pref");

    let mut right = original.clone();
    right.movement.side_pref = -512;
    world.entities.insert(EntityId(1), right);
    let right_hash = world.compute_checksum();
    assert_ne!(base, right_hash, "checksum omitted negative side_pref");
    assert_ne!(
        left_hash, right_hash,
        "checksum conflated opposite side_pref signs"
    );
}

/// Plan `2026-11-28-unified-crowd-horizon` Amendment 7, `WP14` (`D-H7e`, schema 70): the enemy a
/// horizon chase spilled from, `MovementMemory::left_target`, is hashed in the world checksum,
/// and two different enemies hash differently.
#[test]
fn a_left_target_changes_the_world_checksum() {
    let mut world = world();
    let original = world.entities[&EntityId(1)].clone();
    let base = world.compute_checksum();
    let mut first = original.clone();
    first.movement.left_target = Some(EntityId(2));
    world.entities.insert(EntityId(1), first);
    let first_hash = world.compute_checksum();
    assert_ne!(base, first_hash, "checksum omitted left_target");
    let mut second = original;
    second.movement.left_target = Some(EntityId(3));
    world.entities.insert(EntityId(1), second);
    assert_ne!(
        first_hash,
        world.compute_checksum(),
        "checksum conflated left_target ids"
    );
}

/// P-6 of plan `2026-12-16-per-faction-creep` (D-3, §6): whose creep a cell is never reaches the
/// checksum. Two worlds whose creep-spreading town hall's row differs only in its faction, which
/// no hashed state reads from the row, spread the same creep attributed to different factions;
/// their checksums are equal on every tick while their attributions differ.
#[test]
fn attribution_is_not_hashed() {
    let make = |faction_shift: u8| {
        let map = GameMap::from_cells(
            48,
            48,
            vec![MapCell::default_ground(CliffLevel(0)); 48 * 48],
            Vec::new(),
            Vec::new(),
        )
        .expect("fixture dimensions match its cells");
        let mut world = sim_fixtures::world(map, 99);
        let hall = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.capabilities.creep_source.is_some()
                    && matches!(archetype.shape, sim_types::ShapeKind::BuildingDome { .. })
            })
            .expect("a shipped structure spreads creep")
            .unit_type_id;
        let row = world.catalog.get_mut(hall).expect("the hall's row");
        row.faction = sim_types::FactionId(row.faction.0.wrapping_add(faction_shift));
        world
            .spawn_structure(hall, PlayerId(0), 20, 20)
            .expect("the hall fits");
        world
    };
    let (mut a, mut b) = (make(0), make(7));
    for tick in 0..40_u32 {
        assert_eq!(a.compute_checksum(), b.compute_checksum(), "tick {tick}");
        assert_ne!(
            a.creep().attribution().factions(),
            b.creep().attribution().factions(),
            "premise: the attributions differ"
        );
        for world in [&mut a, &mut b] {
            world.step(&TickBundle {
                tick: Tick(world.current_tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
    }
}
