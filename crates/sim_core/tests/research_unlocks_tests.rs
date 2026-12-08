//! Behavioural tests for the researches of plan `2026-11-05-sc2-deviation-fixes` Amendment 31
//! (B-68): the capability mechanics they need, each on scratch data.
//!
//! # Responsibility
//! Pins the acceptance properties P-1 to P-14 of A31.5:
//! - **M1** (P-1 to P-3): a research re-times a mode's channels (`ModifyModeTiming`).
//! - **M2** (P-4 to P-7): a transient cloak mode (`AbilitySpec::transient`).
//! - **M3** (P-8, P-9): a teleport places within its range and runs an effect after the move.
//! - **M4** (P-10): a status suppresses attacks only.
//! - **M5** (P-11, P-12): an instant ability runs an effect on its caster; a status may speed up.
//! - **Locks** (P-13) and the shipped catalog's inert researches (P-14).
//!
//! # How it fits
//! Each test builds a world on the shipped catalogs (`sim_fixtures::world`), registers the
//! scratch archetypes of this file into it and installs scratch upgrades, statuses and effects,
//! then drives the world through its public API (`SimWorld::step` with player commands, or
//! `execute_ability`) and reads the entities.
//!
//! # Invariants
//! No shipped unit slug is named: every archetype a test casts with is written here, and a
//! shipped structure is found by its shape only, to stand as the upgrades' research site. Ticks
//! are simulation ticks (25 per Faster second); distances are world units.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::doc_markdown
)]

use sim_core::catalog::UnitCatalog;
use sim_core::upgrades::UpgradeCatalog;
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Faction of every scratch archetype and upgrade.
const FACTION: &str = "automaton_directorate";

/// Added to every scratch upgrade id, past the shipped ids.
const UPGRADE_ID_BASE: u32 = 10_000;

/// The fields of a scratch archetype that tests vary.
struct Scratch<'a> {
    slug: &'a str,
    id: u16,
    max_speed: f32,
    max_energy: f32,
    energy_regen: f32,
    /// RON of the `weapon` field.
    weapon: &'a str,
    /// Further fields (`modes`, `abilities`), RON with a trailing comma, or empty.
    extra: &'a str,
}

impl Scratch<'_> {
    /// The archetype in the catalog's RON form.
    fn ron(&self) -> String {
        let Self {
            slug,
            id,
            max_speed,
            max_energy,
            energy_regen,
            weapon,
            extra,
        } = self;
        format!(
            r#"(
                slug: "{slug}",
                unit_type_id: {id},
                faction: "{FACTION}",
                display_name: "{slug}",
                lore: "Scratch archetype of research_unlocks_tests.rs.",
                sc2_analogue: "None",
                showcase_hero: false,
                showcase_order: None,
                shape: UnitSphere,
                silhouette: LightProngs,
                mover_type: Ground,
                attributes: (bits: 1),
                max_hp: 100.0,
                max_shields: 0.0,
                max_energy: {max_energy:.4},
                start_energy: {max_energy:.4},
                life_armor: 0.0,
                shield_armor: 0.0,
                hp_regen_per_tick: 0.0,
                shield_regen_per_tick: 0.0,
                energy_regen_per_tick: {energy_regen:.6},
                max_speed: {max_speed:.4},
                acceleration: 1000.0,
                deceleration: 1000.0,
                turn_rate_deg_per_tick: 180.0,
                collision_radius: 0.5,
                separation_radius: 0.5,
                push_priority: 20,
                sight_radius: 9.0,
                scan_range: 9.0,
                attack_target_priority: 20,
                primary_weapon: Either,
                acquire_tie_break: Closest,
                mineral_cost: 50,
                gas_cost: 0,
                supply_cost: 1,
                supply_provided: 0,
                build_time_ticks: 100,
                weapon: {weapon},
                {extra}
            )"#
        )
    }
}

/// Parses `units` (each a [`Scratch::ron`]) as a catalog of their own, so the loader validates
/// them as it validates `units.ron`.
fn parse_units(units: &[String]) -> Result<UnitCatalog, SimCoreError> {
    UnitCatalog::from_ron_str(
        &sim_fixtures::shipped_factions(),
        &format!("(units: [{}])", units.join(", ")),
    )
}

