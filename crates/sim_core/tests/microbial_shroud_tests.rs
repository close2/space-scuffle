//! # Integration Test: Microbial Shroud (plan `2026-12-08-control-spells` §7, P-30 to P-35, WP4)
//!
//! The shipped Infestor analogue's Microbial Shroud, cast through `SimWorld::execute_ability` and
//! played through `SimWorld::step`, against the `StarCraft` II 5.0.14 rules of plan §2.1 M1 to
//! M4 and D-8: a cloud of radius 3.5 opens at the target point and searches 31 times, on
//! `round_half_up(k × 8.928571)` ticks for k = 0 … 30, for ground non-structure units of every
//! player, never a unit in the air plane (a `CliffWalker` included). A unit found carries
//! `microbial_shroud` for 11.16 ticks after each search, under which every weapon strike from an
//! attacker in the air plane deals half: after the barrier, before shields and armour (V-3).
//! Ground attackers, a `CliffWalker` attacker and spell damage are unchanged.
//!
//! The tests read the shipped catalog, so a data edit that breaks a rule fails here. Units are
//! named by slug in this test only (charter §3.3 governs production code). Each damage property
//! compares the first hit in a world with the shroud against the same hit in a world without
//! it, so the comparison holds whatever the unit's own regeneration does in that tick.

#![allow(clippy::expect_used)]

use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The ability's name in the shipped catalog.
const SHROUD: &str = "Microbial Shroud";
/// The status the cloud's searches apply.
const STATUS: &str = "microbial_shroud";

/// The cloud's centre in the damage scenes; the struck unit stands on it.
const CX: f32 = 24.0;
const CY: f32 = 24.0;

/// Ticks after the last search that found a unit on which its status is gone: 11.16 elapsed,
/// so the 12th (`Duration` 0.625 Normal s, `balancemulti` BehaviorData:140).
const LINGER: u32 = 12;

/// The search ticks counted from the cast: `round_half_up(k × 8.928571)`, k = 0 … 30
/// (`AmorphousArmorcloudCP`, `voidmulti` EffectData:1573-1579).
fn searches() -> Vec<u32> {
    (0..=30u32)
        .map(|k| (k * 8_928_571 + 500_000) / 1_000_000)
        .collect()
}

fn world() -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    let mut world = sim_fixtures::world(map, 0x5A0D);
    world
        .research_upgrade(BLUE, "psionic_storm")
        .expect("the shipped research exists");
    world
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn n(value: i32) -> SimScalar {
    SimScalar::from_i32(value)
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

fn order(world: &mut SimWorld, id: EntityId, order: UnitOrder) {
    world
        .entities
        .get_mut(&id)
        .expect("alive")
        .issue_order(order, false)
        .expect("order admitted");
}

/// Spawns an Infestor analogue for blue at `(x, y)` with full energy, holding position.
fn infestor(world: &mut SimWorld, x: f32, y: f32) -> EntityId {
    let id = held(world, "mycelium_shaman", BLUE, x, y);
    world.entities.get_mut(&id).expect("spawned").energy = n(200);
    id
}

/// The index of the ability `name` in `caster`'s archetype.
fn ability_index(world: &SimWorld, caster: EntityId, name: &str) -> u8 {
    let kind = world.entities[&caster].unit_type_id;
    let arch = world.catalog.get(kind).expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == name)
        .expect("the caster has the ability");
    u8::try_from(index).expect("few abilities")
}

/// Casts Microbial Shroud by `caster` at `(x, y)` now; whether it was admitted.
fn shroud(world: &mut SimWorld, caster: EntityId, x: f32, y: f32) -> bool {
    let index = ability_index(world, caster, SHROUD);
    world.execute_ability(caster, index, Some(at(x, y)), None)
}

