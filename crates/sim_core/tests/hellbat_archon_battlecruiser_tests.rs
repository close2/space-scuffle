//! The Hellbat, Archon and Battlecruiser analogues end to end (plan
//! `2026-12-15-hellbat-archon-battlecruiser`, §7.1).
//!
//! # Responsibility
//! Proves on the shipped catalog, loaded as the game loads it, the behaviour properties of round A
//! (WP1–WP4):
//! - P-1 to P-5 (WP1): the Hellion analogue's two-way morph into the Brawler and its random
//!   extra, the Armory requirement, Smart Servos' re-timing, the Brawler's 45° cone and Infernal
//!   Pre-Igniter's Brawler line, and the Brawler's attributes (P-5 narrowed: B-382).
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `PlayerCommand` and the public entity state.
//! Rows are named by slug, as tests may (charter §3.3 binds production code).
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - Positions are world units; an update is one tick (25 per second).

#![allow(clippy::expect_used)]

use sim_core::catalog::{CatalogLoadError, CatalogTexts, RuntimeCatalogs};
use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::production::MorphAdmissionError;
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttributeFlags, EntityId, PlayerCommand, PlayerId, SimAngle, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

const HELLION: &str = "napalm_wheeler";
const BRAWLER: &str = "napalm_brawler";
const ARMORY: &str = "weapons_arsenal_dome";
const ZERGLING: &str = "razor_mantis";

/// A flat 64 × 64 world of the shipped catalog, seeded `seed`.
fn world(seed: u64) -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    sim_fixtures::world(map, seed)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The shipped row `slug`'s type.
fn kind(world: &SimWorld, slug: &str) -> UnitTypeId {
    world.catalog.id_by_slug(slug).expect("a shipped row")
}

/// Steps one tick with `commands`; panics on a diagnostic. Returns the tick's game command
/// outcomes.
fn step_with(
    world: &mut SimWorld,
    commands: Vec<PlayerCommand>,
) -> Vec<Result<GameCommandReceipt, GameCommandError>> {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    world
        .game_command_outcomes()
        .iter()
        .map(|outcome| outcome.result.clone())
        .collect()
}

/// Steps `ticks` ticks with no command.
fn idle(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step_with(world, Vec::new());
    }
}

/// A command of `player` to `units`.
fn command(player: PlayerId, units: &[EntityId], order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities: units.to_vec(),
        queue: false,
        order,
    }
}

/// Gives `unit` a Hold Position order at once.
fn hold(world: &mut SimWorld, unit: EntityId) {
    world
        .entities
        .get_mut(&unit)
        .expect("a unit")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
}

/// Spawns a completed Armory analogue for `player`.
fn armory(world: &mut SimWorld, player: PlayerId) {
    let structure = kind(world, ARMORY);
    world
        .spawn_structure(structure, player, 50, 50)
        .expect("the Armory analogue is placed");
}

/// Orders `units` of blue to morph into `into` and returns the command's outcome.
fn morph(
    world: &mut SimWorld,
    units: &[EntityId],
    into: UnitTypeId,
) -> Result<GameCommandReceipt, GameCommandError> {
    step_with(world, vec![command(BLUE, units, UnitOrder::Morph { into })])
        .pop()
        .expect("the command's outcome")
}

/// The updates, the command's included, until `unit` is of type `into`; panics after `limit`.
fn updates_until(world: &mut SimWorld, unit: EntityId, into: UnitTypeId, limit: u32) -> u32 {
    let mut updates = 1;
    while world.entities[&unit].unit_type_id != into {
        assert!(updates < limit, "the morph ends within {limit} updates");
        step_with(world, Vec::new());
        updates += 1;
    }
    updates
}

/// P-1: a Hellion analogue with the Armory analogue morphs to the Brawler in 72 to 76 updates
/// (71.43 plus its draw, rounded up), keeps its id and carries its life fraction (135 × ½); it
/// neither moves nor fires while it morphs. Over several seeds the draw varies.
#[test]
fn hellion_morphs_to_brawler() {
    let mut lengths = std::collections::BTreeSet::new();
    for seed in 1..=8 {
        let mut world = world(seed);
        armory(&mut world, BLUE);
        let (hellion, brawler) = (kind(&world, HELLION), kind(&world, BRAWLER));
        let unit = world
            .spawn_unit(hellion, BLUE, at(20.0, 20.0))
            .expect("spawned");
        let foe = world
            .spawn_unit(kind(&world, ZERGLING), RED, at(23.0, 20.0))
            .expect("spawned");
        hold(&mut world, foe);
        world.entities.get_mut(&unit).expect("a unit").hp = SimScalar::from_num(45);
        let outcome = morph(&mut world, &[unit], brawler);
        assert!(
            matches!(outcome, Ok(GameCommandReceipt::Accepted { recipients: 1 })),
            "{outcome:?}"
        );
        let total = world.entities[&unit]
            .morph()
            .expect("the unit morphs")
            .total;
        assert!(
            total >= SimScalar::from_num(71.428_571_428)
                && total <= SimScalar::from_num(71.428_571_428 + 4.464_285_714_2),
            "seed {seed}: {total}"
        );
        let start = world.entities[&unit].position;
        let foe_hp = world.entities[&foe].hp;
        let updates = updates_until(&mut world, unit, brawler, 100);
        assert!((72..=76).contains(&updates), "seed {seed}: {updates}");
        assert_eq!(
            i64::from(updates),
            (total.raw() + 0xFFFF_FFFF) >> 32,
            "seed {seed}: the morph ends on the update its countdown reaches 0"
        );
        lengths.insert(updates);
        let morphed = &world.entities[&unit];
        // On the update the morph ends it may take its first step as the new unit.
        let step = world
            .catalog
            .get(brawler)
            .expect("the brawler")
            .default_locomotion
            .max_speed;
        assert!(
            (morphed.position - start).length() <= step,
            "it stood while it morphed: {:?}",
            morphed.position
        );
        assert_eq!(world.entities[&foe].hp, foe_hp, "it did not fire");
        assert_eq!(morphed.hp, SimScalar::from_num(67.5), "135 x its fraction");
    }
    assert!(lengths.len() > 1, "the extra is drawn: {lengths:?}");
}

/// P-2: the reverse morph returns the Brawler to the Hellion analogue with 90 × its fraction;
/// without the Armory analogue both morphs are refused before any change.
#[test]
fn brawler_morphs_back() {
    let mut world = world(3);
    armory(&mut world, BLUE);
    let (hellion, brawler) = (kind(&world, HELLION), kind(&world, BRAWLER));
    let unit = world
        .spawn_unit(brawler, BLUE, at(20.0, 20.0))
        .expect("spawned");
    world.entities.get_mut(&unit).expect("a unit").hp = SimScalar::from_num(108);
    let outcome = morph(&mut world, &[unit], hellion);
    assert!(outcome.is_ok(), "{outcome:?}");
    let updates = updates_until(&mut world, unit, hellion, 100);
    assert!((72..=76).contains(&updates), "{updates}");
    assert_eq!(
        world.entities[&unit].hp,
        SimScalar::from_num(72),
        "90 x 0.8"
    );
}

