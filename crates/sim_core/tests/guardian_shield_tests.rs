//! # Integration Test: Guardian Shield, the first aura on a moving unit
//!
//! The shipped Sentry analogue's Guardian Shield, played through `SimWorld::step` against the
//! `StarCraft` II 5.0.14 rules cited in `ability_effects.ron` and `statuses.ron`: for 75 energy an
//! aura on the caster searches 36 times, on `round_half_up(k × 8.928571)` ticks for k = 1 … 36, for
//! its player's units (never a structure) whose edge lies within 4.5. A unit found carries
//! `guardian_shield` for 10.71 ticks after each search, under which every ranged weapon strike
//! deals 2 less: after the barrier, before shields and armour, never below 0.5. Melee strikes,
//! round splash and spells are unchanged, a second shield adds nothing, and the aura moves with
//! its caster and ends with it.
//!
//! The tests read the shipped catalog, so a data edit that breaks a rule fails here. Units are
//! named by slug in this test only (charter §3.3 governs production code). Each damage property
//! compares the first loss in a world with the shield against the same loss in a world without it.

#![allow(clippy::expect_used, clippy::panic)]

use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, RenderSnapshot, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The caster, its ability and the status its searches apply, in the shipped catalog.
const CASTER: &str = "prism_weaver";
const SHIELD: &str = "Guardian Shield";
const STATUS: &str = "guardian_shield";

/// Searches of one aura, and the ticks after the last at which its status is gone: 10.71 elapsed,
/// so the 11th.
const SEARCHES: u32 = 36;
const LINGER: u32 = 11;

/// The tick of search `k`, counted from the cast: `round_half_up(k × 8.928571)`.
fn search_tick(k: u32) -> u32 {
    (k * 8_928_571 + 500_000) / 1_000_000
}

fn world() -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    sim_fixtures::world(map, 0x5E_4712)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn n(value: i32) -> SimScalar {
    SimScalar::from_i32(value)
}

fn order(world: &mut SimWorld, id: EntityId, order: UnitOrder) {
    world
        .entities
        .get_mut(&id)
        .expect("alive")
        .issue_order(order, false)
        .expect("order admitted");
}

/// Spawns the shipped unit `slug` for `owner` at `(x, y)` holding position.
fn held(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    let id = world
        .spawn_unit(kind, owner, at(x, y))
        .expect("invariant: a free spot");
    order(world, id, UnitOrder::HoldPosition);
    id
}

/// Spawns a blue caster with `energy`, holding position.
fn caster(world: &mut SimWorld, x: f32, y: f32, energy: i32) -> EntityId {
    let id = held(world, CASTER, BLUE, x, y);
    world.entities.get_mut(&id).expect("spawned").energy = n(energy);
    id
}

fn ability_index(world: &SimWorld, id: EntityId, name: &str) -> u8 {
    let kind = world.entities[&id].unit_type_id;
    let arch = world.catalog.get(kind).expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == name)
        .expect("the caster has the ability");
    u8::try_from(index).expect("few abilities")
}

/// Casts the shield by `id` now; whether it was admitted.
fn cast(world: &mut SimWorld, id: EntityId) -> bool {
    let index = ability_index(world, id, SHIELD);
    world.execute_ability(id, index, None, None)
}

/// Steps one tick with `commands`; panics on a diagnostic.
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

fn steps(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step_with(world, Vec::new());
    }
}

/// The player's command to cast the shield, given to all of `ids`.
fn cast_command(world: &SimWorld, ids: &[EntityId]) -> PlayerCommand {
    PlayerCommand {
        player_id: BLUE,
        entities: ids.to_vec(),
        order: UnitOrder::CastAbility {
            ability_index: ability_index(world, ids[0], SHIELD),
            target_pos: None,
            target_entity: None,
        },
        queue: false,
    }
}

/// Whether `id` carries the shield's status.
fn shielded(world: &SimWorld, id: EntityId) -> bool {
    let status = world
        .catalog
        .spells()
        .status_id(STATUS)
        .expect("a shipped status");
    world.effects().has_status(id, status)
}

/// Life plus shields of `id`.
fn vitals(world: &SimWorld, id: EntityId) -> SimScalar {
    world
        .entities
        .get(&id)
        .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
}

