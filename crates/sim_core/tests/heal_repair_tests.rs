//! Heal and Repair on the shipped catalog (plan `2026-12-16-heal-and-repair` §7.1, tests 1 to
//! 10; B-382): the healer capability's rate and price, its ends, its filter, its re-approach,
//! and the autocast that starts it by itself.
//!
//! The last section is the Recharge of the Harmonic Recharge Dome (the Shield Battery analogue,
//! B-385): the same capability on shields, by a structure that needs power.
//!
//! Units are named by slug, as tests may: the Repair Shuttle (the Medivac analogue) heals, the
//! Welder Drone (the SCV analogue) repairs, the Pulse Bot (Light, Biological) and the Colossus
//! Mech (the Thor analogue: 400 life, 300/200, 1,071 build ticks) are restored. Expected values
//! are derived from the plan's 5.0.14 numbers in `SimScalar`, never read back from the world.

#![allow(clippy::expect_used, clippy::too_many_lines)]

use sim_core::world::healing::HealEnd;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AutocastKey, EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

const BLUE: u8 = 0;
const RED: u8 = 1;

/// A 64 × 64 flat world with the shipped catalogs, stepped once so vision exists.
fn world() -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    let mut w = sim_fixtures::world(map, 0x0B_382);
    step(&mut w);
    w
}

fn num(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn spawn(w: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let kind = w.catalog.id_by_slug(slug).expect("a shipped unit");
    w.spawn_unit(kind, PlayerId(owner), at(x, y))
        .expect("invariant: a free spot")
}

fn structure(w: &mut SimWorld, slug: &str, owner: u8, x: u32, y: u32) -> EntityId {
    let kind = w.catalog.id_by_slug(slug).expect("a shipped structure");
    w.spawn_structure(kind, PlayerId(owner), x, y)
        .expect("invariant: open ground")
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

fn command(player: u8, units: &[EntityId], order: UnitOrder, queue: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(player),
        entities: units.to_vec(),
        order,
        queue,
    }
}

/// The index of the ability named `name` on `caster`'s archetype.
fn ability(w: &SimWorld, caster: EntityId, name: &str) -> u8 {
    let arch = w
        .catalog
        .get(w.entities[&caster].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == name)
        .expect("the ability");
    u8::try_from(index).expect("few abilities")
}

/// Orders `casters` to cast `name` on `target`.
fn cast(w: &mut SimWorld, casters: &[EntityId], name: &str, target: EntityId) {
    let ability_index = ability(w, casters[0], name);
    let order = UnitOrder::CastAbility {
        ability_index,
        target_pos: None,
        target_entity: Some(target),
    };
    step_with(w, vec![command(BLUE, casters, order, false)]);
}

/// Sets `unit`'s autocast for the ability `name` to `on` through the command.
fn switch(w: &mut SimWorld, unit: EntityId, name: &str, on: bool) {
    let index = ability(w, unit, name);
    let holder = w.entities[&unit].unit_type_id;
    let order = UnitOrder::SetAutocast {
        ability: AutocastKey::Ability { holder, index },
        on,
    };
    step_with(w, vec![command(BLUE, &[unit], order, false)]);
}

fn hp(w: &SimWorld, id: EntityId) -> SimScalar {
    w.entities[&id].hp
}

fn set_hp(w: &mut SimWorld, id: EntityId, value: f64) {
    w.entities.get_mut(&id).expect("spawned").hp = num(value);
}

fn energy(w: &SimWorld, id: EntityId) -> SimScalar {
    w.entities[&id].energy
}

fn set_energy(w: &mut SimWorld, id: EntityId, value: f64) {
    w.entities.get_mut(&id).expect("spawned").energy = num(value);
}

fn healing_target(w: &SimWorld, id: EntityId) -> Option<EntityId> {
    w.entities[&id].healing().map(|state| state.target)
}

/// Steps until `caster` heals or `ticks` pass; whether it heals.
fn heals_within(w: &mut SimWorld, caster: EntityId, ticks: u32) -> bool {
    for _ in 0..ticks {
        if w.entities[&caster].healing().is_some() {
            return true;
        }
        step(w);
    }
    w.entities[&caster].healing().is_some()
}

/// The unit `caster` casts `name`'s healer at: its committed healing's target, or the target of
/// its front cast order.
fn cast_target(w: &SimWorld, caster: EntityId) -> Option<EntityId> {
    healing_target(w, caster).or_else(|| match w.entities[&caster].order_queue.front() {
        Some(&UnitOrder::CastAbility { target_entity, .. }) => target_entity,
        _ => None,
    })
}

/// Steps until `caster` has a cast at a unit (ordered or committed) or `ticks` pass; its target.
fn casts_within(w: &mut SimWorld, caster: EntityId, ticks: u32) -> Option<EntityId> {
    for _ in 0..ticks {
        if let Some(target) = cast_target(w, caster) {
            return Some(target);
        }
        step(w);
    }
    cast_target(w, caster)
}

/// Steps until a healing of `caster` ends, at most `limit` ticks; its end.
fn run_to_end(w: &mut SimWorld, caster: EntityId, limit: u32) -> HealEnd {
    (0..limit)
        .find_map(|_| {
            step(w);
            w.heal_ends()
                .iter()
                .find(|r| r.caster == caster)
                .map(|record| record.end)
        })
        .expect("the healing ends within the limit")
}

/// The Heal row's numbers (plan §2.2): 0.504 life per tick, 0.33 energy per point.
fn heal_rate() -> SimScalar {
    num(0.504)
}

fn heal_price() -> SimScalar {
    num(0.33)
}

fn shuttle_regen(w: &SimWorld, shuttle: EntityId) -> SimScalar {
    w.catalog
        .get(w.entities[&shuttle].unit_type_id)
        .expect("registered")
        .energy_regen_per_tick
}

/// Test 1. A Repair Shuttle with 50 energy beside a Pulse Bot at 10 life restores 0.504 per
/// tick and spends 0.33 per point: over 50 restoring ticks the bot gains 50 × 0.504 = 25.2 and
/// the shuttle's energy changes by 50 × (0.0315 − 0.504 × 0.33), exactly in `SimScalar`.
#[test]
fn heal_restores_at_its_rate_and_price() {
    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 21.5, 20.0);
    set_energy(&mut w, shuttle, 50.0);
    set_hp(&mut w, bot, 10.0);
    cast(&mut w, &[shuttle], "Heal", bot);
    assert!(heals_within(&mut w, shuttle, 20), "the heal commits");
    let regen = shuttle_regen(&w, shuttle);
    let per_tick_energy = regen - heal_rate() * heal_price();
    let (hp0, energy0) = (hp(&w, bot), energy(&w, shuttle));
    for tick in 0..50 {
        let (before_hp, before_energy) = (hp(&w, bot), energy(&w, shuttle));
        step(&mut w);
        assert_eq!(hp(&w, bot) - before_hp, heal_rate(), "tick {tick}");
        assert_eq!(
            energy(&w, shuttle) - before_energy,
            per_tick_energy,
            "tick {tick}"
        );
    }
    assert_eq!(hp(&w, bot) - hp0, heal_rate() * SimScalar::from_i32(50));
    assert_eq!(
        energy(&w, shuttle) - energy0,
        per_tick_energy * SimScalar::from_i32(50)
    );
    assert!(hp0 >= num(10.0) && hp0 < num(10.0) + heal_rate() * SimScalar::from_i32(20));
}

