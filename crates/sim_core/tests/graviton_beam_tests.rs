//! Graviton Beam on the shipped catalog (plan `2026-12-08-control-spells` §7, P-10 to P-18,
//! WP2): its admission, the combat plane of a lifted unit, the disable that lingers after each
//! pulse, the caster's own disables, the burrow, siege and barrier cases, the walkers that pass
//! under a lifted unit (Horizon plan Amendment 36, D-H18), and how the channel ends.
//!
//! Units are named by slug, as tests may; the one scratch ability (P-18's channelling ground
//! unit) is pushed onto an archetype picked by capability, its effect and statuses appended to
//! the shipped tables.

#![allow(clippy::expect_used, clippy::too_many_lines)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::economy::GameCommandError;
use sim_core::world::channels::ChannelEnd;
use sim_core::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, ChannelSpec, EffectTarget, EntityId,
    MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
    UnitTypeId,
};

const BLUE: u8 = 0;
const RED: u8 = 1;

/// The ability's name in the shipped catalog.
const GRAVITON: &str = "Graviton Beam";
/// The tick, after the commit, of the persistent's last pulse: `round_half_up(80 × 2.232143)`.
const LAST_PULSE: u32 = 179;
/// The last tick the lingering disable holds: the last pulse's status runs out 8.928571 ticks
/// later, at 187.93, so it holds through tick 187 (plan P-12 wrote 188 = 179 + 9, rounding the
/// linger up; plan Amendment 3 restates it).
const DISABLE_END: u32 = 187;
/// The tick, after the commit, of the first pulse: `round_half_up(2.232143)`.
const FIRST_PULSE: u32 = 2;

/// P-18's scratch channel: a ground unit holds a unit with it for 100 ticks.
const STATUSES: &str = r#"(name: "scratch_hold", duration_ticks: 1000.0, channelled: true)"#;
const EFFECTS: &str = r#"
    (name: "scratch_beam", node: Persistent((anchor: TargetUnit, channelled: true,
        initial: Some(ApplyStatus((status: "scratch_hold"))),
        periodic: Some(ApplyStatus((status: "scratch_hold"))), period_ticks: 10.0, count: 10)))"#;

fn world() -> SimWorld {
    let mut w = support::world(STATUSES, EFFECTS);
    // One tick computes vision, which a cast on an enemy needs (plan D-7.7).
    step(&mut w);
    w
}