/// P-2: without the Armory analogue both morphs are refused, the world unchanged.
#[test]
fn morph_needs_arsenal() {
    let mut world = world(4);
    let (hellion, brawler) = (kind(&world, HELLION), kind(&world, BRAWLER));
    let wheeler = world
        .spawn_unit(hellion, BLUE, at(20.0, 20.0))
        .expect("spawned");
    let walker = world
        .spawn_unit(brawler, BLUE, at(24.0, 20.0))
        .expect("spawned");
    for (unit, into) in [(wheeler, brawler), (walker, hellion)] {
        let rng = world.rng.get_word_pos();
        let outcome = morph(&mut world, &[unit], into);
        assert!(
            matches!(
                outcome,
                Err(GameCommandError::Morph(
                    MorphAdmissionError::MissingPrerequisite(_)
                ))
            ),
            "{outcome:?}"
        );
        assert!(world.entities[&unit].morph().is_none());
        assert_eq!(world.rng.get_word_pos(), rng, "nothing was drawn");
    }
}

/// D-1 rule 4 (5.0.14 `ToSelection`): one command morphs every selected Hellion analogue.
#[test]
fn a_morph_command_morphs_the_whole_selection() {
    let mut world = world(5);
    armory(&mut world, BLUE);
    let (hellion, brawler) = (kind(&world, HELLION), kind(&world, BRAWLER));
    let units: Vec<EntityId> = (0..4_u8)
        .map(|i| {
            world
                .spawn_unit(hellion, BLUE, at(20.0 + 2.0 * f32::from(i), 20.0))
                .expect("spawned")
        })
        .collect();
    let outcome = morph(&mut world, &units, brawler);
    assert!(
        matches!(outcome, Ok(GameCommandReceipt::Accepted { recipients: 4 })),
        "{outcome:?}"
    );
    assert!(units.iter().all(|unit| world.entities[unit].is_morphing()));
    idle(&mut world, 80);
    assert!(units
        .iter()
        .all(|unit| world.entities[unit].unit_type_id == brawler));
}

/// P-3: with Smart Servos completed both morphs take 36 updates (35.71 rounded up) and draw
/// nothing; a morph started before the research completes keeps its countdown.
#[test]
fn smart_servos_halves_the_morph() {
    for seed in 1..=4 {
        let mut world = world(seed);
        armory(&mut world, BLUE);
        world
            .research_upgrade(BLUE, "smart_servos")
            .expect("the research completes");
        let (hellion, brawler) = (kind(&world, HELLION), kind(&world, BRAWLER));
        let unit = world
            .spawn_unit(hellion, BLUE, at(20.0, 20.0))
            .expect("spawned");
        let rng = world.rng.get_word_pos();
        assert!(morph(&mut world, &[unit], brawler).is_ok());
        assert_eq!(world.rng.get_word_pos(), rng, "seed {seed}: no draw");
        assert_eq!(updates_until(&mut world, unit, brawler, 60), 36);
        assert!(morph(&mut world, &[unit], hellion).is_ok());
        assert_eq!(updates_until(&mut world, unit, hellion, 60), 36);
    }
    let mut world = world(9);
    armory(&mut world, BLUE);
    let (hellion, brawler) = (kind(&world, HELLION), kind(&world, BRAWLER));
    let unit = world
        .spawn_unit(hellion, BLUE, at(20.0, 20.0))
        .expect("spawned");
    assert!(morph(&mut world, &[unit], brawler).is_ok());
    let total = world.entities[&unit].morph().expect("morphing").total;
    idle(&mut world, 5);
    world
        .research_upgrade(BLUE, "smart_servos")
        .expect("the research completes");
    let updates = 6 + updates_until(&mut world, unit, brawler, 100) - 1;
    assert_eq!(
        i64::from(updates),
        (total.raw() + 0xFFFF_FFFF) >> 32,
        "the running morph keeps its countdown"
    );
}

/// What one shot of a unit of `slug` facing +x at (20, 20) does to red Zergling analogues
/// ahead (edge 1 beyond its own edge on the axis), 50° off its axis at 2 from its centre and
/// behind it, and to an air unit ahead; `research` completed first. The losses of each, ahead,
/// side, behind, air, once the first lands.
fn one_shot(slug: &str, research: Option<&str>) -> [SimScalar; 4] {
    let mut world = world(7);
    if let Some(upgrade) = research {
        world
            .research_upgrade(BLUE, upgrade)
            .expect("the research completes");
    }
    let attacker = kind(&world, slug);
    let unit = world
        .spawn_unit_facing(attacker, BLUE, at(20.0, 20.0), SimAngle::ZERO)
        .expect("spawned");
    hold(&mut world, unit);
    let radius = world.catalog.get(attacker).expect("a row").collision_radius;
    let ahead_x = 20.0 + radius.to_f32() + 1.0 + 0.375;
    let ling = kind(&world, ZERGLING);
    let (c, s) = (50.0_f32.to_radians().cos(), 50.0_f32.to_radians().sin());
    let foes = [
        at(ahead_x, 20.0),
        at(20.0 + 2.0 * c, 20.0 + 2.0 * s),
        at(18.0, 20.0),
    ]
    .map(|position| {
        let foe = world.spawn_unit(ling, RED, position).expect("spawned");
        hold(&mut world, foe);
        foe
    });
    let flyer = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Air
                && arch.selectable
                && arch.max_hp > SimScalar::from_num(100)
        })
        .map(|arch| arch.unit_type_id)
        .expect("an air row");
    let air = world
        .spawn_unit(flyer, RED, at(ahead_x, 20.0))
        .expect("spawned");
    hold(&mut world, air);
    let all = [foes[0], foes[1], foes[2], air];
    let before = all.map(|foe| world.entities[&foe].hp);
    for _ in 0..60 {
        step_with(&mut world, Vec::new());
        if world.entities[&foes[0]].hp < before[0] {
            break;
        }
    }
    let mut lost = [SimScalar::ZERO; 4];
    for (index, foe) in all.iter().enumerate() {
        lost[index] = before[index] - world.entities[foe].hp;
    }
    lost
}

/// What the first hit of a unit of `slug` takes from a red unit of `foe` one unit ahead of its
/// edge, `research` completed first.
fn first_hit(slug: &str, foe: &str, research: &[&str]) -> SimScalar {
    let mut world = world(7);
    for upgrade in research {
        world
            .research_upgrade(BLUE, upgrade)
            .expect("the research completes");
    }
    let (attacker, foe) = (kind(&world, slug), kind(&world, foe));
    let radius = |unit| world.catalog.get(unit).expect("a row").collision_radius;
    let gap = (radius(attacker) + radius(foe)).to_f32() + 1.0;
    let unit = world
        .spawn_unit_facing(attacker, BLUE, at(20.0, 20.0), SimAngle::ZERO)
        .expect("spawned");
    hold(&mut world, unit);
    let foe = world
        .spawn_unit(foe, RED, at(20.0 + gap, 20.0))
        .expect("spawned");
    hold(&mut world, foe);
    let before = world.entities[&foe].hp;
    for _ in 0..60 {
        step_with(&mut world, Vec::new());
        if world.entities[&foe].hp < before {
            break;
        }
    }
    before - world.entities[&foe].hp
}