/// Test 2. A shuttle with 5 energy restores what its energy pays for (5 ÷ 0.33 = 15.15 life,
/// plus what the regeneration of those ticks pays), then ends `OutOfEnergy` with its energy
/// spent; the bot keeps the life.
#[test]
fn heal_stops_when_the_energy_runs_out() {
    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 21.5, 20.0);
    set_energy(&mut w, shuttle, 5.0);
    set_hp(&mut w, bot, 5.0);
    let start = hp(&w, bot);
    cast(&mut w, &[shuttle], "Heal", bot);
    let end = run_to_end(&mut w, shuttle, 200);
    assert_eq!(end, HealEnd::OutOfEnergy);
    let gained = hp(&w, bot) - start;
    let paid_by_start = num(5.0) / heal_price();
    assert!(gained >= paid_by_start, "{gained:?}");
    // At most ~40 ticks pass, so regeneration adds under 40 × 0.0315 = 1.26 energy.
    assert!(
        gained < paid_by_start + num(1.26) / heal_price(),
        "{gained:?}"
    );
    assert!(energy(&w, shuttle) < heal_rate() * heal_price());
    assert!(w.entities[&shuttle].order_queue.is_empty());
    let kept = hp(&w, bot);
    step(&mut w);
    assert_eq!(hp(&w, bot), kept, "the bot keeps the life");
}

/// Test 3. A heal stops on full without over-filling, ends `Full`, and the queue advances to
/// the order queued behind it.
#[test]
fn heal_stops_on_full_and_the_queue_advances() {
    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 21.5, 20.0);
    set_energy(&mut w, shuttle, 50.0);
    let max = w.entities[&bot].max_hp;
    w.entities.get_mut(&bot).expect("spawned").hp = max - num(1.0);
    let heal = UnitOrder::CastAbility {
        ability_index: ability(&w, shuttle, "Heal"),
        target_pos: None,
        target_entity: Some(bot),
    };
    let moved = UnitOrder::Move {
        target: at(30.0, 30.0),
    };
    // The cast and the order queued behind it arrive together; the end is read from the next
    // tick on, so the commit lands no earlier than that tick's upkeep.
    w.entities.get_mut(&shuttle).expect("spawned").heading = sim_types::SimAngle::ZERO;
    step_with(
        &mut w,
        vec![
            command(BLUE, &[shuttle], heal, false),
            command(BLUE, &[shuttle], moved, true),
        ],
    );
    let end = if let Some(record) = w.heal_ends().iter().find(|r| r.caster == shuttle) {
        record.end
    } else {
        run_to_end(&mut w, shuttle, 50)
    };
    assert_eq!(end, HealEnd::Full);
    assert_eq!(hp(&w, bot), max);
    assert!(matches!(
        w.entities[&shuttle].order_queue.front(),
        Some(UnitOrder::Move { .. })
    ));
}