fn n(value: i32) -> SimScalar {
    SimScalar::from_i32(value)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn spawn(w: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let kind = w.catalog.id_by_slug(slug).expect("a shipped unit");
    w.spawn_unit(kind, PlayerId(owner), at(x, y))
        .expect("invariant: a free spot")
}

/// Spawns `slug` for `owner` at `(x, y)` holding position.
fn held(w: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let id = spawn(w, slug, owner, x, y);
    w.entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// A Phoenix analogue for `owner` at `(x, y)` with full energy, holding position.
fn phoenix(w: &mut SimWorld, owner: u8, x: f32, y: f32) -> EntityId {
    let id = held(w, "flying_saucer", owner, x, y);
    w.entities.get_mut(&id).expect("spawned").energy = n(200);
    id
}

/// The index of Graviton Beam in `caster`'s archetype.
fn graviton_index(w: &SimWorld, caster: EntityId) -> u8 {
    let arch = w
        .catalog
        .get(w.entities[&caster].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == GRAVITON)
        .expect("the Phoenix analogue has Graviton Beam");
    u8::try_from(index).expect("few abilities")
}

/// Casts Graviton Beam by `caster` on `target` between ticks; whether it was admitted.
fn lift(w: &mut SimWorld, caster: EntityId, target: EntityId) -> bool {
    let index = graviton_index(w, caster);
    w.execute_ability(caster, index, None, Some(target))
}

fn step_with(w: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(w.current_tick);
    w.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = w.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn step(w: &mut SimWorld) {
    step_with(w, Vec::new());
}

fn steps(w: &mut SimWorld, count: u32) {
    for _ in 0..count {
        step(w);
    }
}

/// Steps until `current_tick` is `tick`.
fn step_to(w: &mut SimWorld, tick: u32) {
    while w.current_tick < tick {
        step(w);
    }
}

fn command(player: u8, unit: EntityId, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(player),
        entities: vec![unit],
        order,
        queue: false,
    }
}

fn has(w: &SimWorld, unit: EntityId, name: &str) -> bool {
    let status = w.catalog.spells().status_id(name).expect("a named status");
    w.effects().has_status(unit, status)
}

fn lifted(w: &SimWorld, unit: EntityId) -> bool {
    has(w, unit, "graviton_lift")
}

fn disabled(w: &SimWorld, unit: EntityId) -> bool {
    has(w, unit, "graviton_beam")
}

fn combat_plane(w: &SimWorld, unit: EntityId) -> MoverType {
    let entity = &w.entities[&unit];
    entity.combat_plane(w.catalog.get(entity.unit_type_id).expect("registered"))
}

/// The reason the channel of `caster` ended in the last tick, if it did.
fn ended(w: &SimWorld, caster: EntityId) -> Option<ChannelEnd> {
    w.channel_ends()
        .iter()
        .find(|record| record.caster == caster)
        .map(|record| record.reason)
}

fn channelling(w: &SimWorld, unit: EntityId) -> bool {
    w.entities
        .get(&unit)
        .is_some_and(|entity| entity.channel.is_some())
}

fn radius(w: &SimWorld, unit: EntityId) -> SimScalar {
    w.catalog
        .get(w.entities[&unit].unit_type_id)
        .expect("registered")
        .collision_radius
}

fn life(w: &SimWorld, unit: EntityId) -> SimScalar {
    let entity = &w.entities[&unit];
    entity.hp + entity.shields
}

/// A mobile air archetype without weapons (a harmless air target), picked by capability.
fn unarmed_flyer(w: &SimWorld) -> UnitTypeId {
    w.catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .filter(|a| a.default_locomotion.mover_type == MoverType::Air)
        .filter(|a| a.weapon.is_none() && a.ground_weapon.is_none() && a.air_weapon.is_none())
        .filter(|a| a.default_locomotion.max_speed > SimScalar::ZERO && a.max_hp > n(40))
        .filter(|a| a.capabilities.transport.is_none() && a.abilities.is_empty())
        .map(|a| a.unit_type_id)
        .next()
        .expect("invariant: the shipped catalog has an unarmed flyer")
}

/// P-10: 50 energy is paid; the range is 4 edge to edge; a structure, a massive unit, an air
/// unit, the caster and a lifted unit are refused; an own and an enemy ground unit are allowed.
/// (No alliance exists between players, so an allied target is an own one.)
#[test]
fn p10_cost_range_and_targets() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let index = graviton_index(&w, caster);
    let own = held(&mut w, "psi_grey", BLUE, 14.0, 26.0);
    let enemy = held(&mut w, "pulse_bot", RED, 20.0, 20.0);
    let massive = held(&mut w, "stag_behemoth", RED, 10.0, 14.0);
    let flyer = held(&mut w, "flying_saucer", RED, 6.0, 20.0);
    let dome = w.catalog.id_by_slug("capacitor_dome").expect("a structure");
    let structure = w
        .spawn_structure(dome, PlayerId(RED), 10, 26)
        .expect("a free site");
    steps(&mut w, 2);
    let admits =
        |w: &SimWorld, target| w.would_accept_cast_order(caster, index, None, Some(target));
    assert!(!admits(&w, caster), "not itself");
    assert!(!admits(&w, structure), "not a structure");
    assert!(!admits(&w, massive), "not a massive unit");
    assert!(!admits(&w, flyer), "not an air unit");
    assert!(admits(&w, own), "an own ground unit");
    assert!(admits(&w, enemy), "an enemy ground unit");
    // Range: 4 + both radii between centres.
    let reach = n(4) + radius(&w, caster) + radius(&w, enemy);
    let place = |w: &mut SimWorld, x: SimScalar| {
        w.entities.get_mut(&enemy).expect("alive").position = SimVec2::new(x, n(20));
    };
    place(&mut w, n(10) + reach + SimScalar::from_num(0.01));
    assert!(!w.would_admit_cast(caster, index, None, Some(enemy)));
    place(&mut w, n(10) + reach);
    assert!(w.would_admit_cast(caster, index, None, Some(enemy)));
    assert!(lift(&mut w, caster, enemy));
    assert_eq!(w.entities[&caster].energy, n(150), "50 energy paid");
    // A lifted unit is in the air plane, so not a target again.
    let second = phoenix(&mut w, BLUE, 10.0, 22.0);
    step(&mut w);
    assert!(lifted(&w, enemy));
    let second_index = graviton_index(&w, second);
    assert!(!w.would_accept_cast_order(second, second_index, None, Some(enemy)));
    assert!(!lift(&mut w, second, enemy));
    assert_eq!(w.entities[&second].energy, n(200), "nothing paid");
}

/// P-11: from the commit the target is in the air plane: a ground-only weapon drops it and
/// cannot acquire it, an anti-air weapon (a second Phoenix analogue) acquires and hits it and
/// keeps its attack (D-H18), a ground-only search misses it and an air-plane search hits it.
#[test]
fn p11_the_lifted_unit_is_in_the_air_plane() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let target = held(&mut w, "shock_golem", BLUE, 15.0, 20.0);
    let zealot = spawn(&mut w, "psi_grey", RED, 16.5, 20.0);
    steps(&mut w, 8);
    assert_eq!(
        w.entities[&zealot].current_target,
        Some(target),
        "premise: the melee attacker engages the ground unit"
    );
    assert!(lift(&mut w, caster, target));
    assert_eq!(
        combat_plane(&w, target),
        MoverType::Air,
        "lifted at the commit"
    );
    // An anti-air attacker out of range is ordered onto the lifted unit and pursues it.
    let hunter = spawn(&mut w, "flying_saucer", RED, 15.0, 30.0);
    step_with(
        &mut w,
        vec![command(RED, hunter, UnitOrder::attack(target))],
    );
    let before = life(&w, target);
    for _ in 0..60 {
        step(&mut w);
        assert_ne!(
            w.entities[&zealot].current_target,
            Some(target),
            "the ground-only weapon drops and never reacquires the lifted unit"
        );
        assert!(
            matches!(
                w.entities[&hunter].order_queue.front(),
                Some(UnitOrder::AttackTarget { target: t, .. }) if *t == target
            ),
            "the anti-air attacker keeps its attack on the lifted unit"
        );
    }
    assert!(life(&w, target) < before, "the anti-air weapon hits it");
    // Searches: a ground-only one misses it, an air-plane one finds it.
    let point = w.entities[&target].position;
    let context = support::context(&w, Some(caster), EffectTarget::Point(point));
    support::run(&mut w, "blinding_cloud_search", context);
    assert!(!has(&w, target, "blinding_cloud"), "a ground search misses");
    support::run(&mut w, "psionic_storm_search", context);
    assert!(has(&w, target, "psionic_storm"), "an air-plane search hits");
}