/// Steps one tick; panics on a diagnostic.
fn step(world: &mut SimWorld) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
        commands: Vec::new(),
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// Whether `id` carries `microbial_shroud`.
fn shrouded(world: &SimWorld, id: EntityId) -> bool {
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

/// The base damage of the weapon `slug` fires at `plane` targets: its air weapon for air, else
/// its ground weapon, else its single weapon.
fn base_damage(world: &SimWorld, slug: &str, air: bool) -> SimScalar {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    let arch = world.catalog.get(kind).expect("registered");
    let weapon = if air {
        arch.air_weapon.as_ref().or(arch.weapon.as_ref())
    } else {
        arch.ground_weapon.as_ref().or(arch.weapon.as_ref())
    };
    weapon.expect("an armed unit").base_damage
}

/// A world with a red `target` (of `slug`) held on the cloud's centre and a blue Infestor
/// analogue 8 to its west; with `cloud`, the shroud is cast on the target and found it.
fn scene(slug: &str, cloud: bool) -> (SimWorld, EntityId) {
    let mut world = world();
    let caster = infestor(&mut world, CX - 8.0, CY);
    let target = held(&mut world, slug, RED, CX, CY);
    step(&mut world);
    if cloud {
        assert!(shroud(&mut world, caster, CX, CY));
        assert!(
            shrouded(&world, target),
            "the first search runs on the cast"
        );
    }
    (world, target)
}

/// What `target` loses in the first tick it loses anything after `start` runs (counted from
/// before `start`, so a cast that strikes at once counts), within 150 ticks; panics when the
/// target is never struck. `cloud` states whether the target must carry the shroud then.
fn first_loss(
    world: &mut SimWorld,
    target: EntityId,
    cloud: bool,
    start: impl FnOnce(&mut SimWorld),
) -> SimScalar {
    let mut before = vitals(world, target);
    start(world);
    let loss = (0..150).find_map(|_| {
        let now = vitals(world, target);
        if now < before {
            return Some(before - now);
        }
        before = now;
        step(world);
        None
    });
    assert_eq!(
        shrouded(world, target),
        cloud,
        "the shroud as the scene set it"
    );
    loss.expect("the target is struck within 150 ticks")
}

/// The first loss of the scene's target when a blue `attacker` spawned at `(dx, dy)` from it
/// attacks it.
fn struck_by(target_slug: &str, cloud: bool, attacker: &str, dx: f32, dy: f32) -> SimScalar {
    let (mut world, target) = scene(target_slug, cloud);
    let shooter = held(&mut world, attacker, BLUE, CX + dx, CY + dy);
    first_loss(&mut world, target, cloud, |world| {
        order(world, shooter, UnitOrder::attack(target));
    })
}

/// P-30: 75 energy, range 9 from the caster's edge, 31 searches on the plan's ticks, and the
/// status lingers 12 ticks after the last.
#[test]
fn the_cloud_costs_75_reaches_9_and_searches_31_times() {
    let mut world = world();
    let caster = infestor(&mut world, 8.0, 20.0);
    let inside = held(&mut world, "pulse_bot", RED, 17.0, 20.0);
    step(&mut world);
    let index = ability_index(&world, caster, SHROUD);
    // 9 + the caster's radius 0.625.
    let reach = at(8.0 + 9.625, 20.0);
    let beyond = SimVec2::new(reach.x + SimScalar::from_num(0.01), reach.y);
    assert!(world.would_admit_cast(caster, index, Some(reach), None));
    assert!(!world.would_admit_cast(caster, index, Some(beyond), None));

    let start = world.current_tick;
    let energy = world.entities[&caster].energy;
    assert!(shroud(&mut world, caster, 17.0, 20.0));
    assert_eq!(world.entities[&caster].energy, energy - n(75), "Cost 75");
    let status = world.catalog.spells().status_id(STATUS).expect("shipped");
    let entry = |world: &SimWorld| {
        let entries: Vec<_> = world
            .effects()
            .statuses_of(inside)
            .iter()
            .filter(|entry| entry.status == status)
            .copied()
            .collect();
        assert!(entries.len() <= 1, "one status, refreshed, never stacked");
        entries.first().copied()
    };
    let first = entry(&world).expect("the first search runs on the cast tick");
    let mut seen = vec![0];
    let mut last = first.expires_at;
    let mut gone = None;
    for _ in 0..300 {
        step(&mut world);
        let elapsed = world.current_tick - start;
        match entry(&world) {
            Some(now) if now.expires_at != last => {
                seen.push(elapsed);
                last = now.expires_at;
            }
            Some(_) => {}
            None => {
                gone.get_or_insert(elapsed);
            }
        }
    }
    let ticks = searches();
    assert_eq!(seen, ticks, "31 searches at round(k x 8.928571)");
    assert_eq!(
        gone,
        Some(ticks[30] + LINGER),
        "the status outlives the last search by 11.16 ticks"
    );
    assert!(world.effects().persistents().is_empty(), "the cloud closed");
}

/// P-30: ground non-structure units of both players within 3.5 are shrouded; air units, a unit
/// in both planes (the Colossus analogue), structures and units beyond 3.5 are not.
#[test]
fn ground_units_of_both_players_are_shrouded_and_nothing_else() {
    let mut world = world();
    let caster = infestor(&mut world, 12.0, 20.0);
    let own = held(&mut world, "pulse_bot", BLUE, 20.0, 21.0);
    let enemy = held(&mut world, "pulse_bot", RED, 21.0, 19.0);
    let near = held(&mut world, "pulse_bot", RED, 23.4, 20.0);
    let far = held(&mut world, "pulse_bot", RED, 20.0, 23.6);
    let air = held(&mut world, "sonic_bat", RED, 19.0, 20.0);
    let both = held(&mut world, "tripod_annihilator", RED, 19.0, 18.0);
    let kind = world
        .catalog
        .id_by_slug("psi_pylon_dome")
        .expect("a shipped structure");
    let pylon = world
        .spawn_structure(kind, RED, 18, 21)
        .expect("a free site");
    step(&mut world);
    assert!(shroud(&mut world, caster, 20.0, 20.0));
    assert!(shrouded(&world, own), "own units");
    assert!(shrouded(&world, enemy), "enemy units");
    assert!(shrouded(&world, near), "3.4 from the centre is inside");
    assert!(!shrouded(&world, far), "3.6 from the centre is outside");
    assert!(!shrouded(&world, air), "never an air unit");
    assert!(
        !shrouded(&world, both),
        "never a unit in both planes (excluded Air, liberty UnitData:4064-4065)"
    );
    assert!(!shrouded(&world, pylon), "never a structure");
    assert!(!shrouded(&world, caster), "the caster stands outside");
}

/// P-31: a Mutalisk-analogue strike on a shrouded zero-armour unit deals half; on an
/// unshrouded one its full damage.
#[test]
fn an_air_strike_on_a_shrouded_unit_deals_half() {
    let world = world();
    let raw = base_damage(&world, "sonic_bat", false);
    let plain = struck_by("pulse_bot", false, "sonic_bat", 0.0, 2.0);
    let halved = struck_by("pulse_bot", true, "sonic_bat", 0.0, 2.0);
    assert_eq!(plain, raw, "unshrouded: the weapon's damage, as before");
    assert_eq!(halved, raw * SimScalar::HALF, "shrouded: half");
}

/// P-32: a ground attacker's strike, a `CliffWalker` attacker's (the Colossus analogue) and a
/// spell's damage (Psionic Storm) on a shrouded unit are unchanged.
#[test]
fn ground_strikes_cliff_walker_strikes_and_spells_are_unchanged() {
    let marine = |cloud| struck_by("pulse_bot", cloud, "pulse_bot", 0.0, 4.5);
    assert_eq!(marine(true), marine(false), "a ground attacker");
    let world = world();
    assert_eq!(marine(false), base_damage(&world, "pulse_bot", false));

    let colossus = |cloud| struck_by("pulse_bot", cloud, "tripod_annihilator", 0.0, 5.0);
    assert_eq!(
        colossus(true),
        colossus(false),
        "a CliffWalker is not an air attacker (TargetIsNotGround)"
    );

    let storm = |cloud| {
        let (mut world, target) = scene("pulse_bot", cloud);
        let templar = held(&mut world, "cerebral_elder", BLUE, CX, CY + 6.0);
        world.entities.get_mut(&templar).expect("spawned").energy = n(200);
        let index = ability_index(&world, templar, "Psionic Storm");
        first_loss(&mut world, target, cloud, |world| {
            assert!(world.execute_ability(templar, index, Some(at(CX, CY)), None));
        })
    };
    assert_eq!(storm(true), storm(false), "spell damage (Kind Spell off)");
    assert_eq!(storm(false), n(10), "the storm's first hit");
}

/// P-33 (V-3): the factor applies before armour. Against a unit with life armour 1 and no
/// shields, an air strike of `raw` deals `raw × 0.5 − 1` shrouded and `raw − 1` without, so the
/// two differ by `raw × 0.5`; armour first would leave `(raw − 1) × 0.5`, a difference of
/// `(raw + 1) × 0.5`.
#[test]
fn the_factor_applies_before_armour() {
    let world = world();
    let kind = world.catalog.id_by_slug("rhino_beetle").expect("shipped");
    let arch = world.catalog.get(kind).expect("registered");
    assert_eq!(arch.life_armor, n(1));
    assert_eq!(arch.max_shields, SimScalar::ZERO);
    let raw = base_damage(&world, "sonic_bat", false);
    let plain = struck_by("rhino_beetle", false, "sonic_bat", 0.0, 2.0);
    let halved = struck_by("rhino_beetle", true, "sonic_bat", 0.0, 2.0);
    assert_eq!(plain - halved, raw * SimScalar::HALF);
}

/// P-34: a missile released by an air attacker that dies before it lands is still halved: the
/// plane is carried by the projectile.
#[test]
fn a_missile_whose_air_attacker_died_in_flight_is_still_halved() {
    let landed = |cloud| {
        let (mut world, target) = scene("pulse_bot", cloud);
        let bat = held(&mut world, "sonic_bat", BLUE, CX, CY + 2.9);
        first_loss(&mut world, target, cloud, |world| {
            order(world, bat, UnitOrder::attack(target));
            let released = (0..60).any(|_| {
                step(world);
                world
                    .projectiles
                    .iter()
                    .any(|missile| missile.attacker_id == Some(bat))
            });
            assert!(released, "the glaive is released");
            world.entities.get_mut(&bat).expect("alive").hp = SimScalar::ZERO;
            step(world);
            assert!(!world.entities.contains_key(&bat), "the attacker is gone");
            assert!(
                world
                    .projectiles
                    .iter()
                    .any(|missile| missile.attacker_id == Some(bat)),
                "the glaive still flies"
            );
        })
    };
    let world = world();
    let raw = base_damage(&world, "sonic_bat", false);
    assert_eq!(landed(false), raw);
    assert_eq!(landed(true), raw * SimScalar::HALF);
}

/// P-35: the Immortal analogue under a shroud: its barrier absorbs first, then the factor
/// halves what passes, then shields and armour apply. With 3 left in the raised barrier, an air
/// strike of `raw` takes `(raw − 3) × 0.5` (factor first would leave `raw × 0.5 − 3`).
#[test]
fn the_barrier_absorbs_before_the_factor() {
    let hit = |cloud| {
        let (mut world, target) = scene("void_goliath", cloud);
        let bat = held(&mut world, "sonic_bat", BLUE, CX, CY + 2.0);
        first_loss(&mut world, target, cloud, |world| {
            let barrier = &mut world.entities.get_mut(&target).expect("alive").barrier;
            barrier.raised_ticks = 50;
            barrier.absorb_left = n(3);
            barrier.cooldown_ticks = 800;
            order(world, bat, UnitOrder::attack(target));
        })
    };
    let world = world();
    let kind = world.catalog.id_by_slug("void_goliath").expect("shipped");
    let arch = world.catalog.get(kind).expect("registered");
    assert_eq!(
        arch.shield_armor,
        SimScalar::ZERO,
        "the strike lands on shields"
    );
    let raw = base_damage(&world, "sonic_bat", false);
    assert_eq!(hit(false), raw - n(3));
    assert_eq!(hit(true), (raw - n(3)) * SimScalar::HALF);
}