/// Test 4. Heal refuses a structure, a Mechanical-only unit, an enemy, itself and a unit at full
/// life (V-3); it accepts a damaged own Biological unit.
#[test]
fn heal_admits_only_damaged_own_biological_units() {
    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    set_energy(&mut w, shuttle, 50.0);
    let index = ability(&w, shuttle, "Heal");
    let bot = spawn(&mut w, "pulse_bot", BLUE, 22.0, 20.0);
    let full = spawn(&mut w, "pulse_bot", BLUE, 22.0, 22.0);
    let enemy = spawn(&mut w, "pulse_bot", RED, 22.0, 18.0);
    let mech = spawn(&mut w, "colossus_mech", BLUE, 16.0, 20.0);
    let dome = structure(&mut w, "capacitor_dome", BLUE, 24, 24);
    for id in [bot, enemy, mech, dome, shuttle] {
        let max = w.entities[&id].max_hp;
        w.entities.get_mut(&id).expect("spawned").hp = max - num(10.0);
    }
    step(&mut w);
    let accepts =
        |w: &SimWorld, target| w.would_accept_cast_order(shuttle, index, None, Some(target));
    assert!(accepts(&w, bot), "a damaged own Biological unit");
    assert!(!accepts(&w, full), "a unit at full life (V-3)");
    assert!(!accepts(&w, enemy), "an enemy");
    assert!(!accepts(&w, mech), "a Mechanical-only unit");
    assert!(!accepts(&w, dome), "a structure");
    assert!(!accepts(&w, shuttle), "itself");
}

/// Test 5 (V-1, Q0232 U-72 (a)). A healed bot carried out of reach pauses the restore (beyond
/// 4 + 1 edge to edge) without ending it; the shuttle follows and restoring resumes in reach.
#[test]
fn heal_follows_a_target_that_leaves_reach() {
    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 21.5, 20.0);
    set_energy(&mut w, shuttle, 200.0);
    set_hp(&mut w, bot, 5.0);
    cast(&mut w, &[shuttle], "Heal", bot);
    assert!(heals_within(&mut w, shuttle, 20));
    step(&mut w);
    // Carry the bot 9 world units away: its edge is beyond 4 + 1 of the shuttle's.
    w.entities.get_mut(&bot).expect("spawned").position = at(30.0, 20.0);
    let before = hp(&w, bot);
    step(&mut w);
    assert_eq!(hp(&w, bot), before, "nothing restored out of reach");
    assert_eq!(
        healing_target(&w, shuttle),
        Some(bot),
        "the healing goes on"
    );
    let mut resumed = false;
    for _ in 0..200 {
        let before = hp(&w, bot);
        step(&mut w);
        assert!(w.heal_ends().is_empty(), "{:?}", w.heal_ends());
        if hp(&w, bot) > before {
            resumed = true;
            break;
        }
    }
    assert!(resumed, "the shuttle walked back into reach and restored");
    let radius = |id: EntityId| {
        w.catalog
            .get(w.entities[&id].unit_type_id)
            .expect("registered")
            .collision_radius
    };
    let edge = w.entities[&shuttle]
        .position
        .distance(w.entities[&bot].position)
        - radius(shuttle)
        - radius(bot);
    assert!(edge <= num(5.0) + num(0.2), "{edge:?}");
}

/// Test 6 (Q0232 U-70 (a)). An idle shuttle with Heal on and at least 5 energy heals the
/// lowest-life-fraction Biological unit within 6 within 8 ticks; with the switch off, with 4
/// energy, or while moving, it does not.
#[test]
fn autocast_heal_takes_the_lowest_life_fraction() {
    let setup = |energy_points: f64| {
        let mut w = world();
        let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
        let low = spawn(&mut w, "pulse_bot", BLUE, 24.0, 20.0);
        let near = spawn(&mut w, "pulse_bot", BLUE, 21.5, 20.0);
        let far = spawn(&mut w, "pulse_bot", BLUE, 40.0, 20.0);
        set_hp(&mut w, low, 10.0);
        set_hp(&mut w, near, 30.0);
        set_hp(&mut w, far, 1.0);
        set_energy(&mut w, shuttle, energy_points);
        (w, shuttle, low)
    };
    let (mut w, shuttle, low) = setup(50.0);
    assert!(
        w.entities[&shuttle].autocast().is_on(0),
        "Heal is on at creation"
    );
    assert_eq!(
        casts_within(&mut w, shuttle, 8),
        Some(low),
        "found within the period"
    );
    assert!(heals_within(&mut w, shuttle, 40), "and healed");
    assert_eq!(healing_target(&w, shuttle), Some(low));

    let (mut w, shuttle, _) = setup(50.0);
    switch(&mut w, shuttle, "Heal", false);
    assert_eq!(casts_within(&mut w, shuttle, 24), None, "switched off");

    let (mut w, shuttle, _) = setup(4.0);
    // The regeneration of 24 ticks (0.756) keeps it below 5.
    assert_eq!(casts_within(&mut w, shuttle, 24), None, "under 5 energy");

    let (mut w, shuttle, _) = setup(50.0);
    let moved = UnitOrder::Move {
        target: at(20.0, 60.0),
    };
    step_with(&mut w, vec![command(BLUE, &[shuttle], moved, false)]);
    assert_eq!(casts_within(&mut w, shuttle, 24), None, "moving");
}