/// P-12: from pulse 1 to tick 187 (Amendment 3) the target is stunned, uncommandable, revealed, cannot board
/// and does not collide; the lift ends at tick 179, the last pulse.
#[test]
fn p12_the_disable_runs_from_the_first_pulse_to_its_linger() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let target = held(&mut w, "shock_golem", RED, 15.0, 20.0);
    steps(&mut w, 2);
    let commit = w.current_tick;
    assert!(lift(&mut w, caster, target));
    let mut disabled_ticks = Vec::new();
    let mut lift_end = None;
    for _ in 0..200 {
        // A move each tick: refused while the target is uncommandable.
        step_with(
            &mut w,
            vec![command(
                RED,
                target,
                UnitOrder::Move {
                    target: at(15.0, 40.0),
                },
            )],
        );
        let tick = w.current_tick - commit;
        let modifiers = w.entities[&target].status_modifiers();
        let refused = w.game_command_outcomes().iter().any(|outcome| {
            matches!(outcome.result, Err(GameCommandError::Uncommandable(id)) if id == target)
        });
        if disabled(&w, target) {
            disabled_ticks.push(tick);
            assert!(
                modifiers.stun
                    && modifiers.uncommandable
                    && modifiers.reveal
                    && modifiers.suppress_boarding
                    && modifiers.suppress_collision
                    && modifiers.suppress_attack
                    && modifiers.suppress_detection,
                "tick {tick}: every flag of the disable"
            );
        }
        if tick > FIRST_PULSE && tick <= DISABLE_END {
            assert!(refused, "tick {tick}: the move is refused as Uncommandable");
        }
        if lift_end.is_none() && !lifted(&w, target) {
            lift_end = Some(tick);
        }
        if tick > DISABLE_END + 2 {
            break;
        }
    }
    assert_eq!(disabled_ticks.first(), Some(&FIRST_PULSE), "from pulse 1");
    assert_eq!(
        disabled_ticks.last(),
        Some(&DISABLE_END),
        "to the linger's end"
    );
    assert_eq!(
        disabled_ticks.len(),
        usize::try_from(DISABLE_END - FIRST_PULSE + 1).expect("small"),
        "without a gap"
    );
    assert_eq!(
        lift_end,
        Some(LAST_PULSE),
        "the lift ends on the last pulse"
    );
    assert!(!channelling(&w, caster));
}