/// Infernal Pre-Igniter raises both units' damage against a Light target and nothing against
/// any other (a Shock Golem, armour 1). The Brawler's authored bonus against Light is 0, and it
/// still grows with the weapon level.
#[test]
fn preigniter_helps_against_light_only() {
    const GOLEM: &str = "shock_golem";
    const IGNITER: &str = "infernal_preigniter";
    const LEVEL_1: &str = "vehicle_weapons_1";
    let cases: [(&str, &str, &[&str], i32); 10] = [
        (HELLION, ZERGLING, &[], 14),
        (HELLION, ZERGLING, &[IGNITER], 19),
        (HELLION, GOLEM, &[], 7),
        (HELLION, GOLEM, &[IGNITER], 7),
        (BRAWLER, ZERGLING, &[], 18),
        (BRAWLER, ZERGLING, &[IGNITER], 30),
        (BRAWLER, GOLEM, &[], 17),
        (BRAWLER, GOLEM, &[IGNITER], 17),
        (BRAWLER, ZERGLING, &[LEVEL_1], 21),
        (BRAWLER, GOLEM, &[LEVEL_1, IGNITER], 19),
    ];
    for (slug, foe, research, lost) in cases {
        assert_eq!(
            first_hit(slug, foe, research),
            SimScalar::from_num(lost),
            "{slug} on {foe} with {research:?}"
        );
    }
}

/// The loader refuses bonus damage on a unit whose weapon has no attribute bonus, and on a unit
/// with no weapon.
#[test]
fn bonus_damage_without_an_attribute_bonus_is_refused_by_the_loader() {
    let row = "target_slug: \"napalm_brawler\",\n                    bonus_damage_delta: 12.0,";
    assert!(
        sim_fixtures::UPGRADES_RON.contains(row),
        "the shipped text has the row"
    );
    for unit in [MARINE, "repair_shuttle"] {
        let edited =
            sim_fixtures::UPGRADES_RON.replacen(row, &row.replace("napalm_brawler", unit), 1);
        let result = load_with_upgrades(&edited);
        assert_eq!(
            refused_field(&result),
            Some("ModifyUnitStat.bonus_damage_delta"),
            "{unit}: {result:?}"
        );
    }
}

/// P-4: the Brawler's cone strikes the ground enemy ahead for 18, not the one 50° off its axis,
/// not the one behind and not the air unit; Infernal Pre-Igniter raises it to 30, and the
/// Hellion analogue keeps its +5.
#[test]
fn brawler_cone_and_preigniter() {
    let zero = SimScalar::ZERO;
    let plain = one_shot(BRAWLER, None);
    assert_eq!(plain, [SimScalar::from_num(18), zero, zero, zero]);
    let ignited = one_shot(BRAWLER, Some("infernal_preigniter"));
    assert_eq!(ignited, [SimScalar::from_num(30), zero, zero, zero]);
    let hellion = one_shot(HELLION, None)[0];
    let hellion_ignited = one_shot(HELLION, Some("infernal_preigniter"))[0];
    assert_eq!(hellion_ignited - hellion, SimScalar::from_num(5));
}

/// P-5, narrowed (B-382): the Brawler is Biological and Mechanical (5.0.14 `HellionTank`), so a
/// heal of Biological units and a repair of Mechanical ones would reach it; the roster has
/// neither mechanic yet. Its Hellion analogue source is Mechanical and not Biological.
#[test]
fn shuttle_heals_brawler_only() {
    let world = world(1);
    let attributes = |slug: &str| {
        world
            .catalog
            .get(kind(&world, slug))
            .expect("a row")
            .attributes
    };
    let brawler = attributes(BRAWLER);
    assert!(brawler.contains(AttributeFlags::BIOLOGICAL));
    assert!(brawler.contains(AttributeFlags::MECHANICAL));
    assert!(brawler.contains(AttributeFlags::LIGHT));
    let hellion = attributes(HELLION);
    assert!(!hellion.contains(AttributeFlags::BIOLOGICAL));
    assert!(hellion.contains(AttributeFlags::MECHANICAL));
}

/// The shipped catalogs with `upgrades` in place of the shipped `upgrades.ron`.
fn load_with_upgrades(upgrades: &str) -> Result<RuntimeCatalogs, CatalogLoadError> {
    RuntimeCatalogs::from_texts(&CatalogTexts {
        factions: sim_fixtures::FACTIONS_RON,
        units: sim_fixtures::UNITS_RON,
        structures: sim_fixtures::STRUCTURES_RON,
        upgrades,
        faction_derivations: sim_fixtures::FACTION_DERIVATIONS_RON,
        movement_rules: sim_fixtures::MOVEMENT_RULES_RON,
        placement_rules: sim_fixtures::PLACEMENT_RULES_RON,
        creep_rules: sim_fixtures::CREEP_RULES_RON,
        match_rules: sim_fixtures::MATCH_RULES_RON,
        statuses: sim_fixtures::STATUSES_RON,
        ability_effects: sim_fixtures::ABILITY_EFFECTS_RON,
    })
}

/// The field a refused catalog names, if it was refused for a value.
fn refused_field(result: &Result<RuntimeCatalogs, CatalogLoadError>) -> Option<&str> {
    match result {
        Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field, .. },
            ..
        }) => Some(field),
        _ => None,
    }
}

/// D-2: the loader refuses a morph re-timing that names no unit morph of its source, one that
/// could take the morph's duration to 0, and one that could take its random maximum below 0;
/// the shipped re-timings load.
#[test]
fn a_morph_retiming_is_checked_by_the_loader() {
    assert!(load_with_upgrades(sim_fixtures::UPGRADES_RON).is_ok());
    let first = "into_slug: \"napalm_brawler\",\n                    ticks_delta: -35.714285714,";
    let cases = [
        (
            first.replace("napalm_brawler", "pulse_bot"),
            "ModifyMorphTiming.into_slug",
        ),
        (
            first.replace("-35.714285714", "-71.428571428"),
            "ModifyMorphTiming.ticks_delta",
        ),
        (
            format!("{first}\n                    random_delay_max_delta: -5.0,"),
            "ModifyMorphTiming.random_delay_max_delta",
        ),
    ];
    for (to, field) in cases {
        let upgrades = sim_fixtures::UPGRADES_RON;
        assert!(
            upgrades.contains(first),
            "the shipped text has the re-timing"
        );
        let mut edited = upgrades.replacen(first, &to, 1);
        if field.ends_with("random_delay_max_delta") {
            // The case adds its own delta; drop the shipped one that follows.
            edited = edited.replacen(
                "random_delay_max_delta: -5.0,\n                    random_delay_max_delta: -4.4642857142,",
                "random_delay_max_delta: -5.0,",
                1,
            );
        }
        let result = load_with_upgrades(&edited);
        assert_eq!(refused_field(&result), Some(field), "{result:?}");
    }
}

const ELDER: &str = "cerebral_elder";
const VISITOR: &str = "shadow_visitor";
const ARCHON: &str = "twin_soul_avatar";
const MARINE: &str = "pulse_bot";

/// Orders blue's `units` to merge (with `partner` when given) and returns the outcome.
fn merge(
    world: &mut SimWorld,
    units: &[EntityId],
    partner: Option<EntityId>,
) -> Result<GameCommandReceipt, GameCommandError> {
    step_with(
        world,
        vec![command(BLUE, units, UnitOrder::Merge { partner })],
    )
    .pop()
    .expect("the command's outcome")
}

/// The ids of blue's units of `slug`.
fn units_of(world: &SimWorld, slug: &str) -> Vec<EntityId> {
    let kind = kind(world, slug);
    world
        .entities
        .values()
        .filter(|entity| entity.owner == BLUE && entity.unit_type_id == kind)
        .map(|entity| entity.id)
        .collect()
}

/// Steps until blue has a unit of `slug`, at most `limit` ticks; returns the ticks stepped.
fn until_appears(world: &mut SimWorld, slug: &str, limit: u32) -> u32 {
    let mut tick = 0;
    while units_of(world, slug).is_empty() {
        assert!(tick < limit, "no {slug} within {limit} ticks");
        step_with(world, Vec::new());
        tick += 1;
    }
    tick
}