/// Repair's numbers on the Thor analogue (plan §2.3): life per tick per repairer, and minerals
/// and gas per point.
fn thor_rates(w: &SimWorld, thor: EntityId) -> (SimScalar, [SimScalar; 2]) {
    let arch = w
        .catalog
        .get(w.entities[&thor].unit_type_id)
        .expect("registered");
    let ticks = SimScalar::from_i32(i32::try_from(arch.build_time_ticks).expect("small"));
    let rate = arch.max_hp / ticks;
    let quarter = num(0.25);
    let price = |cost: u32| {
        quarter * SimScalar::from_i32(i32::try_from(cost).expect("small")) / arch.max_hp
    };
    (rate, [price(arch.mineral_cost), price(arch.gas_cost)])
}

fn bank(w: &SimWorld, owner: u8) -> [u32; 2] {
    let resources = w.player_resources.get(PlayerId(owner)).expect("a player");
    [resources.minerals, resources.gas]
}

fn set_bank(w: &mut SimWorld, owner: u8, minerals: u32, gas: u32) {
    let resources = w
        .player_resources
        .get_mut(PlayerId(owner))
        .expect("a player");
    resources.minerals = minerals;
    resources.gas = gas;
}

/// Test 7. Two Welder Drones repairing a Thor analogue at 100 life each restore 400 ÷ 1,071 per
/// tick; when the Thor is full (300 points) the owner has paid at most 300 × 0.1875 = 56.25
/// minerals and 300 × 0.125 = 37.5 gas, and less by under one unit per repairer (U-69 (a)).
#[test]
fn repair_restores_at_the_build_rate_for_a_quarter_of_the_cost() {
    let mut w = world();
    let thor = spawn(&mut w, "colossus_mech", BLUE, 20.0, 20.0);
    let left = spawn(&mut w, "welder_drone", BLUE, 18.5, 20.0);
    let right = spawn(&mut w, "welder_drone", BLUE, 21.5, 20.0);
    set_hp(&mut w, thor, 100.0);
    set_bank(&mut w, BLUE, 1000, 1000);
    let (rate, price) = thor_rates(&w, thor);
    cast(&mut w, &[left, right], "Repair", thor);
    let start_bank = bank(&w, BLUE);
    let start_hp = hp(&w, thor);
    let mut both = false;
    for _ in 0..2000 {
        let before = hp(&w, thor);
        step(&mut w);
        let delta = hp(&w, thor) - before;
        if delta == rate + rate {
            both = true;
        }
        assert!(delta <= rate + rate, "{delta:?}");
        if hp(&w, thor) == w.entities[&thor].max_hp {
            break;
        }
    }
    assert!(both, "both drones restored at the build rate on one tick");
    assert_eq!(hp(&w, thor), w.entities[&thor].max_hp);
    let restored = hp(&w, thor) - start_hp;
    let paid = [
        start_bank[0] - bank(&w, BLUE)[0],
        start_bank[1] - bank(&w, BLUE)[1],
    ];
    for (resource, (&paid, &price)) in paid.iter().zip(&price).enumerate() {
        let owed = restored * price;
        let paid = SimScalar::from_i32(i32::try_from(paid).expect("small"));
        assert!(paid <= owed, "resource {resource}: {paid:?} > {owed:?}");
        assert!(
            paid > owed - SimScalar::from_i32(2),
            "resource {resource}: {paid:?} vs {owed:?}"
        );
    }
    let ends: Vec<_> = w.heal_ends().iter().map(|r| r.end).collect();
    assert!(ends.iter().all(|end| *end == HealEnd::Full), "{ends:?}");
}

/// Test 8. With 2 minerals a repair ends `Unaffordable`; the bank never pays more than it holds.
/// It restores at most (2 + 1) ÷ 0.1875 points: the 2 whole minerals paid, plus the running cost
/// under one mineral that U-69 (a) drops when the repair ends (the plan's "2 ÷ 0.1875 + one tick"
/// left that remainder out; restated in its As built).
#[test]
fn repair_stops_when_the_bank_cannot_pay() {
    let mut w = world();
    let thor = spawn(&mut w, "colossus_mech", BLUE, 20.0, 20.0);
    let drone = spawn(&mut w, "welder_drone", BLUE, 21.5, 20.0);
    set_hp(&mut w, thor, 100.0);
    set_bank(&mut w, BLUE, 2, 1000);
    let (rate, price) = thor_rates(&w, thor);
    let start = hp(&w, thor);
    cast(&mut w, &[drone], "Repair", thor);
    let end = run_to_end(&mut w, drone, 2000);
    assert_eq!(end, HealEnd::Unaffordable);
    let restored = hp(&w, thor) - start;
    assert!(restored <= num(3.0) / price[0], "{restored:?}");
    assert!(restored >= num(2.0) / price[0] - rate, "{restored:?}");
    assert!(restored > SimScalar::ZERO);
    assert_eq!(bank(&w, BLUE)[0], 0, "both minerals paid, no more");
}