/// P-13: the caster fires no shot and gains no energy from the commit to the channel's end; it
/// fires and regenerates from the tick after.
#[test]
fn p13_the_caster_holds_its_fire_and_energy() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let target = held(&mut w, "shock_golem", BLUE, 15.0, 20.0);
    let kind = unarmed_flyer(&w);
    let victim = w
        .spawn_unit(kind, PlayerId(RED), at(10.0, 24.0))
        .expect("a free spot");
    w.entities
        .get_mut(&victim)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    let commit = w.current_tick;
    assert!(lift(&mut w, caster, target));
    let energy = w.entities[&caster].energy;
    let victim_life = life(&w, victim);
    step_to(&mut w, commit + LAST_PULSE - 1);
    assert!(channelling(&w, caster));
    assert_eq!(w.entities[&caster].energy, energy, "no regeneration");
    assert_eq!(life(&w, victim), victim_life, "no shot");
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::Finished));
    let at_end = w.entities[&caster].energy;
    step(&mut w);
    assert!(
        w.entities[&caster].energy > at_end,
        "it regenerates from the tick after"
    );
    steps(&mut w, 40);
    assert!(life(&w, victim) < victim_life, "it fires again");
}

/// P-14: a detected burrowed Lurker analogue is unburrowed at once and lifted; a sieged tank
/// stays sieged and cannot fire while it is disabled.
#[test]
fn p14_a_burrowed_unit_is_unburrowed_and_a_sieged_tank_stays_sieged() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let burrower = spawn(&mut w, "burrow_scorpion", RED, 15.0, 20.0);
    settle_mode(&mut w, burrower, true);
    assert!(w.entities[&burrower].is_concealed(), "premise: burrowed");
    spawn(&mut w, "omni_probe_drone", BLUE, 12.0, 20.0);
    steps(&mut w, 2);
    assert!(lift(&mut w, caster, burrower));
    let entity = &w.entities[&burrower];
    assert!(entity.active_mode.is_none(), "unburrowed at once");
    assert!(!entity.is_concealed());
    assert!(lifted(&w, burrower));

    let tank_caster = phoenix(&mut w, BLUE, 10.0, 40.0);
    let tank = held(&mut w, "railgun_crawler", RED, 15.0, 40.0);
    settle_mode(&mut w, tank, false);
    let mode = w.entities[&tank].active_mode.clone();
    assert!(mode.is_some(), "premise: sieged");
    let enemy = held(&mut w, "shock_golem", BLUE, 24.0, 40.0);
    steps(&mut w, 2);
    assert!(lift(&mut w, tank_caster, tank));
    steps(&mut w, u32::from(u8::try_from(FIRST_PULSE).expect("small")));
    let enemy_life = life(&w, enemy);
    for _ in 0..(DISABLE_END - FIRST_PULSE) {
        step(&mut w);
        assert_eq!(w.entities[&tank].active_mode, mode, "it stays sieged");
    }
    assert_eq!(
        life(&w, enemy),
        enemy_life,
        "a disabled tank fires no shell"
    );
}

/// P-15: the Immortal analogue's barrier neither raises nor absorbs while `graviton_beam` lasts.
#[test]
fn p15_the_barrier_is_disabled() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let immortal = held(&mut w, "void_goliath", RED, 15.0, 20.0);
    let hydra = held(&mut w, "thorn_viper", BLUE, 15.0, 24.0);
    steps(&mut w, 2);
    let commit = w.current_tick;
    assert!(lift(&mut w, caster, immortal));
    step_with(
        &mut w,
        vec![command(BLUE, hydra, UnitOrder::attack(immortal))],
    );
    let before = life(&w, immortal);
    while w.current_tick < commit + DISABLE_END {
        step(&mut w);
        if disabled(&w, immortal) {
            assert!(
                !w.entities[&immortal].barrier.is_raised(),
                "tick {}: no barrier under the disable",
                w.current_tick - commit
            );
        }
    }
    assert!(life(&w, immortal) < before, "the strikes land");
    assert_eq!(
        w.entities[&immortal].barrier.cooldown_ticks, 0,
        "the barrier never raised, so its cooldown never started"
    );
}