/// P-6: two Mind-Storm Elders ordered to merge walk together; on contact both leave without a
/// death, an Archon analogue appears at their midpoint with 10 life and 350 shields, the supply
/// used unchanged, and it acts after 215 updates; struck meanwhile it loses shields and does not
/// strike back.
#[test]
fn templars_merge() {
    let mut world = world(11);
    let elder = kind(&world, ELDER);
    let a = world
        .spawn_unit(elder, BLUE, at(18.0, 20.0))
        .expect("spawned");
    let b = world
        .spawn_unit(elder, BLUE, at(22.0, 20.0))
        .expect("spawned");
    let supply = world.player_resources[BLUE.slot().expect("a player")].supply_used;
    let outcome = merge(&mut world, &[a, b], None);
    assert!(
        matches!(outcome, Ok(GameCommandReceipt::Accepted { recipients: 2 })),
        "{outcome:?}"
    );
    assert_eq!(world.entities[&a].merge_with(), Some(b));
    assert_eq!(world.entities[&b].merge_with(), Some(a));
    until_appears(&mut world, ARCHON, 80);
    assert!(!world.entities.contains_key(&a) && !world.entities.contains_key(&b));
    let archon = units_of(&world, ARCHON)[0];
    let formed = &world.entities[&archon];
    assert!(
        (formed.position.x - SimScalar::from_num(20)).abs() < SimScalar::from_num(0.05)
            && (formed.position.y - SimScalar::from_num(20)).abs() < SimScalar::from_num(0.05),
        "at the midpoint: {:?}",
        formed.position
    );
    assert_eq!(formed.hp, SimScalar::from_num(10));
    assert_eq!(formed.shields, SimScalar::from_num(350));
    assert!(!formed.is_completed);
    assert_eq!(
        world.player_resources[BLUE.slot().expect("a player")].supply_used,
        supply,
        "a merge changes no supply"
    );
    // A Marine analogue struck it while it forms; it loses shields and does not answer.
    let marine = world
        .spawn_unit(kind(&world, MARINE), RED, at(23.0, 20.0))
        .expect("spawned");
    hold(&mut world, marine);
    let marine_hp = world.entities[&marine].hp;
    let mut updates = 0;
    while world.entities[&archon].merging_remaining().is_some() {
        assert!(updates < 300, "it forms in time");
        step_with(&mut world, Vec::new());
        updates += 1;
    }
    assert_eq!(updates, 215, "Info Time 12 Normal s, rounded up");
    assert!(world.entities[&archon].shields < SimScalar::from_num(350));
    assert_eq!(
        world.entities[&marine].hp, marine_hp,
        "it did not strike back"
    );
    assert!(world.entities[&archon].is_completed);
    idle(&mut world, 40);
    assert!(
        world.entities.get(&marine).is_none_or(|m| m.hp < marine_hp),
        "the formed unit fights"
    );
}

/// P-7: an Elder and a Cloaked Abductor merge, and two Abductors; an Elder and a Brawler cannot;
/// a group of five Elders pairs into two merges by least distance and leaves the fifth with its
/// order.
#[test]
fn merge_pairs_and_partners() {
    for (first, second) in [(ELDER, VISITOR), (VISITOR, VISITOR)] {
        let mut world = world(12);
        let a = world
            .spawn_unit(kind(&world, first), BLUE, at(18.0, 20.0))
            .expect("spawned");
        let b = world
            .spawn_unit(kind(&world, second), BLUE, at(21.0, 20.0))
            .expect("spawned");
        assert!(
            merge(&mut world, &[a], Some(b)).is_ok(),
            "{first} + {second}"
        );
        until_appears(&mut world, ARCHON, 80);
    }
    let mut world = world(13);
    let elder = world
        .spawn_unit(kind(&world, ELDER), BLUE, at(18.0, 20.0))
        .expect("spawned");
    let brawler = world
        .spawn_unit(kind(&world, BRAWLER), BLUE, at(20.0, 20.0))
        .expect("spawned");
    assert!(matches!(
        merge(&mut world, &[elder], Some(brawler)),
        Err(GameCommandError::Merge(
            sim_core::world::merge::MergeAdmissionError::IneligiblePartner(_)
        ))
    ));
    assert!(matches!(
        merge(&mut world, &[elder, brawler], None),
        Err(GameCommandError::Merge(
            sim_core::world::merge::MergeAdmissionError::NoEligiblePair
        ))
    ));
    assert_eq!(world.entities[&elder].merge_with(), None);
    // Five Elders at x = 10, 12, 16, 18.5 and 30: the pairs (10, 12) and (16, 18.5).
    let mut world = self::world(14);
    let kind_elder = kind(&world, ELDER);
    let five: Vec<EntityId> = [10.0, 12.0, 16.0, 18.5, 30.0]
        .iter()
        .map(|&x| {
            world
                .spawn_unit(kind_elder, BLUE, at(x, 20.0))
                .expect("spawned")
        })
        .collect();
    let goal = at(30.0, 40.0);
    world
        .entities
        .get_mut(&five[4])
        .expect("a unit")
        .issue_order(UnitOrder::Move { target: goal }, false)
        .ok();
    let outcome = merge(&mut world, &five, None);
    assert!(
        matches!(outcome, Ok(GameCommandReceipt::Accepted { recipients: 4 })),
        "{outcome:?}"
    );
    assert_eq!(world.entities[&five[0]].merge_with(), Some(five[1]));
    assert_eq!(world.entities[&five[2]].merge_with(), Some(five[3]));
    assert_eq!(world.entities[&five[4]].merge_with(), None);
    assert!(
        matches!(
            world.entities[&five[4]].order_queue.front(),
            Some(UnitOrder::Move { .. })
        ),
        "the fifth keeps its order"
    );
}

/// P-8: re-ordering one half before contact ends both halves; after contact nothing reaches the
/// forming unit.
#[test]
fn merge_cancel_rules() {
    let mut world = world(15);
    let elder = kind(&world, ELDER);
    let a = world
        .spawn_unit(elder, BLUE, at(10.0, 20.0))
        .expect("spawned");
    let b = world
        .spawn_unit(elder, BLUE, at(40.0, 20.0))
        .expect("spawned");
    assert!(merge(&mut world, &[a, b], None).is_ok());
    idle(&mut world, 5);
    step_with(&mut world, vec![command(BLUE, &[a], UnitOrder::Stop)]);
    step_with(&mut world, Vec::new());
    assert_eq!(world.entities[&a].merge_with(), None);
    assert_eq!(world.entities[&b].merge_with(), None);
    assert!(
        !world.entities[&b]
            .order_queue
            .iter()
            .any(|order| matches!(order, UnitOrder::Follow { .. })),
        "the partner's half ended with its follow"
    );
    // After contact nothing cancels the merge.
    let c = world
        .spawn_unit(elder, BLUE, at(20.0, 30.0))
        .expect("spawned");
    let d = world
        .spawn_unit(elder, BLUE, at(22.0, 30.0))
        .expect("spawned");
    assert!(merge(&mut world, &[c, d], None).is_ok());
    until_appears(&mut world, ARCHON, 80);
    let archon = units_of(&world, ARCHON)[0];
    let outcome = step_with(&mut world, vec![command(BLUE, &[archon], UnitOrder::Stop)]);
    assert!(
        matches!(
            outcome.last(),
            Some(Err(GameCommandError::FormingRecipient(_)))
        ),
        "{outcome:?}"
    );
    assert!(world.entities[&archon].merging_remaining().is_some());
}

