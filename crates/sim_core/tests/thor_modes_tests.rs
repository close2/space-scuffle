//! The Thor analogue's stances and Smart Servos, end to end (plan
//! `2026-12-09-permanent-cloak-and-thor-modes` WP3, P-10 to P-13).
//!
//! # Responsibility
//! Proves on the shipped catalog that the Thor analogue behaves as rules 3 to 7 of the plan state:
//! - P-10: by default it fires Explosive Payload at air: range 10 (not its scan 10.5), four
//!   missiles landing 0, 2, 6 and 8 ticks apart, each 6 +6 Light (+1 +1 per vehicle weapons
//!   level) to its target and the same to every other enemy air unit within 0.5 of the target,
//!   never to an ally or a ground unit beneath.
//! - P-11: `SwitchMode` Enter puts it in `high_impact` after 45 ticks plus a draw of at most
//!   4.4643, anchored meanwhile; there it fires High Impact Payload (25 +10 Massive, range 11) and
//!   acquires at 11; Leave returns in the same time; the ground weapon is the same in both.
//! - P-12: with Smart Servos completed for its owner both switches take exactly 18 ticks, while
//!   another player's Thor analogue keeps 45 and up. The random extra is still drawn over the
//!   authored range and scaled to the researched 0, so the generator's stream is the one the
//!   world has without the research (plan `2026-11-05-sc2-deviation-fixes` Amendment 31, P-3);
//!   the movement order rotation leaves the world's checksum unchanged.
//! - P-13: Explosive Payload kills a packed group of Light air units in fewer volleys than its
//!   single-target damage alone would; High Impact Payload kills a Massive air unit sooner.
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `SimWorld::switch_mode` and
//! `SimWorld::research_upgrade`. Targets are scratch archetypes cloned from shipped air rows
//! (found by attribute, never by name) with no weapon, no armour, no speed and life enough to
//! count hits. The Thor analogue is named by slug, as tests may (charter §3.3 binds production
//! code).
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - Distances are world units; range is measured between edges; an update is one tick.

#![allow(clippy::expect_used)]

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttributeFlags, EntityId, ModeDirection, MoverType, PlayerId, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The shipped Thor analogue.
const THOR: &str = "colossus_mech";
/// Its anti-air stance.
const HIGH_IMPACT: &str = "high_impact";
/// The research that shortens its switches.
const SMART_SERVOS: &str = "smart_servos";
/// The vehicle weapons research of level 1.
const VEHICLE_WEAPONS_1: &str = "vehicle_weapons_1";
/// Life of every scratch target: far more than any test deals.
const LIFE: f32 = 5000.0;
/// The Thor analogue's collision radius.
const THOR_RADIUS: f32 = 1.0;
/// The scratch targets' radius (P-13's 0.375).
const TARGET_RADIUS: f32 = 0.375;
/// The Thor analogue's position: x 12.5, y 32.5.
const THOR_X: f32 = 12.5;
const ROW_Y: f32 = 32.5;

/// A flat 64 × 64 world of the shipped catalog, seeded `seed`.
fn world(seed: u64) -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    sim_fixtures::world(map, seed)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Registers a scratch target cloned from the first shipped row on `mover`'s plane whose
/// attributes contain `attribute`: no weapon, no armour, no shields, no speed, radius 0.375,
/// life [`LIFE`]. Returns its type.
fn scratch_target(
    world: &mut SimWorld,
    slug: &str,
    mover: MoverType,
    attribute: AttributeFlags,
) -> UnitTypeId {
    let mut arch: UnitArchetype = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == mover
                && arch.attributes.contains(attribute)
                && arch.max_hp > SimScalar::ZERO
        })
        .cloned()
        .expect("invariant: the shipped catalog has such a unit");
    let next = world
        .catalog
        .archetypes()
        .map(|arch| arch.unit_type_id.0)
        .max()
        .unwrap_or(0)
        + 1;
    arch.unit_type_id = UnitTypeId(next);
    slug.clone_into(&mut arch.slug);
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    arch.abilities.clear();
    arch.modes.clear();
    arch.capabilities.modes.clear();
    arch.max_hp = SimScalar::from_num(LIFE);
    arch.max_shields = SimScalar::ZERO;
    arch.life_armor = SimScalar::ZERO;
    arch.hp_regen_per_tick = SimScalar::ZERO;
    arch.default_locomotion.max_speed = SimScalar::ZERO;
    arch.collision_radius = SimScalar::from_num(TARGET_RADIUS);
    arch.separation_radius = SimScalar::from_num(TARGET_RADIUS);
    arch.default_locomotion.terrain_radius = SimScalar::from_num(TARGET_RADIUS);
    world.catalog.register(arch);
    UnitTypeId(next)
}