/// P-16 (Horizon unchanged; Amendment 36 changes only weapon choice): ground walkers on a line
/// through the lifted unit pass under it with no deflection and do not displace it; after the
/// disable, an overlap is resolved by the contact solver as after an Abduct landing.
#[test]
fn p16_walkers_pass_under_a_lifted_unit() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 30.0, 16.0);
    let target = held(&mut w, "shock_golem", BLUE, 30.0, 20.0);
    let walker = spawn(&mut w, "psi_grey", BLUE, 22.0, 20.0);
    let commit = w.current_tick;
    assert!(lift(&mut w, caster, target));
    step_to(&mut w, commit + FIRST_PULSE);
    let target_at = w.entities[&target].position;
    step_with(
        &mut w,
        vec![command(
            BLUE,
            walker,
            UnitOrder::Move {
                target: at(38.0, 20.0),
            },
        )],
    );
    // Once past, the walker walks back onto the lifted unit's spot, so an overlap is left at
    // the end of the disable.
    let mut passed = false;
    while w.current_tick < commit + DISABLE_END {
        let back = !passed && w.entities[&walker].position.x > n(32);
        passed |= back;
        let commands = if back {
            vec![command(BLUE, walker, UnitOrder::Move { target: target_at })]
        } else {
            Vec::new()
        };
        step_with(&mut w, commands);
        let walker_at = w.entities[&walker].position;
        assert_eq!(walker_at.y, n(20), "no deflection");
        assert_eq!(w.entities[&target].position, target_at, "not displaced");
    }
    assert!(passed, "the walker passed under the lifted unit");
    assert!(
        w.entities[&walker].position.distance(target_at) < radius(&w, walker),
        "premise: the walker stands in the ghost"
    );
    steps(&mut w, 30);
    let gap = w.entities[&walker]
        .position
        .distance(w.entities[&target].position);
    assert!(
        gap + SimScalar::from_num(0.05) >= radius(&w, walker) + radius(&w, target),
        "separated after the disable: {gap:?}"
    );
}

/// P-17: moving the caster ends the channel (`Ordered`); displacing it so the target's edge is
/// 8 from its edge keeps the channel, a hair beyond ends it (`OutOfReach`).
#[test]
fn p17_an_order_or_the_reach_ends_the_channel() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let target = held(&mut w, "shock_golem", RED, 14.0, 20.0);
    steps(&mut w, 2);
    assert!(lift(&mut w, caster, target));
    steps(&mut w, 5);
    step_with(
        &mut w,
        vec![command(
            BLUE,
            caster,
            UnitOrder::Move {
                target: at(10.0, 40.0),
            },
        )],
    );
    assert_eq!(ended(&w, caster), Some(ChannelEnd::Ordered));
    assert!(!lifted(&w, target), "the lift ends with the channel");

    let caster = phoenix(&mut w, BLUE, 10.0, 40.0);
    let target = held(&mut w, "shock_golem", RED, 14.0, 40.0);
    steps(&mut w, 2);
    assert!(lift(&mut w, caster, target));
    steps(&mut w, 5);
    let reach = n(8) + radius(&w, caster) + radius(&w, target);
    let target_at = w.entities[&target].position;
    let place = |w: &mut SimWorld, gap: SimScalar| {
        w.entities.get_mut(&caster).expect("alive").position =
            SimVec2::new(target_at.x - gap, target_at.y);
    };
    place(&mut w, reach);
    step(&mut w);
    assert!(channelling(&w, caster), "exactly at the reach it holds");
    place(&mut w, reach + SimScalar::from_num(0.01));
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::OutOfReach));
}