/// What each of `struck` loses in the first tick any of them loses anything after `attacker`, a red
/// unit of `slug` at `(24, 24 + dy)`, attacks the first of them. With `casters` above 0, that many
/// blue casters stand west of the scene with their shields up around every unit of `struck`.
fn first_losses(
    casters: u8,
    struck: &[(&str, f32, f32)],
    (slug, dy): (&str, f32),
    prepare: impl Fn(&mut SimWorld, EntityId),
) -> Vec<SimScalar> {
    let mut world = world();
    let sentries: Vec<_> = (0..2_u8)
        .map(|k| caster(&mut world, 21.0, 23.0 + 2.0 * f32::from(k), 200))
        .collect();
    let units: Vec<_> = struck
        .iter()
        .map(|&(slug, x, y)| held(&mut world, slug, BLUE, x, y))
        .collect();
    for sentry in &sentries[..usize::from(casters)] {
        assert!(cast(&mut world, *sentry));
    }
    steps(&mut world, search_tick(1));
    let attacker = held(&mut world, slug, RED, 24.0, 24.0 + dy);
    prepare(&mut world, units[0]);
    order(&mut world, attacker, UnitOrder::attack(units[0]));
    for _ in 0..150 {
        let before: Vec<_> = units.iter().map(|&id| vitals(&world, id)).collect();
        steps(&mut world, 1);
        let lost: Vec<_> = units
            .iter()
            .zip(before)
            .map(|(&id, before)| before - vitals(&world, id))
            .collect();
        if lost.iter().any(|&loss| loss > SimScalar::ZERO) {
            for &id in &units {
                assert_eq!(shielded(&world, id), casters > 0, "as the scene set it");
            }
            return lost;
        }
    }
    panic!("{slug} strikes nothing within 150 ticks");
}

/// The first loss of one blue unit `target` to a red `attacker` standing `dy` north of it.
fn loss(casters: u8, target: &str, attacker: &str, dy: f32) -> SimScalar {
    first_losses(casters, &[(target, 24.0, 24.0)], (attacker, dy), |_, _| {})[0]
}

/// 75 energy, a cooldown of 321 ticks, 36 searches from the 9th tick on, and the status lingers 11
/// ticks after the last; the caster protects itself.
#[test]
fn the_shield_costs_75_and_searches_36_times() {
    let mut world = world();
    let poor = caster(&mut world, 40.0, 40.0, 74);
    let sentry = caster(&mut world, 20.0, 20.0, 200);
    assert!(!cast(&mut world, poor), "74 energy is not enough");
    steps(&mut world, 1);

    let start = world.current_tick;
    let energy = world.entities[&sentry].energy;
    assert!(cast(&mut world, sentry));
    assert_eq!(world.entities[&sentry].energy, energy - n(75));
    let status = world.catalog.spells().status_id(STATUS).expect("shipped");
    let (mut seen, mut last, mut gone) = (Vec::new(), None, None);
    for _ in 0..search_tick(SEARCHES) + LINGER + 5 {
        steps(&mut world, 1);
        let elapsed = world.current_tick - start;
        if elapsed == 320 {
            assert!(!cast(&mut world, sentry), "still on cooldown");
        }
        let entries = world.effects().statuses_of(sentry);
        let entry = entries.iter().find(|entry| entry.status == status);
        match entry.map(|entry| entry.expires_at) {
            Some(expiry) if Some(expiry) != last => {
                seen.push(elapsed);
                last = Some(expiry);
            }
            None if last.is_some() => {
                gone.get_or_insert(elapsed);
            }
            _ => {}
        }
    }
    let ticks: Vec<_> = (1..=SEARCHES).map(search_tick).collect();
    assert_eq!(seen, ticks, "36 searches at round(k x 8.928571)");
    assert_eq!(gone, Some(search_tick(SEARCHES) + LINGER));
    assert!(world.effects().persistents().is_empty(), "the aura closed");
    assert!(cast(&mut world, sentry), "off cooldown again");
}

/// The caster's player's units on the ground and in the air whose edge lies within 4.5 are
/// shielded; an enemy, a structure and a unit just outside are not.
#[test]
fn own_units_are_found_by_their_edge_and_structures_never() {
    let mut world = world();
    let sentry = caster(&mut world, 20.0, 20.0, 200);
    // The Marine analogue's radius is 0.375, so its centre may stand 4.875 away.
    let near = held(&mut world, "pulse_bot", BLUE, 24.8, 20.0);
    let far = held(&mut world, "pulse_bot", BLUE, 20.0, 24.95);
    let air = held(&mut world, "flying_saucer", BLUE, 18.0, 20.0);
    let enemy = held(&mut world, "grove_larva_egg", RED, 20.0, 18.0);
    let kind = world
        .catalog
        .id_by_slug("psi_pylon_dome")
        .expect("a shipped structure");
    let pylon = world
        .spawn_structure(kind, BLUE, 17, 16)
        .expect("a free site");
    assert!(cast(&mut world, sentry));
    steps(&mut world, search_tick(1));
    assert!(shielded(&world, sentry), "the caster itself");
    assert!(shielded(&world, near), "its edge is inside");
    assert!(!shielded(&world, far), "its edge is outside");
    assert!(shielded(&world, air), "air units too");
    assert!(!shielded(&world, enemy), "never an enemy");
    assert!(!shielded(&world, pylon), "never a structure");
}