/// Test 9. A drone repairs a completed own structure and another Welder Drone (Mechanical), not
/// a Pulse Bot, not a structure under construction, not an enemy.
#[test]
fn repair_admits_own_completed_mechanical_targets() {
    let mut w = world();
    let drone = spawn(&mut w, "welder_drone", BLUE, 20.0, 20.0);
    let index = ability(&w, drone, "Repair");
    let dome = structure(&mut w, "capacitor_dome", BLUE, 24, 24);
    // A structure that provides no supply, so an unfinished one keeps the supply ledger valid.
    let building = structure(&mut w, "assembly_bay_dome", BLUE, 30, 24);
    let other = spawn(&mut w, "welder_drone", BLUE, 22.0, 18.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 22.0, 22.0);
    let enemy = spawn(&mut w, "welder_drone", RED, 18.0, 18.0);
    for id in [dome, building, other, bot, enemy] {
        let max = w.entities[&id].max_hp;
        w.entities.get_mut(&id).expect("spawned").hp = max - num(10.0);
    }
    w.entities.get_mut(&building).expect("spawned").is_completed = false;
    step(&mut w);
    let accepts =
        |w: &SimWorld, target| w.would_accept_cast_order(drone, index, None, Some(target));
    assert!(accepts(&w, dome), "a completed own structure");
    assert!(accepts(&w, other), "another Welder Drone");
    assert!(!accepts(&w, bot), "a Biological-only unit");
    assert!(!accepts(&w, building), "a structure under construction");
    assert!(!accepts(&w, enemy), "an enemy");
}

/// Test 10. Auto-Repair is off at creation; switched on, an idle drone repairs a damaged
/// structure within 7 by itself; a drone carrying out an order (a move) does not.
#[test]
fn auto_repair_is_off_at_creation_and_repairs_when_on() {
    let setup = || {
        let mut w = world();
        let drone = spawn(&mut w, "welder_drone", BLUE, 20.0, 20.0);
        let dome = structure(&mut w, "capacitor_dome", BLUE, 24, 20);
        let max = w.entities[&dome].max_hp;
        w.entities.get_mut(&dome).expect("spawned").hp = max - num(50.0);
        (w, drone, dome)
    };
    let (mut w, drone, dome) = setup();
    assert!(!w.entities[&drone].autocast().is_on(0), "off at creation");
    assert_eq!(casts_within(&mut w, drone, 24), None, "no repair while off");
    switch(&mut w, drone, "Repair", true);
    assert_eq!(
        casts_within(&mut w, drone, 8),
        Some(dome),
        "found within the period"
    );
    assert!(heals_within(&mut w, drone, 60), "and repaired on contact");
    assert_eq!(healing_target(&w, drone), Some(dome));

    let (mut w, drone, _) = setup();
    switch(&mut w, drone, "Repair", true);
    let moved = UnitOrder::Move {
        target: at(20.0, 60.0),
    };
    step_with(&mut w, vec![command(BLUE, &[drone], moved, false)]);
    assert_eq!(casts_within(&mut w, drone, 24), None, "a moving drone");
}

/// Plan §10, D-10 and Amendment 1: while a healer restores in reach of its target its snapshot
/// reports the `Attack` state exactly when its archetype publishes `Attack`: the Welder Drone's
/// welding arc and, since Q0238 (b), the Repair Shuttle's nanite healing beam (its atlas now
/// authors Attack). No beam is drawn in code. The view names the target either way.
#[test]
fn a_restoring_healer_shows_its_attack_state() {
    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 21.5, 20.0);
    let drone = spawn(&mut w, "welder_drone", BLUE, 30.0, 20.0);
    let walker = spawn(&mut w, "welder_drone", BLUE, 31.0, 20.0);
    set_energy(&mut w, shuttle, 200.0);
    set_hp(&mut w, bot, 5.0);
    set_hp(&mut w, walker, 5.0);
    cast(&mut w, &[shuttle], "Heal", bot);
    cast(&mut w, &[drone], "Repair", walker);
    assert!(heals_within(&mut w, shuttle, 20));
    assert!(heals_within(&mut w, drone, 20));
    let tick = Tick(w.current_tick);
    let snapshot = w.step(&TickBundle {
        tick,
        commands: Vec::new(),
        state_checksum: None,
    });
    let anim = |id: EntityId| {
        snapshot
            .bubbles
            .iter()
            .find(|bubble| bubble.entity_id == id)
            .map(|bubble| bubble.anim_state)
    };
    assert_eq!(
        anim(drone),
        Some(sim_types::AnimState::Attack),
        "a welding arc"
    );
    assert_eq!(
        anim(shuttle),
        Some(sim_types::AnimState::Attack),
        "a nanite healing beam (Q0238 (b))"
    );
    // The published-actions rule lives in `asset_baker` (gate-boundary WP-P1); the gate it reads
    // for `Attack` is `sim_core`'s own, so the shown state is checked against it.
    let shuttle_archetype = w
        .catalog
        .get(w.entities[&shuttle].unit_type_id)
        .expect("registered");
    assert!(
        shuttle_archetype.can_ever_show_attack(),
        "Attack is published for the shuttle"
    );
    let mut view = sim_types::PlayerView::default();
    w.write_player_view(PlayerId(BLUE), &mut view);
    assert_eq!(
        view.healing(shuttle).map(|healing| healing.target),
        Some(bot)
    );
    assert_eq!(
        view.healing(drone).map(|healing| healing.target),
        Some(walker)
    );
}