/// What one pulse of an Archon analogue at (20, 20) facing +x does to a red unit of `slug` held
/// 2.5 ahead (edge to edge within its range 3) and, when `neighbour`, to a Zergling analogue
/// whose edge lies 0.725 beyond the target's centre (the 1.0 zone, a quarter). Returns the losses
/// of life and shields of the target and the neighbour once the first lands.
fn pulse(slug: &str, neighbour: bool) -> (SimScalar, SimScalar) {
    let mut world = world(16);
    let archon = world
        .spawn_unit_facing(kind(&world, ARCHON), BLUE, at(20.0, 20.0), SimAngle::ZERO)
        .expect("spawned");
    hold(&mut world, archon);
    let target_kind = kind(&world, slug);
    let radius = world
        .catalog
        .get(target_kind)
        .expect("a row")
        .collision_radius;
    let x = 21.0 + 2.5 + radius.to_f32();
    let target = world
        .spawn_unit(target_kind, RED, at(x, 20.0))
        .expect("spawned");
    hold(&mut world, target);
    let near = neighbour.then(|| {
        let id = world
            .spawn_unit(kind(&world, ZERGLING), RED, at(x, 21.1))
            .expect("spawned");
        hold(&mut world, id);
        id
    });
    // A unit the pulse killed is gone: all it had is lost.
    let vitals = |world: &SimWorld, id: EntityId| {
        world
            .entities
            .get(&id)
            .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
    };
    let before = vitals(&world, target);
    let near_before = near.map(|id| vitals(&world, id));
    for _ in 0..40 {
        step_with(&mut world, Vec::new());
        if vitals(&world, target) < before {
            break;
        }
    }
    let lost = before - vitals(&world, target);
    let near_lost = near
        .zip(near_before)
        .map_or(SimScalar::ZERO, |(id, was)| was - vitals(&world, id));
    (lost, near_lost)
}

/// P-10: the pulse deals 35 to a Biological target and 25 to a non-Biological one, reaches air
/// units, and splashes a quarter onto a unit in its outer zone.
#[test]
fn archon_pulse() {
    let (bio, splash) = pulse(ZERGLING, true);
    assert_eq!(bio, SimScalar::from_num(35));
    assert_eq!(splash, SimScalar::from_num(8.75), "35 x 0.25");
    let (mechanical, _) = pulse(HELLION, false);
    assert_eq!(mechanical, SimScalar::from_num(25));
    let world = world(1);
    let flyer = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Air
                && arch.selectable
                && !arch.attributes.contains(AttributeFlags::BIOLOGICAL)
                && arch.life_armor == SimScalar::ZERO
                && arch.max_shields == SimScalar::ZERO
        })
        .map(|arch| arch.slug.clone())
        .expect("an unarmoured air row");
    let (air, _) = pulse(&flyer, false);
    assert_eq!(air, SimScalar::from_num(25), "{flyer}");
}

const DREADNOUGHT: &str = "star_dreadnought";
const ULTRALISK: &str = "stag_behemoth";

/// The index of `unit`'s ability named `name`.
fn ability_index(world: &SimWorld, unit: EntityId, name: &str) -> u8 {
    let arch = world
        .catalog
        .get(world.entities[&unit].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == name)
        .expect("the unit has the ability");
    u8::try_from(index).expect("invariant: few abilities")
}

/// A cast command of blue's `unit` of `ability` at `target`.
fn cast_at(unit: EntityId, ability: u8, target: EntityId) -> PlayerCommand {
    command(
        BLUE,
        &[unit],
        UnitOrder::CastAbility {
            ability_index: ability,
            target_pos: None,
            target_entity: Some(target),
        },
    )
}

/// A shipped air row without weapons, armour or shields that the Dreadnought's air battery
/// strikes for its full 5, and that strikes nothing back.
fn unarmed_flyer(world: &SimWorld) -> UnitTypeId {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Air
                && arch.selectable
                && arch.weapon.is_none()
                && arch.ground_weapon.is_none()
                && arch.air_weapon.is_none()
                && arch.life_armor == SimScalar::ZERO
                && arch.max_shields == SimScalar::ZERO
                && arch.max_hp >= SimScalar::from_num(100)
                && !arch.permanently_cloaked
        })
        .map(|arch| arch.unit_type_id)
        .expect("an unarmed air row")
}

/// P-11: a Dreadnought flying past ground and air enemies fires without stopping, one battery
/// every 4 ticks in all (the batteries share the entity's one cooldown), 8 to a ground unit and
/// 5 to an air unit.
#[test]
fn dreadnought_batteries_share_a_cooldown() {
    let mut world = world(21);
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(8.0, 30.0))
        .expect("spawned");
    let ling = kind(&world, ZERGLING);
    let flyer = unarmed_flyer(&world);
    let mut ground = Vec::new();
    let mut air = Vec::new();
    for index in 0..6_u8 {
        let x = 26.0 + 2.0 * f32::from(index);
        let unit = world.spawn_unit(ling, RED, at(x, 33.0)).expect("spawned");
        hold(&mut world, unit);
        ground.push(unit);
        let unit = world.spawn_unit(flyer, RED, at(x, 27.0)).expect("spawned");
        hold(&mut world, unit);
        air.push(unit);
    }
    step_with(
        &mut world,
        vec![command(
            BLUE,
            &[ship],
            UnitOrder::Move {
                target: at(56.0, 30.0),
            },
        )],
    );
    let mut starts = Vec::new();
    let mut last_x = world.entities[&ship].position.x;
    let mut first_ground = None;
    let mut first_air = None;
    let hp =
        |world: &SimWorld, id: EntityId| world.entities.get(&id).map_or(SimScalar::ZERO, |e| e.hp);
    let ground_hp: Vec<SimScalar> = ground.iter().map(|&id| hp(&world, id)).collect();
    let air_hp: Vec<SimScalar> = air.iter().map(|&id| hp(&world, id)).collect();
    for tick in 0..300 {
        let before = world.entities[&ship].weapon_cooldown_remaining;
        step_with(&mut world, Vec::new());
        let ship_now = &world.entities[&ship];
        if ship_now.weapon_cooldown_remaining > before {
            starts.push(tick);
        }
        if !starts.is_empty() && starts.len() < 20 {
            assert!(
                ship_now.position.x > last_x,
                "tick {tick}: it flies on while it fires"
            );
        }
        last_x = ship_now.position.x;
        if first_ground.is_none() {
            first_ground = ground
                .iter()
                .zip(&ground_hp)
                .map(|(&id, &was)| was - hp(&world, id))
                .find(|lost| *lost > SimScalar::ZERO);
        }
        if first_air.is_none() {
            first_air = air
                .iter()
                .zip(&air_hp)
                .map(|(&id, &was)| was - hp(&world, id))
                .find(|lost| *lost > SimScalar::ZERO);
        }
    }
    assert!(starts.len() >= 20, "{starts:?}");
    for pair in starts[..20].windows(2) {
        assert_eq!(
            pair[1] - pair[0],
            4,
            "one battery every 4 ticks: {starts:?}"
        );
    }
    assert_eq!(first_ground, Some(SimScalar::from_num(8)));
    assert_eq!(first_air, Some(SimScalar::from_num(5)));
}