/// A Light air scratch target type.
fn light_flyer(world: &mut SimWorld) -> UnitTypeId {
    scratch_target(
        world,
        "scratch_light_flyer",
        MoverType::Air,
        AttributeFlags::LIGHT,
    )
}

/// A Massive air scratch target type.
fn massive_flyer(world: &mut SimWorld) -> UnitTypeId {
    scratch_target(
        world,
        "scratch_massive_flyer",
        MoverType::Air,
        AttributeFlags::MASSIVE,
    )
}

/// A ground scratch target type.
fn ground_target(world: &mut SimWorld) -> UnitTypeId {
    scratch_target(
        world,
        "scratch_ground",
        MoverType::Ground,
        AttributeFlags::LIGHT,
    )
}

fn spawn(world: &mut SimWorld, kind: UnitTypeId, owner: PlayerId, x: f32, y: f32) -> EntityId {
    world
        .spawn_unit(kind, owner, at(x, y))
        .expect("invariant: a free spot")
}

/// Spawns the Thor analogue for `owner` at `(x, y)`, holding position.
fn thor(world: &mut SimWorld, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(THOR).expect("the Thor analogue");
    let id = spawn(world, kind, owner, x, y);
    world
        .entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// The x of a scratch target whose edge lies `gap` from the Thor analogue's edge on its row.
fn x_at_edge_gap(gap: f32) -> f32 {
    THOR_X + THOR_RADIUS + gap + TARGET_RADIUS
}

/// Steps one tick; panics on a diagnostic.
fn step(world: &mut SimWorld) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// Life `id` has lost.
fn damage(world: &SimWorld, id: EntityId) -> f32 {
    world
        .entities
        .get(&id)
        .map_or(LIFE, |unit| LIFE - unit.hp.to_f32())
}

/// Steps `ticks` ticks and returns `id`'s damage taken after each.
fn damage_trace(world: &mut SimWorld, id: EntityId, ticks: u32) -> Vec<f32> {
    (0..ticks)
        .map(|_| {
            step(world);
            damage(world, id)
        })
        .collect()
}

/// Gives `thor` an attack order on `target`.
fn attack(world: &mut SimWorld, thor: EntityId, target: EntityId) {
    world
        .entities
        .get_mut(&thor)
        .expect("the Thor analogue")
        .issue_order(UnitOrder::attack(target), false)
        .expect("attack admitted");
}

/// The index of the Thor analogue's `high_impact` switch on its archetype.
fn switch_index(world: &SimWorld, id: EntityId) -> u8 {
    let arch = world
        .catalog
        .get(world.entities[&id].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| {
            matches!(&ability.effect, sim_types::AbilityEffectSpec::SwitchMode { mode_name }
                if mode_name == HIGH_IMPACT)
        })
        .expect("the Thor analogue switches to high_impact");
    u8::try_from(index).expect("invariant: at most four abilities")
}

/// Switches `id` in `direction` now and steps until its stance changes, checking that it stays
/// where it is meanwhile; returns the number of steps the switch took.
fn settle(world: &mut SimWorld, id: EntityId, direction: ModeDirection) -> u32 {
    let before = world.entities[&id].active_mode.clone();
    let position = world.entities[&id].position;
    let index = switch_index(world, id);
    assert!(
        world.switch_mode(id, index, direction, None),
        "{direction:?} admitted"
    );
    (1..=80)
        .find(|_| {
            step(world);
            assert_eq!(
                world.entities[&id].position, position,
                "anchored while switching"
            );
            world.entities[&id].active_mode != before
        })
        .expect("the stance changes within 80 ticks")
}

/// The ticks after `start` at which `trace` grows.
fn landings(trace: &[f32], start: usize, end: usize) -> Vec<usize> {
    (start..end)
        .filter(|&i| trace[i] > if i == 0 { 0.0 } else { trace[i - 1] } + 1e-3)
        .map(|i| i - start)
        .collect()
}

/// The first index at which `trace` is above 0.
fn first_hit(trace: &[f32]) -> usize {
    trace
        .iter()
        .position(|&damage| damage > 0.0)
        .expect("the Thor analogue hit")
}

/// P-10: the default stance fires at an air target 9.9 from its edge, not at one 10.25 away
/// (within its scan 10.5 but beyond its range 10), and never walks under Hold Position.
#[test]
fn p10_explosive_payload_reaches_10_not_its_scan_range() {
    for (gap, fires) in [(9.9, true), (10.25, false)] {
        let mut world = world(3);
        let flyer = light_flyer(&mut world);
        let unit = thor(&mut world, BLUE, THOR_X, ROW_Y);
        let target = spawn(&mut world, flyer, RED, x_at_edge_gap(gap), ROW_Y);
        let start = world.entities[&unit].position;
        let trace = damage_trace(&mut world, target, 120);
        assert_eq!(
            trace.last().copied().unwrap_or(0.0) > 0.0,
            fires,
            "edge gap {gap}: {trace:?}"
        );
        assert_eq!(world.entities[&unit].position, start, "held");
    }
}

/// P-10: a lone Light air target takes exactly four strikes of 6 +6 Light per volley, landing
/// 0, 2, 6 and 8 ticks apart; one vehicle weapons level makes each 7 +7.
#[test]
fn p10_a_lone_target_takes_four_missiles_per_volley() {
    for (research, strike) in [(false, 12.0), (true, 14.0)] {
        let mut world = world(5);
        if research {
            world
                .research_upgrade(BLUE, VEHICLE_WEAPONS_1)
                .expect("the research completes");
        }
        let flyer = light_flyer(&mut world);
        let unit = thor(&mut world, BLUE, THOR_X, ROW_Y);
        let target = spawn(&mut world, flyer, RED, x_at_edge_gap(6.0), ROW_Y);
        attack(&mut world, unit, target);
        let trace = damage_trace(&mut world, target, 120);
        let first = first_hit(&trace);
        assert_eq!(
            landings(&trace, first, first + 20),
            vec![0, 2, 6, 8],
            "research {research}: {trace:?}"
        );
        let volley = trace[first + 20];
        assert!(
            (volley - 4.0 * strike).abs() < 1e-3,
            "research {research}: four strikes of {strike}, got {volley}"
        );
    }
}

/// P-10: each missile strikes every other enemy air unit within 0.5 of its target with the same
/// damage, but no ally in the area, no ground enemy beneath it and no enemy air unit beyond it.
#[test]
fn p10_each_missile_splashes_air_enemies_within_half_a_unit() {
    let mut world = world(7);
    let flyer = light_flyer(&mut world);
    let ground = ground_target(&mut world);
    let unit = thor(&mut world, BLUE, THOR_X, ROW_Y);
    let x = x_at_edge_gap(6.0);
    let target = spawn(&mut world, flyer, RED, x, ROW_Y);
    // Edge 0.375 from the target's centre with radius 0.375: centres 0.75 apart.
    let near = spawn(&mut world, flyer, RED, x, ROW_Y + 0.75);
    let ally = spawn(&mut world, flyer, BLUE, x, ROW_Y - 0.75);
    let beneath = spawn(&mut world, ground, RED, x, ROW_Y);
    let beyond = spawn(&mut world, flyer, RED, x + 1.5, ROW_Y);
    attack(&mut world, unit, target);
    let trace = damage_trace(&mut world, target, 120);
    let on_target = trace.last().copied().unwrap_or(0.0);
    assert!(on_target > 0.0, "premise: the target was struck: {trace:?}");
    let near_damage = damage(&world, near);
    assert!(
        (near_damage - on_target).abs() < 1e-3,
        "the near enemy takes what the target takes: {near_damage} against {on_target}"
    );
    for (what, id) in [("ally", ally), ("ground", beneath), ("beyond", beyond)] {
        assert!(
            damage(&world, id).abs() < 1e-3,
            "{what} untouched: {}",
            damage(&world, id)
        );
    }
}

/// P-11: Enter takes 45 ticks plus a draw of 0 to 4.4643 rounded half up (45 to 49), anchored;
/// Leave the same. In the stance the unit fires High Impact Payload (one strike of 25 +10
/// Massive) at a Massive air target 10.75 from its edge, which the default stance neither
/// reaches nor scans; its ground weapon is the default stance's.
#[test]
fn p11_high_impact_switch_times_weapon_and_scan() {
    let mut seen = Vec::new();
    for seed in 0..24 {
        let mut world = world(seed);
        let massive = massive_flyer(&mut world);
        let unit = thor(&mut world, BLUE, THOR_X, ROW_Y);
        let target = spawn(&mut world, massive, RED, x_at_edge_gap(10.75), ROW_Y);
        // The target lies beyond the Thor analogue's sight of 11: an unarmed ally spots it.
        let spotter = light_flyer(&mut world);
        spawn(&mut world, spotter, BLUE, x_at_edge_gap(10.75), ROW_Y + 3.0);
        let idle = damage_trace(&mut world, target, 60);
        assert!(
            idle.iter().all(|&damage| damage == 0.0),
            "the default stance neither reaches nor scans 10.75"
        );
        let enter = settle(&mut world, unit, ModeDirection::Enter);
        assert!((45..=49).contains(&enter), "seed {seed}: enter {enter}");
        assert_eq!(
            world.entities[&unit].active_mode.as_deref(),
            Some(HIGH_IMPACT)
        );
        // Held: the stance acquires the target itself, at 11.
        let trace = damage_trace(&mut world, target, 60);
        let first = first_hit(&trace);
        assert!(
            (trace[first] - 35.0).abs() < 1e-3,
            "seed {seed}: one strike of 25 +10 Massive: {trace:?}"
        );
        let leave = settle(&mut world, unit, ModeDirection::Leave);
        assert!((45..=49).contains(&leave), "seed {seed}: leave {leave}");
        assert_eq!(world.entities[&unit].active_mode, None);
        seen.push(enter);
        seen.push(leave);
    }
    assert!(
        seen.contains(&45) && seen.iter().any(|&ticks| ticks > 45),
        "the random extra varies: {seen:?}"
    );
    let world = world(1);
    let arch = world
        .catalog
        .get(world.catalog.id_by_slug(THOR).expect("the Thor analogue"))
        .expect("registered");
    let mode = arch.get_mode(HIGH_IMPACT).expect("the stance");
    assert!(
        mode.ground_weapon_override.is_none(),
        "the ground weapon is the default stance's"
    );
    assert_eq!(mode.scan_range_override, Some(SimScalar::from_num(11)));
    assert_eq!(arch.scan_range, SimScalar::from_num(10.5));
}

/// A world of P-12: a blue and a red Thor analogue, blue's Smart Servos completed when
/// `servos`, both switched into the stance on the same tick.
fn servos_world(seed: u64, servos: bool) -> (SimWorld, EntityId, EntityId) {
    let mut world = world(seed);
    if servos {
        world
            .research_upgrade(BLUE, SMART_SERVOS)
            .expect("the research completes");
    }
    let blue = thor(&mut world, BLUE, 12.5, 20.5);
    let red = thor(&mut world, RED, 40.5, 44.5);
    (world, blue, red)
}

/// P-12: with Smart Servos both of blue's switches take exactly 18 ticks on every seed, while
/// red's keep 45 to 49; the generator's state after the switches equals the same world's without
/// the research (the draw is over the authored range, scaled to 0; Amendment 31, P-3).
#[test]
fn p12_smart_servos_makes_both_switches_18_ticks_for_its_owner_only() {
    for seed in 0..12 {
        let (mut world, blue, red) = servos_world(seed, true);
        let (mut plain, plain_blue, _) = servos_world(seed, false);
        let index = switch_index(&world, red);
        assert!(world.switch_mode(red, index, ModeDirection::Enter, None));
        let red_channel = world.entities[&red].channeling_remaining_ticks;
        assert!(
            (45..=49).contains(&red_channel),
            "seed {seed}: red keeps 45 and up, {red_channel}"
        );
        let enter = settle(&mut world, blue, ModeDirection::Enter);
        assert_eq!(enter, 18, "seed {seed}: enter");
        let leave = settle(&mut world, blue, ModeDirection::Leave);
        assert_eq!(leave, 18, "seed {seed}: leave");
        // The same draws without the research leave the generator where blue's left it.
        let mut rng_world = servos_world(seed, true).0;
        let index = switch_index(&plain, plain_blue);
        assert!(plain.switch_mode(plain_blue, index, ModeDirection::Enter, None));
        let blue_twin = rng_world
            .entities
            .keys()
            .copied()
            .find(|id| rng_world.entities[id].owner == BLUE)
            .expect("blue's Thor analogue");
        let index = switch_index(&rng_world, blue_twin);
        assert!(rng_world.switch_mode(blue_twin, index, ModeDirection::Enter, None));
        assert_eq!(
            rng_world.rng, plain.rng,
            "seed {seed}: the researched switch draws as the unresearched one"
        );
    }
}

/// The movement order rotation probe on P-12's world: offsets 0, 1 and 7 give one checksum after
/// both units switched both ways under a move order between.
#[test]
fn p12_world_checksum_is_independent_of_the_movement_order_rotation() {
    let checksums: Vec<u64> = [0, 1, 7]
        .into_iter()
        .map(|rotation| {
            let (mut world, blue, red) = servos_world(9, true);
            world.set_movement_order_rotation(rotation);
            for unit in [blue, red] {
                let index = switch_index(&world, unit);
                assert!(world.switch_mode(unit, index, ModeDirection::Enter, None));
            }
            for _ in 0..60 {
                step(&mut world);
            }
            for unit in [blue, red] {
                let index = switch_index(&world, unit);
                assert!(world.switch_mode(unit, index, ModeDirection::Leave, None));
            }
            for _ in 0..60 {
                step(&mut world);
            }
            for (unit, x) in [(blue, 20.5), (red, 30.5)] {
                world
                    .entities
                    .get_mut(&unit)
                    .expect("alive")
                    .issue_order(
                        UnitOrder::Move {
                            target: at(x, 32.5),
                        },
                        false,
                    )
                    .expect("move admitted");
            }
            for _ in 0..80 {
                step(&mut world);
            }
            world.compute_checksum()
        })
        .collect();
    assert!(
        checksums.windows(2).all(|pair| pair[0] == pair[1]),
        "{checksums:?}"
    );
}

/// Ticks until every one of `targets` has died, the Thor analogue attacking the first; `None`
/// beyond `limit`.
fn ticks_to_kill(world: &mut SimWorld, targets: &[EntityId], limit: u32) -> Option<u32> {
    (1..=limit).find(|_| {
        step(world);
        targets.iter().all(|id| !world.entities.contains_key(id))
    })
}

/// Sets the life of `id` to `life`.
fn set_life(world: &mut SimWorld, id: EntityId, life: f32) {
    world.entities.get_mut(&id).expect("alive").hp = SimScalar::from_num(life);
}

/// P-13: three Light air units packed within 0.5 of the first die in fewer volleys than four
/// missiles of 12 alone need for their summed life (each missile splashes the others), and High
/// Impact Payload kills one Massive air unit sooner than Explosive Payload does.
#[test]
fn p13_splash_clears_a_packed_group_and_high_impact_kills_massive_sooner() {
    // Life 48 each: one volley (4 × 12) kills one alone; their sum, 144, needs three volleys
    // without splash.
    let mut packed_world = world(11);
    let flyer = light_flyer(&mut packed_world);
    let unit = thor(&mut packed_world, BLUE, THOR_X, ROW_Y);
    let x = x_at_edge_gap(6.0);
    let group = [
        spawn(&mut packed_world, flyer, RED, x, ROW_Y),
        spawn(&mut packed_world, flyer, RED, x, ROW_Y + 0.75),
        spawn(&mut packed_world, flyer, RED, x, ROW_Y - 0.75),
    ];
    for id in group {
        set_life(&mut packed_world, id, 48.0);
    }
    attack(&mut packed_world, unit, group[0]);
    let packed = ticks_to_kill(&mut packed_world, &group, 400).expect("the group dies");
    assert!(
        packed < 2 * 54,
        "the group dies within the first volley's period plus one: {packed} ticks"
    );

    // Massive: 25 +10 every 23 ticks against 4 × 6 every 54.
    let kill = |stance: bool| {
        let mut world = world(13);
        let massive = massive_flyer(&mut world);
        let unit = thor(&mut world, BLUE, THOR_X, ROW_Y);
        if stance {
            settle(&mut world, unit, ModeDirection::Enter);
        }
        let target = spawn(&mut world, massive, RED, x_at_edge_gap(6.0), ROW_Y);
        set_life(&mut world, target, 300.0);
        attack(&mut world, unit, target);
        ticks_to_kill(&mut world, &[target], 3000).expect("the target dies")
    };
    let (high_impact, explosive) = (kill(true), kill(false));
    assert!(
        high_impact < explosive,
        "High Impact {high_impact} ticks against Explosive {explosive}"
    );
}