/// The slug of a shipped structure, found by its shape, to stand as a research site.
fn research_site(world: &SimWorld) -> String {
    world
        .catalog
        .archetypes()
        .find(|archetype| matches!(archetype.shape, ShapeKind::BuildingDome { .. }))
        .map(|archetype| archetype.slug.clone())
        .expect("the shipped catalog has a structure")
}

/// The RON of an upgrade catalog whose upgrades are `(id, slug, effects RON)`, each researched
/// at `site`; each id is offset by [`UPGRADE_ID_BASE`] past the shipped ids.
fn upgrades_ron(site: &str, upgrades: &[(u32, &str, &str)]) -> String {
    let rows: Vec<String> = upgrades
        .iter()
        .map(|(id, slug, effects)| {
            let id = UPGRADE_ID_BASE + id;
            format!(
                r#"(upgrade_id: {id}, slug: "{slug}", name: "{slug}", display_name: "{slug}",
                    faction: "{FACTION}", level: 1, mineral_cost: 0, gas_cost: 0,
                    research_ticks: 1, researched_at: "{site}", effects: [{effects}])"#
            )
        })
        .collect();
    format!("(upgrades: [{}])", rows.join(", "))
}

/// A flat 40 × 40 world on the shipped catalogs, seeded with `seed`, with the scratch `units`
/// registered and the upgrade catalog replaced by `upgrades` (see [`upgrades_ron`]), validated
/// against the merged unit catalog as the runtime loader validates it.
fn world_with(
    seed: u64,
    units: &[String],
    upgrades: &[(u32, &str, &str)],
) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, seed);
    for archetype in parse_units(units)?.archetypes() {
        world.catalog.register(archetype.clone());
    }
    let site = research_site(&world);
    let scratch = UpgradeCatalog::from_ron_str(
        &sim_fixtures::shipped_factions(),
        &upgrades_ron(&site, upgrades),
    )?;
    // The shipped structures name the shipped researches, so the scratch ones join them.
    let catalog = UpgradeCatalog::from_definitions(
        world
            .upgrade_catalog
            .upgrades()
            .chain(scratch.upgrades())
            .cloned()
            .collect::<Vec<_>>(),
    )?;
    world.catalog.validate_upgrade_references(&catalog)?;
    world.upgrade_catalog = catalog;
    Ok(world)
}

/// Spawns a unit of the archetype `slug` for `owner` at (`x`, `y`).
fn spawn(world: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a scratch archetype");
    world
        .spawn_unit(
            kind,
            PlayerId(owner),
            SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y)),
        )
        .expect("a free spot on an empty map")
}

/// Steps `world` one tick with `commands`.
fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
}

/// Steps `world` through `ticks` ticks without commands.
fn run(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step(world, Vec::new());
    }
}

// ---------------------------------------------------------------------------------------------
// M1: a research re-times a mode's channels (P-1 to P-3).
// ---------------------------------------------------------------------------------------------

/// The scratch digger: an unarmed ground unit with one mode, `dug_in`, entered in 20 ticks plus
/// up to `random` and left in 8 plus up to `random`, toggled by its ability 0.
fn digger(slug: &str, id: u16, random: f32) -> String {
    Scratch {
        slug,
        id,
        max_speed: 0.2,
        max_energy: 0.0,
        energy_regen: 0.0,
        weapon: "None",
        extra: &format!(
            r#"modes: [(
                mode_name: "dug_in",
                cast_ticks: 20,
                leave_cast_ticks: 8,
                cast_random_delay_max_ticks: {random:.4},
                leave_random_delay_max_ticks: {random:.4},
                is_immobile: true,
                unpushable: true,
                orders: (stop: true, hold_position: true, attack: None),
            )],
            abilities: [(
                name: "Dig In",
                target_kind: ToggleMode,
                energy_cost: 0.0,
                cooldown_ticks: 0,
                cast_range: 0.0,
                effect: SwitchMode(mode_name: "dug_in"),
                leave_name: Some("Dig Out"),
            )],"#
        ),
    }
    .ron()
}