/// A refit Dreadnought at (20, 30) and a held red Ultralisk analogue whose edge lies 5 beyond
/// the ship's (inside the batteries' 6 and the cannon's 10); the world and both ids.
fn cannon_range(refit: bool) -> (SimWorld, EntityId, EntityId) {
    let mut world = world(22);
    if refit {
        world
            .research_upgrade(BLUE, "dreadnought_refit")
            .expect("the research completes");
    }
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(20.0, 30.0))
        .expect("spawned");
    hold(&mut world, ship);
    let big = kind(&world, ULTRALISK);
    let radius = world
        .catalog
        .get(big)
        .expect("a row")
        .collision_radius
        .to_f32();
    let target = world
        .spawn_unit(big, RED, at(20.0 + 1.25 + 5.0 + radius, 30.0))
        .expect("spawned");
    hold(&mut world, target);
    // Vision is read before it is first computed on the first tick: a cast waits a tick.
    idle(&mut world, 1);
    (world, ship, target)
}

/// P-12: with the refit the Cannon commits in range, holds 54 ticks while no battery launches
/// (the ship moving when ordered), launches 240 at its target and starts its 1786-tick cooldown
/// at the commit.
#[test]
fn singularity_cannon() {
    let (mut world, ship, target) = cannon_range(true);
    let index = ability_index(&world, ship, "Singularity Cannon");
    step_with(&mut world, vec![cast_at(ship, index, target)]);
    let full = world.entities[&target].hp;
    let prep = world.entities[&ship]
        .ability_prep()
        .expect("the cast holds its prep");
    assert_eq!(prep.remaining, 53, "counted once on the commit tick");
    assert_eq!(
        world.entities[&ship].ability_cooldowns[usize::from(index)],
        1786 - 1,
        "the cooldown started at the commit"
    );
    // Ordered to move during the prep: it moves, and the prep runs on.
    step_with(
        &mut world,
        vec![command(
            BLUE,
            &[ship],
            UnitOrder::Move {
                target: at(20.0, 33.0),
            },
        )],
    );
    let start = world.entities[&ship].position;
    for tick in 2..=54 {
        step_with(&mut world, Vec::new());
        assert_eq!(
            world.entities[&target].hp, full,
            "tick {tick}: nothing launched"
        );
        if tick < 54 {
            assert!(
                world.entities[&ship].ability_prep().is_some(),
                "tick {tick}"
            );
        }
    }
    assert!(
        world.entities[&ship].position != start,
        "the ship moved during the prep"
    );
    assert!(
        world.entities[&ship].ability_prep().is_none(),
        "launched on tick 54"
    );
    let mut landed = None;
    for tick in 0..30 {
        step_with(&mut world, Vec::new());
        let lost = full - world.entities[&target].hp;
        if lost >= SimScalar::from_num(240) {
            landed = Some((tick, lost));
            break;
        }
    }
    let (_, lost) = landed.expect("the cannon lands");
    assert!(
        lost >= SimScalar::from_num(240) && lost < SimScalar::from_num(260),
        "{lost}"
    );
}

/// P-13: without the refit the Cannon is refused; a target leaving range plus slop during the
/// prep ends the cast with the cooldown spent.
#[test]
fn singularity_cannon_refusals() {
    let (mut world, ship, target) = cannon_range(false);
    let index = ability_index(&world, ship, "Singularity Cannon");
    step_with(&mut world, vec![cast_at(ship, index, target)]);
    assert!(world.entities[&ship].ability_prep().is_none(), "locked");
    assert_eq!(
        world.entities[&ship].ability_cooldowns[usize::from(index)],
        0
    );
    let (mut world, ship, _) = cannon_range(true);
    let ling = world
        .spawn_unit(kind(&world, ZERGLING), RED, at(20.0, 40.0))
        .expect("spawned");
    idle(&mut world, 1);
    step_with(&mut world, vec![cast_at(ship, index, ling)]);
    // The ship turns to face the target first (the engine default Arc 0, Q0220 U-58).
    for _ in 0..10 {
        if world.entities[&ship].ability_prep().is_some() {
            break;
        }
        step_with(&mut world, Vec::new());
    }
    assert!(world.entities[&ship].ability_prep().is_some(), "committed");
    // No unit of the roster outruns 10 + 10 in 54 ticks: the target is teleported (as a
    // `CEffectTeleport` moves a unit) beyond the ship's range plus slop.
    world
        .entities
        .get_mut(&ling)
        .expect("a unit")
        .teleport_to(at(20.0, 56.0));
    let full = world.entities[&ling].hp;
    let mut ended = None;
    for tick in 1..54 {
        step_with(&mut world, Vec::new());
        if world.entities[&ship].ability_prep().is_none() {
            ended = Some(tick);
            break;
        }
    }
    assert!(ended.is_some(), "the prep ended early");
    assert!(world.entities[&ship].ability_cooldowns[usize::from(index)] > 1700);
    idle(&mut world, 60);
    assert_eq!(
        world.entities.get(&ling).map(|e| e.hp),
        Some(full),
        "nothing launched"
    );
}

/// A cast command of blue's `unit` of `ability` at `point`.
fn cast_to(unit: EntityId, ability: u8, point: SimVec2) -> PlayerCommand {
    command(
        BLUE,
        &[unit],
        UnitOrder::CastAbility {
            ability_index: ability,
            target_pos: Some(point),
            target_entity: None,
        },
    )
}

/// Whether `unit` bears the status `name`.
fn bears(world: &SimWorld, unit: EntityId, name: &str) -> bool {
    let id = world
        .catalog
        .spells()
        .status_id(name)
        .expect("a shipped status");
    world.effects().has_status(unit, id)
}

/// Orders blue's Dreadnought `ship` to Fold Jump to `point` and steps until the cast commits
/// (the ship first turns to face the point, the engine default Arc 0); returns the ticks the
/// command and the turn took.
fn jump(world: &mut SimWorld, ship: EntityId, point: SimVec2) -> u32 {
    let index = ability_index(world, ship, "Fold Jump");
    step_with(world, vec![cast_to(ship, index, point)]);
    let mut ticks = 1;
    while world.entities[&ship].ability_finish().is_none() {
        assert!(ticks < 20, "the jump commits");
        step_with(world, Vec::new());
        ticks += 1;
    }
    ticks
}