/// P-18: a channelling ground unit lifted by Graviton Beam loses its channel (`Stopped`, the
/// beam's stop); a channelling caster abducted keeps its channel unless the pull carries it
/// out of reach.
#[test]
fn p18_a_lifted_channeller_stops_and_an_abducted_one_holds() {
    let mut w = world();
    let kind = plain_archetype(&w);
    let slot = push_scratch_channel(&mut w, kind);
    let channeller = w
        .spawn_unit(kind, PlayerId(RED), at(15.0, 20.0))
        .expect("a free spot");
    let held_one = w
        .spawn_unit(kind, PlayerId(RED), at(17.0, 20.0))
        .expect("a free spot");
    assert!(w.execute_ability(channeller, slot, None, Some(held_one)));
    assert!(channelling(&w, channeller));
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    step(&mut w);
    assert!(lift(&mut w, caster, channeller));
    step(&mut w);
    assert_eq!(ended(&w, channeller), Some(ChannelEnd::Stopped));
    assert!(lifted(&w, channeller));

    // Abducted within reach: the uninterruptible channel holds through the pull.
    for (viper_x, kept) in [(12.0, true), (3.0, false)] {
        let y = if kept { 40.0 } else { 55.0 };
        let caster = phoenix(&mut w, BLUE, 10.0, y);
        let target = held(&mut w, "shock_golem", BLUE, 14.0, y);
        let viper = spawn(&mut w, "tongue_chameleon", RED, viper_x, y + 2.0);
        w.entities.get_mut(&viper).expect("spawned").energy = n(200);
        steps(&mut w, 2);
        assert!(lift(&mut w, caster, target));
        let abduct = abduct_index(&w, viper);
        assert!(w.execute_ability(viper, abduct, None, Some(caster)));
        let mut reason = None;
        for _ in 0..60 {
            step(&mut w);
            reason = reason.or(ended(&w, caster));
        }
        if kept {
            assert_eq!(reason, None, "the pull keeps it within reach");
            assert!(channelling(&w, caster));
        } else {
            assert_eq!(reason, Some(ChannelEnd::OutOfReach));
        }
    }
}

/// Plan D-6's verify item: 5.0.14's `GravitonBeamHaltTerranBuild` (liberty EffectData:1265,
/// :1282-1286) is covered by the beam's stop: a builder lifted while it raises a foundation loses
/// its `Construct` order, so the foundation's countdown stops.
#[test]
fn a_lifted_builder_stops_raising_its_foundation() {
    let mut w = world();
    let builder = w
        .catalog
        .archetypes()
        .find(|a| a.capabilities.can_construct())
        .map(|a| a.unit_type_id)
        .expect("a builder in the catalog");
    let hall = w.catalog.id_by_slug("foundry_core_dome").expect("a hall");
    w.spawn_structure(hall, PlayerId(BLUE), 2, 2)
        .expect("a free site");
    let worker = w
        .spawn_unit(builder, PlayerId(BLUE), at(12.5, 12.5))
        .expect("a free spot");
    w.player_resources[sim_types::PlayerSlot::ALL[0]].minerals = 1000;
    let dome = w.catalog.id_by_slug("capacitor_dome").expect("a structure");
    step_with(
        &mut w,
        vec![command(
            BLUE,
            worker,
            UnitOrder::Build {
                structure_type: dome,
                cell_x: 14,
                cell_y: 12,
            },
        )],
    );
    let site = (0..600)
        .find_map(|_| {
            step(&mut w);
            w.entities
                .values()
                .find(|e| e.unit_type_id == dome)
                .map(|e| e.id)
        })
        .expect("the foundation is laid");
    steps(&mut w, 5);
    let remaining = |w: &SimWorld| {
        w.entities[&site]
            .construction
            .expect("a foundation")
            .remaining_ticks
    };
    let before = remaining(&w);
    steps(&mut w, 2);
    assert!(remaining(&w) < before, "premise: the builder raises it");
    let worker_at = w.entities[&worker].position;
    let caster = phoenix(
        &mut w,
        RED,
        worker_at.x.to_f32() - 3.0,
        worker_at.y.to_f32(),
    );
    steps(&mut w, 2);
    assert!(lift(&mut w, caster, worker));
    step(&mut w);
    let halted = remaining(&w);
    steps(&mut w, 30);
    assert_eq!(
        remaining(&w),
        halted,
        "the lifted builder no longer raises it"
    );
}

/// A mobile ground archetype without abilities, for P-18's scratch channel.
fn plain_archetype(w: &SimWorld) -> UnitTypeId {
    w.catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .filter(|a| a.default_locomotion.mover_type == MoverType::Ground)
        .filter(|a| a.abilities.is_empty() && a.default_locomotion.max_speed > SimScalar::ZERO)
        .filter(|a| a.capabilities.transport.is_none() && a.modes.is_empty())
        .filter(|a| !a.attributes.intersects(sim_types::AttributeFlags::MASSIVE))
        .map(|a| a.unit_type_id)
        .next()
        .expect("invariant: the shipped catalog has a plain ground unit")
}