/// A `ModifyModeTiming` effect on `target`'s `dug_in` mode, RON.
fn retime(target: &str, enter: i32, leave: i32, enter_max: f32, leave_max: f32) -> String {
    format!(
        r#"ModifyModeTiming(target_slug: "{target}", mode_name: "dug_in",
            cast_ticks_delta: {enter}, leave_cast_ticks_delta: {leave},
            cast_random_delay_max_delta: {enter_max:.4},
            leave_random_delay_max_delta: {leave_max:.4})"#
    )
}

/// Casts `unit`'s ability 0 and returns the channel it starts, in ticks.
fn channel(world: &mut SimWorld, unit: EntityId) -> u16 {
    assert!(
        world.execute_ability(unit, 0, None, None),
        "the switch is admitted"
    );
    world.entities[&unit].channeling_remaining_ticks
}

#[test]
fn p1_a_research_retimes_its_owners_mode_channels_only() -> TestResult {
    let units = [digger("digger", 900, 0.0), digger("other_digger", 901, 0.0)];
    let fast = retime("digger", -12, -3, 0.0, 0.0);
    let mut world = world_with(5, &units, &[(1, "quick_digging", &fast)])?;
    let mine = spawn(&mut world, "digger", 0, 10.0, 10.0);
    let theirs = spawn(&mut world, "digger", 1, 20.0, 10.0);
    let other = spawn(&mut world, "other_digger", 0, 10.0, 20.0);

    // Before the research every channel is authored.
    assert_eq!(channel(&mut world, mine), 20);
    world.research_upgrade(PlayerId(0), "quick_digging")?;
    let late = spawn(&mut world, "digger", 0, 30.0, 30.0);
    assert_eq!(
        channel(&mut world, late),
        8,
        "20 − 12, for a unit made after the research"
    );
    assert_eq!(
        channel(&mut world, theirs),
        20,
        "another player's unit is unaffected"
    );
    assert_eq!(
        channel(&mut world, other),
        20,
        "another archetype is unaffected"
    );
    run(&mut world, 20);
    assert_eq!(
        world.entities[&mine].active_mode.as_deref(),
        Some("dug_in"),
        "the channel started before the research ends as authored"
    );
    assert_eq!(channel(&mut world, mine), 5, "leaving: 8 − 3");
    Ok(())
}

#[test]
fn p1_the_random_extra_is_drawn_from_the_adjusted_maximum() -> TestResult {
    // Authored 20 + 0..=6; researched 8 + 0..=2 (maximum 6 − 4).
    let fast = retime("digger", -12, 0, -4.0, 0.0);
    let channels: Vec<u16> = (0..60)
        .map(|seed| -> Result<u16, Box<dyn std::error::Error>> {
            let mut world =
                world_with(seed, &[digger("digger", 900, 6.0)], &[(1, "quick", &fast)])?;
            world.research_upgrade(PlayerId(0), "quick")?;
            let unit = spawn(&mut world, "digger", 0, 10.0, 10.0);
            Ok(channel(&mut world, unit))
        })
        .collect::<Result<_, _>>()?;
    assert!(
        channels.iter().all(|ticks| (8..=10).contains(ticks)),
        "8 plus 0 to 2 ticks: {channels:?}"
    );
    assert!(
        channels.contains(&8) && channels.contains(&10),
        "both ends occur: {channels:?}"
    );
    Ok(())
}

#[test]
fn p2_two_retimings_of_one_mode_add_up() -> TestResult {
    let first = retime("digger", -5, -2, 0.0, 0.0);
    let second = retime("digger", -7, -1, 0.0, 0.0);
    let mut world = world_with(
        5,
        &[digger("digger", 900, 0.0)],
        &[(1, "first", &first), (2, "second", &second)],
    )?;
    world.research_upgrade(PlayerId(0), "first")?;
    let unit = spawn(&mut world, "digger", 0, 10.0, 10.0);
    assert_eq!(channel(&mut world, unit), 15, "20 − 5");
    run(&mut world, 15);
    world.research_upgrade(PlayerId(0), "second")?;
    assert_eq!(channel(&mut world, unit), 5, "leaving: 8 − 2 − 1");
    run(&mut world, 5);
    assert_eq!(channel(&mut world, unit), 8, "entering: 20 − 5 − 7");
    Ok(())
}