/// P-14: the Fold Jump holds the ship 25 ticks (damage taken), then 11 invulnerable and
/// untargetable, teleports it to the point, 86 in transit and 11 arriving: 133 in all, through
/// which the order holds it; enemies lose it as a target on tick 26; its cooldown is 1786.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one timeline, stage by stage; tests are exempt (charter §2.4)"
)]
fn fold_jump_timeline() {
    let mut world = world(31);
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(12.0, 12.0))
        .expect("spawned");
    let marine = kind(&world, MARINE);
    let shooters: Vec<EntityId> = [(16.0, 12.0), (12.0, 16.0)]
        .into_iter()
        .map(|(x, y)| {
            let id = world.spawn_unit(marine, RED, at(x, y)).expect("spawned");
            hold(&mut world, id);
            id
        })
        .collect();
    idle(&mut world, 1);
    let index = ability_index(&world, ship, "Fold Jump");
    let goal = at(50.0, 50.0);
    jump(&mut world, ship, goal);
    // Tick 1 of the jump is the commit's; a cast that commits in the movement phase, after its
    // turn, has not yet been counted down that tick.
    let cooldown = world.entities[&ship].ability_cooldowns[usize::from(index)];
    assert!((1785..=1786).contains(&cooldown), "{cooldown}");
    assert!(bears(&world, ship, "fold_charge"));
    let start = world.entities[&ship].position;
    let hp_at_commit = world.entities[&ship].hp;
    let mut tick = 1;
    while tick < 25 {
        step_with(&mut world, Vec::new());
        tick += 1;
        assert_eq!(world.entities[&ship].position, start, "tick {tick}: held");
    }
    assert!(
        world.entities[&ship].hp < hp_at_commit,
        "struck while it charges"
    );
    step_with(&mut world, Vec::new());
    tick += 1;
    assert_eq!(tick, 26);
    assert!(bears(&world, ship, "fold_out"), "out from tick 26");
    let hp_out = world.entities[&ship].hp;
    step_with(&mut world, Vec::new());
    tick += 1;
    for &shooter in &shooters {
        let target = world.entities[&shooter]
            .order_queue
            .front()
            .and_then(|order| match order {
                UnitOrder::AttackTarget { target, .. } => Some(*target),
                _ => None,
            });
        assert_ne!(
            target,
            Some(ship),
            "an untargetable ship is lost as a target"
        );
    }
    while !bears(&world, ship, "fold_transit") {
        assert_eq!(
            world.entities[&ship].position, start,
            "tick {tick}: not yet moved"
        );
        step_with(&mut world, Vec::new());
        tick += 1;
    }
    assert_eq!(
        tick, 37,
        "the teleport at the out's end: ticks 1-25 charge, 26-36 out"
    );
    assert!(
        world.entities[&ship].position.distance(goal) < SimScalar::from_num(1),
        "at the point: {:?}",
        world.entities[&ship].position
    );
    let landed = world.entities[&ship].position;
    while world.entities[&ship].ability_finish().is_some() {
        assert!(tick < 200);
        assert_eq!(world.entities[&ship].position, landed, "tick {tick}: held");
        assert_eq!(
            world.entities[&ship].hp, hp_out,
            "tick {tick}: invulnerable"
        );
        if tick == 122 {
            assert!(bears(&world, ship, "fold_transit"));
        }
        if tick == 123 {
            assert!(bears(&world, ship, "fold_in"), "arriving from 36 + 86 + 1");
        }
        step_with(&mut world, Vec::new());
        tick += 1;
    }
    assert_eq!(tick, 133, "held on ticks 1 to 133");
    step_with(&mut world, Vec::new());
    assert!(!bears(&world, ship, "fold_in"), "arrived: 123 + 11");
    // Orders reach the ship again.
    step_with(
        &mut world,
        vec![command(
            BLUE,
            &[ship],
            UnitOrder::Move {
                target: at(40.0, 40.0),
            },
        )],
    );
    idle(&mut world, 5);
    assert_ne!(world.entities[&ship].position, landed);
}

/// P-15: a jump to a point off the map within 10 of it lands on the map within its placement
/// range of the nearest point; one farther off lands nowhere and the ship stays.
#[test]
fn fold_jump_placement() {
    let mut world = world(32);
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(20.0, 32.0))
        .expect("spawned");
    idle(&mut world, 1);
    jump(&mut world, ship, at(70.0, 32.0));
    let teleports = idle_teleports(&mut world, 40, ship);
    let landed = world.entities[&ship].position;
    assert!(landed.x <= SimScalar::from_num(64) && landed.x > SimScalar::from_num(49));
    assert!(landed.distance(at(64.0, 32.0)) <= SimScalar::from_num(15));
    // Plan `2026-11-05-sc2-deviation-fixes` Amendment 32 (N-32-1): the `Teleport` node's move
    // publishes one teleport event of the jump, from where the ship stood to where it landed.
    let index = ability_index(&world, ship, "Fold Jump");
    assert_eq!(
        teleports,
        [([20.0, 32.0], [landed.x.to_f32(), landed.y.to_f32()], index)]
    );
    let mut world = self::world(33);
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(20.0, 32.0))
        .expect("spawned");
    idle(&mut world, 1);
    let index = ability_index(&world, ship, "Fold Jump");
    step_with(&mut world, vec![cast_to(ship, index, at(90.0, 32.0))]);
    let teleports = idle_teleports(&mut world, 60, ship);
    assert!(
        world.entities[&ship].position.distance(at(20.0, 32.0)) < SimScalar::from_num(1),
        "nothing moves the ship 26 off the map: {:?}",
        world.entities[&ship].position
    );
    assert_eq!(teleports, [], "a jump that lands nowhere publishes nothing");
}

/// Steps `world` `ticks` times with no commands, as [`idle`] does, and returns the teleport
/// events of `unit` its snapshots published: where it left and landed (`[x, y]`, world units)
/// and the index of the ability whose teleport moved it.
fn idle_teleports(
    world: &mut SimWorld,
    ticks: u32,
    unit: EntityId,
) -> Vec<([f32; 2], [f32; 2], u8)> {
    let mut found = Vec::new();
    for _ in 0..ticks {
        let snapshot = world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        let diagnostics: Vec<_> = world.drain_diagnostics().collect();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        found.extend(
            snapshot
                .combat_events
                .iter()
                .filter_map(|event| match event {
                    sim_types::CombatEventVisual::Teleport {
                        from,
                        to,
                        entity,
                        source,
                        ..
                    } if *entity == unit => {
                        Some(([from[0], from[1]], [to[0], to[1]], source.ability))
                    }
                    _ => None,
                }),
        );
    }
    found
}

#[path = "support/effect_world.rs"]
mod effect_world;

/// Scratch statuses of P-16: "first" lasts 5 ticks and expires into "second".
const EXPIRY_STATUSES: &str = r#"
    (name: "first", duration_ticks: 5.0, expire_effect: Some("mark_second")),
    (name: "second", duration_ticks: 50.0)
"#;
const EXPIRY_EFFECTS: &str = r#"
    (name: "apply_first", node: ApplyStatus((status: "first"))),
    (name: "mark_second", node: ApplyStatus((status: "second"))),
    (name: "drop_first", node: RemoveStatus((status: "first")))
"#;