/// A ranged hit takes 2 less from hull and from shields alike, once per strike, before armour; a
/// hit that empties the shields is reduced once, not on each part.
#[test]
fn a_ranged_hit_deals_two_less_to_hull_and_shields() {
    assert_eq!(loss(0, "pulse_bot", "pulse_bot", 4.0), n(6), "hull");
    assert_eq!(loss(1, "pulse_bot", "pulse_bot", 4.0), n(4), "hull");
    // The Stalker analogue: shield armour 0, life armour 1.
    assert_eq!(loss(1, "warp_strider", "pulse_bot", 4.0), n(4), "shields");
    let with_shields = |casters, shields| {
        first_losses(
            casters,
            &[("warp_strider", 24.0, 24.0)],
            ("pulse_bot", 4.0),
            |world, id| {
                let unit = world.entities.get_mut(&id).expect("alive");
                unit.shields = n(shields);
                unit.ticks_since_last_damage = 0;
            },
        )[0]
    };
    assert_eq!(with_shields(0, 1), n(1 + 6 - 1 - 1), "1 shield, 1 armour");
    assert_eq!(with_shields(1, 1), n(1 + 4 - 1 - 1), "reduced once");
    assert_eq!(with_shields(1, 0), n(4 - 1), "armour after the reduction");

    // The Colossus analogue's two strikes land together, and each is reduced.
    let plain = loss(0, "stag_behemoth", "tripod_annihilator", 6.0);
    assert_eq!(
        plain - loss(1, "stag_behemoth", "tripod_annihilator", 6.0),
        n(4)
    );
}

/// Two shields over one unit take 2 off a strike, not 4.
#[test]
fn two_shields_do_not_add_up() {
    assert_eq!(loss(2, "pulse_bot", "pulse_bot", 4.0), n(4));
}

/// A melee weapon and a spell are not ranged weapon strikes.
#[test]
fn melee_strikes_and_spells_are_unchanged() {
    let melee = |casters| loss(casters, "stag_behemoth", "psi_grey", 1.6);
    assert_eq!(melee(1), melee(0), "a melee weapon");

    let storm = |shield: bool| {
        let mut world = world();
        world
            .research_upgrade(RED, "psionic_storm")
            .expect("the shipped research exists");
        let sentry = caster(&mut world, 21.0, 24.0, 200);
        let target = held(&mut world, "pulse_bot", BLUE, 24.0, 24.0);
        let templar = held(&mut world, "cerebral_elder", RED, 24.0, 32.0);
        world.entities.get_mut(&templar).expect("spawned").energy = n(200);
        if shield {
            assert!(cast(&mut world, sentry));
        }
        steps(&mut world, search_tick(1));
        assert_eq!(shielded(&world, target), shield);
        let before = vitals(&world, target);
        let index = ability_index(&world, templar, "Psionic Storm");
        assert!(world.execute_ability(templar, index, Some(at(24.0, 24.0)), None));
        before - vitals(&world, target)
    };
    assert_eq!(storm(false), n(10), "the storm's first hit");
    assert_eq!(storm(true), n(10), "a spell");
}

/// Of a round area (the Archon analogue's) only the strike on its target is ranged, the splash
/// beside it is not; a line (the Hellion analogue's) strikes every unit on it with the weapon's
/// own ranged strike.
#[test]
fn round_splash_is_not_ranged_and_a_line_is() {
    let pair = [("pulse_bot", 24.0, 24.0), ("pulse_bot", 24.8, 24.0)];
    let archon = |casters| first_losses(casters, &pair, ("twin_soul_avatar", 3.5), |_, _| {});
    let (plain, shield) = (archon(0), archon(1));
    assert!(plain[1] > SimScalar::ZERO, "the neighbour is splashed");
    assert_eq!(plain[0] - shield[0], n(2), "the target");
    assert_eq!(plain[1], shield[1], "the splash");

    let file = [("pulse_bot", 24.0, 24.0), ("pulse_bot", 24.0, 23.0)];
    let hellion = |casters| first_losses(casters, &file, ("napalm_wheeler", 4.0), |_, _| {});
    let (plain, shield) = (hellion(0), hellion(1));
    assert!(plain[1] > SimScalar::ZERO, "the line reaches behind");
    assert_eq!(plain[0] - shield[0], n(2), "the target");
    assert_eq!(plain[1] - shield[1], n(2), "the unit behind it");
}