/// Pushes the scratch channelled ability onto `kind`; its slot.
fn push_scratch_channel(w: &mut SimWorld, kind: UnitTypeId) -> u8 {
    let arch = w.catalog.get_mut(kind).expect("listed");
    arch.abilities.push(AbilitySpec {
        name: "Scratch Beam".into(),
        target_kind: AbilityTargetKind::TargetEntity,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: n(4),
        effect: AbilityEffectSpec::Effect("scratch_beam".into()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: Some(ChannelSpec {
            range_slop: n(4),
            cancelable: true,
            uninterruptible: true,
            requires_target_visible: false,
            re_executable: false,
        }),
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    });
    u8::try_from(arch.abilities.len() - 1).expect("few abilities")
}

/// The index of Abduct in `caster`'s archetype.
fn abduct_index(w: &SimWorld, caster: EntityId) -> u8 {
    let arch = w
        .catalog
        .get(w.entities[&caster].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == "Abduct")
        .expect("the Viper analogue has Abduct");
    u8::try_from(index).expect("few abilities")
}

/// Starts `id`'s mode switch into a mode that is (`burrowed`) or is not burrowed and steps until
/// it has settled.
fn settle_mode(w: &mut SimWorld, id: EntityId, burrowed: bool) {
    let arch = w
        .catalog
        .get(w.entities[&id].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| match &ability.effect {
            AbilityEffectSpec::SwitchMode { mode_name } => arch
                .get_mode(mode_name)
                .is_some_and(|mode| mode.burrowed == burrowed),
            _ => false,
        })
        .expect("a mode ability");
    let index = u8::try_from(index).expect("few abilities");
    assert!(
        w.switch_mode(id, index, sim_types::ModeDirection::Enter, None),
        "mode switch"
    );
    let settled = (0..120).any(|_| {
        step(w);
        let entity = &w.entities[&id];
        entity.active_mode.is_some() && entity.channeling_remaining_ticks == 0
    });
    assert!(settled, "the mode settles within 120 ticks");
}

/// B-364 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` Amendment 1): a cast on a unit still
/// under the lingering disable is refused by the target filter before its energy is paid; once
/// the disable has run out, the same cast is admitted.
#[test]
fn b364_a_cast_on_a_lingering_target_is_refused_with_its_energy_kept() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    let target = held(&mut w, "pulse_bot", RED, 14.0, 20.0);
    steps(&mut w, 2);
    let commit = w.current_tick;
    assert!(lift(&mut w, caster, target));
    step_to(&mut w, commit + LAST_PULSE + 2);
    assert!(!channelling(&w, caster), "the channel has finished");
    assert!(disabled(&w, target), "the disable lingers");
    let index = graviton_index(&w, caster);
    assert!(!w.would_accept_cast_order(caster, index, None, Some(target)));
    let energy = w.entities[&caster].energy;
    assert!(
        !lift(&mut w, caster, target),
        "refused on a lingering target"
    );
    assert_eq!(w.entities[&caster].energy, energy, "no energy paid");
    step_to(&mut w, commit + DISABLE_END + 2);
    assert!(!disabled(&w, target));
    assert!(
        lift(&mut w, caster, target),
        "admitted once the linger is over"
    );
}

/// Casts ability `index` of `caster` on `target` by a player's command, so the cast replaces
/// the caster's orders and leaves nothing queued behind it.
fn order_cast(w: &mut SimWorld, caster: EntityId, index: u8, target: EntityId) {
    step_with(
        w,
        vec![command(
            BLUE,
            caster,
            UnitOrder::CastAbility {
                ability_index: index,
                target_pos: None,
                target_entity: Some(target),
            },
        )],
    );
    assert!(channelling(w, caster), "the cast is admitted");
}

/// Steps until `caster`'s channel ends (within `limit` ticks); the reason.
fn step_until_ended(w: &mut SimWorld, caster: EntityId, limit: u32) -> ChannelEnd {
    (0..limit)
        .find_map(|_| {
            step(w);
            ended(w, caster)
        })
        .expect("the channel ends in time")
}