/// Plan §7.2, battle 52 (`52_welders_repair_thor`): on every matrix seed the Thor analogue never
/// drops below 85 % of its life, and the owner pays 0.1875 minerals and 0.125 gas per point
/// restored, within one unit per repairer. The points restored are measured independently of
/// the payment: a tick on which the Thor took no damage (`ticks_since_last_damage` above 0)
/// counts its whole life gain as restored, so the measure is a lower bound, and a damaged tick
/// can hide at most four repairers' rate.
#[test]
fn battle_52_keeps_the_thor_above_85_percent_and_pays_per_point() {
    use sim_fixtures::matchup::{BattleRun, Matrix, MATRIX_RON};
    let matrix = Matrix::from_ron_str(MATRIX_RON).expect("the shipped matrix parses");
    let battle = matrix.battle("52_welders_repair_thor").expect("battle 52");
    for &seed in &matrix.seeds {
        let mut run = BattleRun::new(
            battle,
            sim_fixtures::shipped_catalogs(),
            seed,
            matrix.jitter_for(seed),
        )
        .expect("the battle sets up");
        let thor = run.blue[0];
        let repairers = u32::try_from(run.blue.len() - 1).expect("few");
        let (rate, price) = thor_rates(&run.world, thor);
        let floor = run.world.entities[&thor].max_hp * num(0.85);
        let start_bank = bank(&run.world, BLUE);
        let (mut measured, mut damaged_ticks) = (SimScalar::ZERO, 0_i32);
        while !run.is_finished() {
            let before = run.world.entities[&thor].hp;
            assert!(run.step().is_empty(), "seed {seed}: no diagnostic");
            let thor_now = &run.world.entities[&thor];
            assert!(thor_now.hp >= floor, "seed {seed}: {:?}", thor_now.hp);
            if thor_now.ticks_since_last_damage > 0 {
                measured += (thor_now.hp - before).max(SimScalar::ZERO);
            } else {
                damaged_ticks += 1;
            }
        }
        let hidden = rate * SimScalar::from_i32(4 * damaged_ticks);
        let paid = [
            start_bank[0] - bank(&run.world, BLUE)[0],
            start_bank[1] - bank(&run.world, BLUE)[1],
        ];
        let slack = SimScalar::from_i32(i32::try_from(repairers).expect("few"));
        for (resource, (&paid, &price)) in paid.iter().zip(&price).enumerate() {
            let paid = SimScalar::from_i32(i32::try_from(paid).expect("small"));
            assert!(
                paid >= measured * price - slack,
                "seed {seed}, resource {resource}: {paid:?} for {measured:?} points"
            );
            assert!(
                paid <= (measured + hidden) * price,
                "seed {seed}, resource {resource}: {paid:?} for {measured:?} + {hidden:?}"
            );
        }
    }
}

/// Owner rule "Hold Position never moves" (plan As built): a Welder Drone holding position with
/// Auto-Repair on repairs a damaged structure it touches without moving, paying as it goes (its
/// running cost is not reset by its hold), and its repair ends `OutOfReach`, with the drone still
/// in place, when the structure is out of its reach; a holding Repair Shuttle does not follow a
/// patient that leaves.
#[test]
fn a_holding_healer_heals_in_place_and_never_follows() {
    let mut w = world();
    let dome = structure(&mut w, "capacitor_dome", BLUE, 24, 20);
    // The dome covers cells 24 and 25; the drone stands against its west face.
    let drone = spawn(&mut w, "welder_drone", BLUE, 23.4, 21.0);
    let max = w.entities[&dome].max_hp;
    w.entities.get_mut(&dome).expect("spawned").hp = max - num(200.0);
    set_bank(&mut w, BLUE, 1000, 1000);
    step_with(
        &mut w,
        vec![command(BLUE, &[drone], UnitOrder::HoldPosition, false)],
    );
    switch(&mut w, drone, "Repair", true);
    assert!(heals_within(&mut w, drone, 16), "it repairs in reach");
    let spot = w.entities[&drone].position;
    let start = bank(&w, BLUE);
    for _ in 0..200 {
        step(&mut w);
        assert_eq!(
            w.entities[&drone].position, spot,
            "a holding drone never moves"
        );
    }
    assert!(
        bank(&w, BLUE)[0] < start[0],
        "the repair is paid as it goes"
    );
    assert!(hp(&w, dome) > max - num(200.0));

    let mut w = world();
    let shuttle = spawn(&mut w, "repair_shuttle", BLUE, 20.0, 20.0);
    let bot = spawn(&mut w, "pulse_bot", BLUE, 22.0, 20.0);
    set_hp(&mut w, bot, 10.0);
    step_with(
        &mut w,
        vec![command(BLUE, &[shuttle], UnitOrder::HoldPosition, false)],
    );
    assert!(heals_within(&mut w, shuttle, 16), "it heals in reach");
    let spot = w.entities[&shuttle].position;
    w.entities.get_mut(&bot).expect("spawned").position = at(34.0, 20.0);
    let end = run_to_end(&mut w, shuttle, 4);
    assert_eq!(end, HealEnd::OutOfReach);
    for _ in 0..20 {
        step(&mut w);
    }
    assert!(
        w.entities[&shuttle].position.distance(spot) < num(0.5),
        "the shuttle glides to rest where it stood, it does not follow"
    );
    assert!(matches!(
        w.entities[&shuttle].order_queue.front(),
        Some(UnitOrder::HoldPosition)
    ));
}