/// P-16: an expire effect runs when its status runs out by itself, not when it is removed; a
/// chain of expire effects that comes back to its status is refused at load.
#[test]
fn expire_effects_run_on_natural_expiry_only() {
    let mut world = effect_world::world(EXPIRY_STATUSES, EXPIRY_EFFECTS);
    let ran = effect_world::unit(&mut world, 0, 20, 20);
    let removed = effect_world::unit(&mut world, 0, 30, 20);
    for unit in [ran, removed] {
        let context = effect_world::context(&world, None, sim_types::EffectTarget::Unit(unit));
        effect_world::run(&mut world, "apply_first", context);
    }
    effect_world::step(&mut world);
    let context = effect_world::context(&world, None, sim_types::EffectTarget::Unit(removed));
    effect_world::run(&mut world, "drop_first", context);
    for _ in 0..8 {
        effect_world::step(&mut world);
    }
    assert!(
        bears(&world, ran, "second"),
        "ran out: its expire effect ran"
    );
    assert!(!bears(&world, removed, "second"), "removed: nothing ran");
    let cycle = sim_fixtures::spells_with(
        r#"(statuses: [(name: "first", duration_ticks: 5.0, expire_effect: Some("again"))])"#,
        r#"(effects: [(name: "again", node: ApplyStatus((status: "first")))])"#,
    );
    assert!(
        cycle.is_err(),
        "an expire chain back to its status is refused"
    );
    let teleport = |ranges: &str| {
        sim_fixtures::spells_with(
            "(statuses: [])",
            &format!(r#"(effects: [(name: "hop", node: Teleport((unit: Caster, {ranges})))])"#),
        )
    };
    assert!(teleport("placement_range: 15.0, spawn_range: 10.0").is_ok());
    assert!(teleport("placement_range: -1.0, spawn_range: 10.0").is_err());
    assert!(teleport("placement_range: 15.0, spawn_range: -1.0").is_err());
}

/// P-18 (U-68 (a)): a Dreadnought following a unit rests by it and walks again only once the
/// unit has moved more than the world's follow slop of 1 from where it stood.
#[test]
fn dreadnought_follows_with_world_slop() {
    let mut world = world(34);
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(20.0, 20.0))
        .expect("spawned");
    let leader = world
        .spawn_unit(kind(&world, MARINE), BLUE, at(26.0, 20.0))
        .expect("spawned");
    hold(&mut world, leader);
    step_with(
        &mut world,
        vec![command(
            BLUE,
            &[ship],
            UnitOrder::Follow {
                target: leader,
                kind: sim_types::FollowKind::Move,
            },
        )],
    );
    // Rest by the leader.
    let mut rested = None;
    for _ in 0..300 {
        let before = world.entities[&ship].position;
        step_with(&mut world, Vec::new());
        if world.entities[&ship].position == before {
            rested = Some(before);
            break;
        }
    }
    let rested = rested.expect("the ship comes to rest by its leader");
    idle(&mut world, 3);
    let anchor = world.entities[&leader].position;
    world
        .entities
        .get_mut(&leader)
        .expect("a unit")
        .teleport_to(anchor + at(0.0, 0.9));
    idle(&mut world, 10);
    assert_eq!(
        world.entities[&ship].position, rested,
        "0.9 is within the slop of 1"
    );
    world
        .entities
        .get_mut(&leader)
        .expect("a unit")
        .teleport_to(anchor + at(0.0, 2.5));
    idle(&mut world, 30);
    assert_ne!(
        world.entities[&ship].position, rested,
        "beyond the slop it walks again"
    );
    assert_eq!(
        world.catalog.movement_rules().follow_range_slop(),
        SimScalar::ONE
    );
}

/// Plan §5, §10 (WP6): a completed merge is offered for one tick with its owner, its two sources
/// and the merged unit; the owner's view lists the forming unit's progress over the merge's
/// whole 215 ticks, and another player's view does not.
#[test]
fn a_merge_and_its_forming_are_published() {
    let mut world = world(41);
    let elder = kind(&world, ELDER);
    let a = world
        .spawn_unit(elder, BLUE, at(18.0, 20.0))
        .expect("spawned");
    let b = world
        .spawn_unit(elder, BLUE, at(22.0, 20.0))
        .expect("spawned");
    merge(&mut world, &[a, b], None).expect("the merge is admitted");
    let mut ticks = 0;
    while world.completed_merges().is_empty() {
        assert!(ticks < 80, "the pair meets");
        step_with(&mut world, Vec::new());
        ticks += 1;
    }
    let archon = units_of(&world, ARCHON)[0];
    let merged = world.completed_merges()[0];
    assert_eq!(merged.owner, BLUE);
    assert_eq!(merged.into, archon);
    let mut sources = merged.sources;
    sources.sort_unstable();
    assert_eq!(sources, [a.min(b), a.max(b)]);
    let mut view = sim_types::PlayerView::default();
    world.write_player_view(BLUE, &mut view);
    let forming = *view.forming_of(archon).expect("the owner sees it form");
    assert_eq!(
        forming.total_ticks, 215,
        "Info Time 12 Normal s, rounded up"
    );
    assert!(forming.remaining_ticks >= 213 && forming.remaining_ticks <= 215);
    world.write_player_view(RED, &mut view);
    assert!(view.forming.is_empty(), "another player sees no progress");
    step_with(&mut world, Vec::new());
    assert!(world.completed_merges().is_empty(), "offered on one tick");
    idle(&mut world, 107);
    world.write_player_view(BLUE, &mut view);
    let left = view
        .forming_of(archon)
        .expect("still forming")
        .remaining_ticks;
    assert!((97..=118).contains(&left), "{left}");
    idle(&mut world, 120);
    world.write_player_view(BLUE, &mut view);
    assert!(view.forming_of(archon).is_none(), "formed");
}

/// Plan §5, §10 (WP6): the Cannon's prep is published with its 54-tick whole; a Fold Jump's
/// untargetable stages raise the bubble's `untargetable` flag, and only those.
#[test]
fn a_prep_and_an_untargetable_ship_are_published() {
    let (mut gunner, ship, target) = cannon_range(true);
    let index = ability_index(&gunner, ship, "Singularity Cannon");
    step_with(&mut gunner, vec![cast_at(ship, index, target)]);
    let mut view = sim_types::PlayerView::default();
    gunner.write_player_view(BLUE, &mut view);
    let prep = *view.ability_prep(ship).expect("the prep is listed");
    assert_eq!(prep.ability_index, index);
    assert_eq!((prep.remaining_ticks, prep.total_ticks), (53, 54));
    gunner.write_player_view(RED, &mut view);
    assert_eq!(view.ability_preps, []);

    let mut world = world(43);
    let ship = world
        .spawn_unit(kind(&world, DREADNOUGHT), BLUE, at(12.0, 12.0))
        .expect("spawned");
    idle(&mut world, 1);
    let flagged = |world: &mut SimWorld| {
        world
            .build_render_snapshot()
            .bubbles
            .iter()
            .find(|bubble| bubble.entity_id == ship)
            .is_some_and(|bubble| bubble.status.untargetable)
    };
    assert!(!flagged(&mut world));
    jump(&mut world, ship, at(50.0, 50.0));
    let mut flagged_ticks = 0;
    for tick in 0..140 {
        let shown = flagged(&mut world);
        assert_eq!(
            shown,
            world.entities[&ship].status_modifiers().untargetable,
            "tick {tick}: the flag is the rule's"
        );
        flagged_ticks += u32::from(shown);
        step_with(&mut world, Vec::new());
    }
    assert!(
        flagged_ticks >= 100,
        "out, transit and arrival: {flagged_ticks}"
    );
    assert!(!flagged(&mut world), "targetable again after the jump");
}

/// Plan §7.2, battle 50's second clause: on every matrix seed of record no Worker analogue is
/// struck before the jump's hold ends on tick 133.
#[test]
fn battle_50_strikes_no_worker_before_the_arrival() {
    use sim_fixtures::matchup::{BattleRun, Matrix, MATRIX_RON};
    let matrix = Matrix::from_ron_str(MATRIX_RON).expect("the shipped matrix parses");
    let battle = matrix
        .battle("50_dreadnought_jumps_onto_workers")
        .expect("battle 50");
    for &seed in &matrix.seeds {
        let mut run = BattleRun::new(
            battle,
            sim_fixtures::shipped_catalogs(),
            seed,
            matrix.jitter_for(seed),
        )
        .expect("the battle sets up");
        let full: Vec<SimScalar> = run.red.iter().map(|id| run.world.entities[id].hp).collect();
        while run.ticks_played() < 133 {
            assert!(run.step().is_empty(), "seed {seed}: no diagnostic");
            for (id, hp) in run.red.iter().zip(&full) {
                assert_eq!(
                    run.world.entities.get(id).map(|worker| worker.hp),
                    Some(*hp),
                    "seed {seed}, tick {}: worker {id:?} struck",
                    run.ticks_played()
                );
            }
        }
    }
}
