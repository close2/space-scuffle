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
        assert_eq!(morphed.position, start, "it stood while it morphed");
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
    let units: Vec<EntityId> = (0..4)
        .map(|i| {
            world
                .spawn_unit(hellion, BLUE, at(20.0 + 2.0 * i as f32, 20.0))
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