/// A flat world cut in two by a wall of rock along x = 30, and a drone, a move and a damaged
/// friend behind the wall: the friend 4 units from the drone's way north.
fn walled_repair() -> (SimWorld, EntityId, EntityId) {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    for y in 0..64 {
        for x in 30..32 {
            map.cell_mut(x, y).expect("on the map").flags = sim_map::CellFlags::empty();
        }
    }
    let mut w = sim_fixtures::world(map, 11);
    let drone = spawn(&mut w, "welder_drone", BLUE, 28.0, 10.0);
    let friend = spawn(&mut w, "welder_drone", BLUE, 34.0, 20.0);
    set_hp(&mut w, friend, 10.0);
    (w, drone, friend)
}

/// A repair ordered on a unit out of every reach ends at the nearest reachable point, and the
/// order queued behind it runs.
#[test]
fn a_cast_on_an_unreachable_target_ends_and_the_queued_move_runs() {
    let (mut w, drone, friend) = walled_repair();
    cast(&mut w, &[drone], "Repair", friend);
    let away = UnitOrder::Move {
        target: at(10.0, 40.0),
    };
    step_with(&mut w, vec![command(BLUE, &[drone], away, true)]);
    for _ in 0..500 {
        step(&mut w);
    }
    let end = w.entities[&drone].position;
    assert!((end - at(10.0, 40.0)).length() < SimScalar::ONE, "{end:?}");
}

/// Auto-Repair picks a damaged friend behind the wall; the attack-move goes on past it.
#[test]
fn auto_repair_of_an_unreachable_friend_does_not_strand_an_attack_mover() {
    let (mut w, drone, _) = walled_repair();
    switch(&mut w, drone, "Repair", true);
    let past = UnitOrder::AttackMove {
        target: at(28.0, 50.0),
    };
    step_with(&mut w, vec![command(BLUE, &[drone], past, false)]);
    for _ in 0..750 {
        step(&mut w);
    }
    let end = w.entities[&drone].position;
    assert!((end - at(28.0, 50.0)).length() < SimScalar::ONE, "{end:?}");
}

// ---- Recharge (B-385) ----

/// The shield points Recharge restores a tick: 36 per Normal second (`voidmulti`
/// EffectData:624-639) x 1.4 / 25.
fn recharge_rate() -> SimScalar {
    num(2.016)
}

/// A world with a Harmonic Recharge Dome on cells (30, 30) to (31, 31), beside a Psi Pylon Dome
/// that powers it, its autocast on or off and its energy 50; the dome and the pylon.
fn recharge(on: bool) -> (SimWorld, EntityId, EntityId) {
    let mut w = world();
    let pylon = structure(&mut w, "psi_pylon_dome", BLUE, 27, 30);
    let dome = structure(&mut w, "harmonic_recharge_dome", BLUE, 30, 30);
    if !on {
        switch(&mut w, dome, "Recharge", false);
    }
    step(&mut w);
    assert!(!w.is_unpowered(dome));
    set_energy(&mut w, dome, 50.0);
    (w, dome, pylon)
}

fn shields(w: &SimWorld, id: EntityId) -> SimScalar {
    w.entities[&id].shields
}

/// Sets `unit`'s shields, as if it had just been hit: no regeneration of its own for a while.
fn hit_shields(w: &mut SimWorld, unit: EntityId, left: f64) {
    let entity = w.entities.get_mut(&unit).expect("spawned");
    entity.shields = num(left);
    entity.ticks_since_last_damage = 0;
}

/// A dome restores shields at its rate for its energy, by itself, and never life; it stops on a
/// full target.
#[test]
fn a_dome_recharges_shields_by_itself_and_never_life() {
    let (mut w, dome, _) = recharge(true);
    let friend = spawn(&mut w, "void_goliath", BLUE, 35.0, 31.0);
    let max = w
        .catalog
        .get(w.entities[&friend].unit_type_id)
        .expect("registered")
        .max_shields;
    set_hp(&mut w, friend, 50.0);
    step(&mut w);
    for _ in 0..20 {
        step(&mut w);
    }
    assert_eq!(
        healing_target(&w, dome),
        None,
        "hurt, but its shields are full"
    );

    hit_shields(&mut w, friend, 10.0);
    assert!(heals_within(&mut w, dome, 9), "the dome starts by itself");
    let (before, paid_from) = (shields(&w, friend), energy(&w, dome));
    step(&mut w);
    assert_eq!(shields(&w, friend) - before, recharge_rate());
    let regen = w
        .catalog
        .get(w.entities[&dome].unit_type_id)
        .expect("registered")
        .energy_regen_per_tick;
    let paid = paid_from + regen - energy(&w, dome);
    assert!(
        (paid - recharge_rate() * num(0.33)).abs() < num(0.0001),
        "paid {paid:?}"
    );
    assert_eq!(run_to_end(&mut w, dome, 200), HealEnd::Full);
    assert_eq!(shields(&w, friend), max);
    assert_eq!(hp(&w, friend), num(50.0), "life is never restored");
}