/// Asserts that loading `upgrades` against the scratch digger is refused, naming `upgrade` and
/// a field that contains `field`.
fn assert_refused(upgrades: &[(u32, &str, &str)], upgrade: &str, field: &str) {
    let refusal = world_with(5, &[digger("digger", 900, 2.0)], upgrades).err();
    let named = refusal
        .as_ref()
        .and_then(|error| error.downcast_ref::<SimCoreError>())
        .and_then(|error| match error {
            SimCoreError::CatalogInvalidValue {
                definition, field, ..
            } => Some((definition.as_str(), field.as_str())),
            _ => None,
        });
    assert!(
        named.is_some_and(|(definition, named)| definition == upgrade && named.contains(field)),
        "{upgrade}: refused naming the upgrade and {field}, got {refusal:?}"
    );
}

#[test]
fn p2_load_rejects_a_retiming_below_zero_or_of_nothing() {
    // Each alone fits; together the entering channel would go below 0 (20 − 12 − 9).
    let a = retime("digger", -12, 0, 0.0, 0.0);
    let b = retime("digger", -9, 0, 0.0, 0.0);
    assert_refused(&[(1, "a", &a), (2, "b", &b)], "b", "cast_ticks_delta");
    let leave = retime("digger", 0, -9, 0.0, 0.0);
    assert_refused(&[(1, "leave", &leave)], "leave", "leave_cast_ticks_delta");
    let random = retime("digger", 0, 0, -2.5, 0.0);
    assert_refused(
        &[(1, "random", &random)],
        "random",
        "cast_random_delay_max_delta",
    );
    let leave_random = retime("digger", 0, 0, 0.0, -2.5);
    assert_refused(
        &[(1, "leave_random", &leave_random)],
        "leave_random",
        "leave_random_delay_max_delta",
    );
    let nobody = retime("no_such_archetype", -1, 0, 0.0, 0.0);
    assert_refused(&[(1, "nobody", &nobody)], "nobody", "target_slug");
    let no_mode = r#"ModifyModeTiming(target_slug: "digger", mode_name: "no_such_mode",
        cast_ticks_delta: -1)"#;
    assert_refused(&[(1, "no_mode", no_mode)], "no_mode", "mode_name");
    // At exactly 0 the catalog loads.
    let zero = retime("digger", -20, -8, -2.0, -2.0);
    assert!(world_with(5, &[digger("digger", 900, 2.0)], &[(1, "zero", &zero)]).is_ok());
}

#[test]
fn p3_a_shortened_random_maximum_draws_as_many_numbers() -> TestResult {
    let fast = retime("digger", -12, -3, -2.0, -1.0);
    for seed in 0..20 {
        let draws = |researched: bool| -> Result<_, Box<dyn std::error::Error>> {
            let mut world =
                world_with(seed, &[digger("digger", 900, 4.0)], &[(1, "quick", &fast)])?;
            if researched {
                world.research_upgrade(PlayerId(0), "quick")?;
            }
            let unit = spawn(&mut world, "digger", 0, 10.0, 10.0);
            // Only the casts are counted: the ticks between them run for different lengths.
            let before = world.rng.get_word_pos();
            let enter = channel(&mut world, unit);
            let mut drawn = world.rng.get_word_pos() - before;
            run(&mut world, u32::from(enter));
            let before = world.rng.get_word_pos();
            let leave = channel(&mut world, unit);
            drawn += world.rng.get_word_pos() - before;
            Ok((drawn, enter, leave))
        };
        let (plain, plain_enter, _) = draws(false)?;
        let (researched, enter, leave) = draws(true)?;
        assert_eq!(plain, researched, "seed {seed}: the same numbers are drawn");
        assert!(plain > 0, "seed {seed}: the extra is drawn");
        assert!((20..=24).contains(&plain_enter) && (8..=10).contains(&enter));
        assert!((5..=8).contains(&leave), "seed {seed}: leaving 5 + 0..=3");
    }
    Ok(())
}