/// The aura travels with a walking caster and does not slow it; a unit it leaves behind loses the
/// status 11 ticks after its last search, a unit it reaches gains it, and the published area is
/// where the caster stands.
#[test]
fn the_shield_moves_with_its_caster() {
    let walk = |shield: bool| {
        let mut world = world();
        let sentry = caster(&mut world, 12.0, 20.0, 200);
        let left = held(&mut world, "pulse_bot", BLUE, 12.0, 23.0);
        let ahead = held(&mut world, "pulse_bot", BLUE, 30.0, 23.0);
        order(
            &mut world,
            sentry,
            UnitOrder::Move {
                target: at(30.0, 20.0),
            },
        );
        steps(&mut world, 10);
        if shield {
            assert!(cast(&mut world, sentry));
        }
        steps(&mut world, search_tick(1));
        assert_eq!(shielded(&world, left), shield, "beside it at first");
        assert!(!shielded(&world, ahead));
        if shield {
            let mut frame = RenderSnapshot::default();
            world.write_render_snapshot(&mut frame);
            assert_eq!(frame.areas.len(), 1, "one aura is published");
            let here = world.entities[&sentry].position;
            assert!((frame.areas[0].center[0] - here.x.to_f32()).abs() < 1e-4);
            assert!((frame.areas[0].radius - 4.5).abs() < 1e-4);
        }
        steps(&mut world, 141);
        assert!(!shielded(&world, left), "left behind");
        assert_eq!(shielded(&world, ahead), shield, "reached");
        world.entities[&sentry].position
    };
    assert_eq!(walk(true), walk(false), "the cast never touches the walk");
}

/// The caster's death ends the aura at once; the status runs out within its 11 ticks.
#[test]
fn the_shield_ends_with_its_caster() {
    let mut world = world();
    let sentry = caster(&mut world, 20.0, 20.0, 200);
    let ally = held(&mut world, "pulse_bot", BLUE, 22.0, 20.0);
    assert!(cast(&mut world, sentry));
    steps(&mut world, search_tick(3));
    assert!(shielded(&world, ally));
    let unit = world.entities.get_mut(&sentry).expect("alive");
    unit.hp = SimScalar::ZERO;
    unit.shields = SimScalar::ZERO;
    steps(&mut world, 2);
    assert!(!world.entities.contains_key(&sentry), "the caster is gone");
    assert!(world.effects().persistents().is_empty(), "and its aura");
    steps(&mut world, LINGER - 2);
    assert!(!shielded(&world, ally), "the status ran out");
}

/// One command to a group is cast by one of it, the caster with the most energy (5.0.14
/// `BestUnit`); the next command goes to the next.
#[test]
fn a_group_command_is_cast_by_one() {
    let mut world = world();
    let first = caster(&mut world, 20.0, 20.0, 100);
    let second = caster(&mut world, 22.0, 20.0, 150);
    let group = [first, second];
    let command = cast_command(&world, &group);
    step_with(&mut world, vec![command.clone()]);
    let auras = |world: &SimWorld| -> Vec<_> {
        let persistents = world.effects().persistents();
        persistents.iter().map(|aura| aura.context.caster).collect()
    };
    assert_eq!(auras(&world), [Some(second)]);
    step_with(&mut world, vec![command.clone()]);
    assert_eq!(auras(&world), [Some(second), Some(first)]);
    step_with(&mut world, vec![command]);
    assert_eq!(auras(&world).len(), 2, "nobody is left to cast");
}

/// A real fight through `SimWorld::step`: six Stalker analogues and a caster hold against sixteen
/// Marine analogues that attack-move into them. With the shield cast by command, more of the
/// defenders' life and shields is left when the first volleys are over.
#[test]
fn a_shielded_line_keeps_more_of_its_life() {
    let fight = |shield: bool| {
        let mut world = world();
        let sentry = caster(&mut world, 20.0, 30.0, 200);
        let mut line: Vec<_> = (0..6_u8)
            .map(|k| {
                held(
                    &mut world,
                    "warp_strider",
                    BLUE,
                    22.0,
                    26.0 + 1.6 * f32::from(k),
                )
            })
            .collect();
        line.push(sentry);
        for k in 0..16_u8 {
            let (row, column) = (f32::from(k % 8), f32::from(k / 8));
            let id = held(&mut world, "pulse_bot", RED, 34.0 + column, 26.0 + row);
            order(
                &mut world,
                id,
                UnitOrder::AttackMove {
                    target: at(20.0, 30.0),
                },
            );
        }
        let commands = if shield {
            vec![cast_command(&world, &[sentry])]
        } else {
            Vec::new()
        };
        step_with(&mut world, commands);
        steps(&mut world, 200);
        line.iter()
            .fold(SimScalar::ZERO, |sum, &id| sum + vitals(&world, id))
    };
    let (plain, shielded) = (fight(false), fight(true));
    let whole = n(6 * 160 + 80);
    assert!(plain < whole, "the attackers do damage");
    assert!(
        whole - shielded < (whole - plain) * SimScalar::from_num(0.85),
        "lost {:?} with the shield, {:?} without",
        whole - shielded,
        whole - plain
    );
}