/// The dome stops when its energy runs out, and starts by itself again only from 10 energy.
#[test]
fn a_dome_without_energy_stops_and_waits_for_ten() {
    let (mut w, dome, _) = recharge(true);
    let friend = spawn(&mut w, "void_goliath", BLUE, 35.0, 31.0);
    hit_shields(&mut w, friend, 0.0);
    set_energy(&mut w, dome, 11.0);
    assert!(heals_within(&mut w, dome, 9));
    assert_eq!(run_to_end(&mut w, dome, 200), HealEnd::OutOfEnergy);
    let given = shields(&w, friend);
    // 11 energy at 0.33 a point, and what regenerates meanwhile.
    assert!(given > num(33.0) && given < num(37.0), "{given:?}");
    for _ in 0..40 {
        step(&mut w);
        assert_eq!(healing_target(&w, dome), None, "below 10 energy");
    }
    set_energy(&mut w, dome, 10.0);
    hit_shields(&mut w, friend, 0.0);
    assert!(heals_within(&mut w, dome, 9));
}

/// By an order the dome takes any own completed building or unit in reach; it refuses an enemy, a
/// full or shieldless one, itself, and one out of its range, and never walks. By itself it passes
/// over a building that cannot shoot.
#[test]
fn a_dome_recharges_only_what_it_may() {
    let (mut w, dome, pylon) = recharge(true);
    let far = spawn(&mut w, "void_goliath", BLUE, 41.0, 31.0);
    let foe = spawn(&mut w, "void_goliath", RED, 33.5, 35.5);
    let shieldless = spawn(&mut w, "pulse_bot", BLUE, 31.0, 35.0);
    let full = spawn(&mut w, "void_goliath", BLUE, 35.0, 28.0);
    w.entities.get_mut(&foe).expect("spawned").is_immobile = true;
    set_hp(&mut w, shieldless, 10.0);
    for id in [far, foe, pylon, dome] {
        hit_shields(&mut w, id, 1.0);
    }
    for _ in 0..16 {
        step(&mut w);
        assert_eq!(
            healing_target(&w, dome),
            None,
            "nothing to start on by itself"
        );
    }
    for refused in [far, foe, shieldless, full, dome] {
        cast(&mut w, &[dome], "Recharge", refused);
        assert_eq!(healing_target(&w, dome), None);
        assert!(w.entities[&dome].order_queue.is_empty(), "no order is kept");
    }
    cast(&mut w, &[dome], "Recharge", pylon);
    assert_eq!(healing_target(&w, dome), Some(pylon));
    let before = shields(&w, pylon);
    step(&mut w);
    assert!(shields(&w, pylon) > before);
}

/// The dome chooses the lowest shield fraction, not the lowest life, then the nearest; an order
/// turns it to another target at once, even a queued one, and a target that leaves is let go.
#[test]
fn a_dome_chooses_the_lowest_shields_and_obeys_an_order() {
    let (mut w, dome, _) = recharge(false);
    let near = spawn(&mut w, "void_goliath", BLUE, 34.0, 31.0);
    let low = spawn(&mut w, "void_goliath", BLUE, 31.0, 36.0);
    hit_shields(&mut w, near, 50.0);
    set_hp(&mut w, near, 5.0);
    hit_shields(&mut w, low, 5.0);
    switch(&mut w, dome, "Recharge", true);
    assert!(heals_within(&mut w, dome, 9));
    assert_eq!(healing_target(&w, dome), Some(low));

    let order = UnitOrder::CastAbility {
        ability_index: ability(&w, dome, "Recharge"),
        target_pos: None,
        target_entity: Some(near),
    };
    step_with(&mut w, vec![command(BLUE, &[dome], order, true)]);
    assert_eq!(healing_target(&w, dome), Some(near));

    w.entities.get_mut(&near).expect("spawned").position = at(50.0, 50.0);
    switch(&mut w, dome, "Recharge", false);
    let end = w.heal_ends().first().map(|record| record.end);
    assert_eq!(end, Some(HealEnd::OutOfReach));
    assert_eq!(healing_target(&w, dome), None);
}

/// Without power the dome neither goes on, nor starts, nor obeys.
#[test]
fn an_unpowered_dome_recharges_nothing() {
    let (mut w, dome, pylon) = recharge(true);
    let friend = spawn(&mut w, "void_goliath", BLUE, 35.0, 31.0);
    hit_shields(&mut w, friend, 1.0);
    assert!(heals_within(&mut w, dome, 9));
    set_hp(&mut w, pylon, 0.0);
    for _ in 0..3 {
        step(&mut w);
    }
    assert!(w.is_unpowered(dome));
    let left = shields(&w, friend);
    for _ in 0..16 {
        step(&mut w);
        assert_eq!(healing_target(&w, dome), None);
    }
    cast(&mut w, &[dome], "Recharge", friend);
    assert_eq!(healing_target(&w, dome), None);
    assert_eq!(shields(&w, friend), left);
}

/// The frame carries the dome's beam to its target while it restores, and no longer.
#[test]
fn a_recharging_dome_publishes_its_beam() {
    let (mut w, dome, _) = recharge(true);
    let friend = spawn(&mut w, "void_goliath", BLUE, 35.0, 31.0);
    assert_eq!(w.build_render_snapshot().links, Vec::new());
    hit_shields(&mut w, friend, 60.0);
    assert!(heals_within(&mut w, dome, 9));
    let links = w.build_render_snapshot().links;
    assert_eq!(links.len(), 1);
    assert_eq!((links[0].from, links[0].to), (dome, friend));
    run_to_end(&mut w, dome, 200);
    assert_eq!(w.build_render_snapshot().links, Vec::new());
}