/// P-7 on the shipped row (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-5, Amendment 1):
/// Graviton Beam is re-executable, but its target still bears the lingering disable when the
/// channel finishes, so the re-cast is refused and dropped: the Phoenix analogue holds no order
/// and no channel afterwards, and pays nothing.
#[test]
fn p7_graviton_beam_does_not_re_execute_on_its_lingering_target() {
    let mut w = world();
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    // An own target (allowed, P-10), so nothing shoots the caster once the disable ends.
    let target = held(&mut w, "pulse_bot", BLUE, 14.0, 20.0);
    steps(&mut w, 2);
    let index = graviton_index(&w, caster);
    order_cast(&mut w, caster, index, target);
    assert_eq!(
        step_until_ended(&mut w, caster, LAST_PULSE + 5),
        ChannelEnd::Finished
    );
    let energy = w.entities[&caster].energy;
    for _ in 0..(DISABLE_END - LAST_PULSE + 10) {
        step(&mut w);
        assert!(!channelling(&w, caster), "no re-cast");
        assert!(w.entities[&caster].order_queue.is_empty(), "nothing kept");
    }
    assert!(w.entities[&caster].energy >= energy, "nothing paid");
    assert!(!lifted(&w, target));
}

/// The scratch beam on the Phoenix analogue's archetype (before any is spawned), made
/// re-executable and costing 50 energy; its slot.
fn push_re_executable_beam(w: &mut SimWorld) -> u8 {
    let kind = w
        .catalog
        .id_by_slug("flying_saucer")
        .expect("a shipped unit");
    let slot = push_scratch_channel(w, kind);
    let arch = w.catalog.get_mut(kind).expect("listed");
    let ability = &mut arch.abilities[usize::from(slot)];
    ability.energy_cost = n(50);
    if let Some(channel) = ability.channel.as_mut() {
        channel.re_executable = true;
    }
    slot
}

/// P-7, the mechanism (D-5): a re-executable channel that finishes by itself is cast again on the
/// same target in the tick it ends, paying its energy again; it is not re-cast with too little
/// energy, with a Move queued behind it, or after `CancelChannel`.
#[test]
fn p7_a_re_executable_channel_re_casts_once_on_the_same_target() {
    let mut w = world();
    let slot = push_re_executable_beam(&mut w);
    let caster = phoenix(&mut w, BLUE, 10.0, 20.0);
    // An own target: the scratch beam holds it without disabling it, and it must not shoot.
    let target = held(&mut w, "pulse_bot", BLUE, 13.0, 20.0);
    steps(&mut w, 2);
    order_cast(&mut w, caster, slot, target);
    // The channel ends and is cast again within one tick: the energy read the tick before.
    let mut before_end = w.entities[&caster].energy;
    let reason = (0..120)
        .find_map(|_| {
            before_end = w.entities[&caster].energy;
            step(&mut w);
            ended(&w, caster)
        })
        .expect("the channel ends in time");
    assert_eq!(reason, ChannelEnd::Finished);
    let entity = &w.entities[&caster];
    assert_eq!(
        entity.channel.map(|channel| channel.target),
        Some(target),
        "re-cast on the same target"
    );
    assert!(entity.energy < before_end - n(49), "50 energy paid again");

    // Too little energy: the second end is final.
    w.entities.get_mut(&caster).expect("alive").energy = n(10);
    assert_eq!(step_until_ended(&mut w, caster, 120), ChannelEnd::Finished);
    steps(&mut w, 3);
    assert!(!channelling(&w, caster), "no re-cast without the energy");
    assert!(w.entities[&caster].order_queue.is_empty());

    // A Move queued behind the channel runs instead.
    w.entities.get_mut(&caster).expect("alive").energy = n(200);
    order_cast(&mut w, caster, slot, target);
    step_with(
        &mut w,
        vec![PlayerCommand {
            queue: true,
            ..command(
                BLUE,
                caster,
                UnitOrder::Move {
                    target: at(10.0, 30.0),
                },
            )
        }],
    );
    assert_eq!(step_until_ended(&mut w, caster, 120), ChannelEnd::Finished);
    steps(&mut w, 3);
    assert!(!channelling(&w, caster), "the queued Move wins");

    // A cancelled channel is not re-cast.
    let caster = phoenix(&mut w, BLUE, 30.0, 40.0);
    let target = held(&mut w, "pulse_bot", BLUE, 33.0, 40.0);
    steps(&mut w, 2);
    order_cast(&mut w, caster, slot, target);
    steps(&mut w, 5);
    step_with(
        &mut w,
        vec![command(BLUE, caster, UnitOrder::CancelChannel)],
    );
    assert_eq!(ended(&w, caster), Some(ChannelEnd::Cancelled));
    steps(&mut w, 3);
    assert!(!channelling(&w, caster), "no re-cast after a cancel");
}
