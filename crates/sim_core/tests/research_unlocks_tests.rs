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
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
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
                cargo_size: 1,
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
    world_on(map, seed, units, upgrades)
}

/// [`world_with`] on `map`.
fn world_on(
    map: GameMap,
    seed: u64,
    units: &[String],
    upgrades: &[(u32, &str, &str)],
) -> Result<SimWorld, Box<dyn std::error::Error>> {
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

/// Switches the mode of `unit`'s ability 0 (out of it when the unit is in it, else into it;
/// plan `2026-12-08-liberator-defender-viking-landing` D-1) and returns the channel it starts,
/// in ticks.
fn channel(world: &mut SimWorld, unit: EntityId) -> u16 {
    let direction = if world.entities[&unit].active_mode.is_some() {
        sim_types::ModeDirection::Leave
    } else {
        sim_types::ModeDirection::Enter
    };
    assert!(
        world.switch_mode(unit, 0, direction, None),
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

// ---------------------------------------------------------------------------------------------
// M5: an instant ability runs an effect on its caster; a status may speed up (P-11, P-12).
// ---------------------------------------------------------------------------------------------

/// The scratch statuses of M5: a sprint doubling the speed for 10 ticks and a mire quartering it.
const SPRINT_STATUSES: &str = r#"(statuses: [
    (name: "scratch_sprint", duration_ticks: 10.0, move_speed_factor: 2.0),
    (name: "scratch_mire", duration_ticks: 40.0, move_speed_factor: 0.25),
])"#;

/// The scratch effects of M5: each applies one of [`SPRINT_STATUSES`] to its target unit.
const SPRINT_EFFECTS: &str = r#"(effects: [
    (name: "scratch_sprint", node: ApplyStatus((status: "scratch_sprint"))),
    (name: "scratch_mire", node: ApplyStatus((status: "scratch_mire"))),
])"#;

/// The scratch sprinter: a ground unit of speed 0.2 per tick whose ability 0, "Sprint", runs
/// `scratch_sprint` on itself (cooldown 50) and ability 1, "Mire", runs `scratch_mire` on itself.
fn sprinter() -> String {
    Scratch {
        slug: "sprinter",
        id: 902,
        max_speed: 0.2,
        max_energy: 0.0,
        energy_regen: 0.0,
        weapon: "None",
        extra: r#"abilities: [
            (name: "Sprint", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 50,
             cast_range: 0.0, effect: Effect("scratch_sprint")),
            (name: "Mire", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 0,
             cast_range: 0.0, effect: Effect("scratch_mire")),
        ],"#,
    }
    .ron()
}

/// A world of [`world_with`] whose spell catalog also holds `statuses` and `effects`, installed
/// after the scratch units so their abilities are checked against it.
fn world_with_spells(
    seed: u64,
    units: &[String],
    upgrades: &[(u32, &str, &str)],
    (statuses, effects): (&str, &str),
) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let mut world = world_with(seed, units, upgrades)?;
    world
        .catalog
        .set_spell_catalog(sim_fixtures::spells_with(statuses, effects)?)?;
    Ok(world)
}

/// A non-queued cast of `unit`'s ability `index` by player 0, without targets.
fn cast_now(unit: EntityId, index: u8) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: sim_types::UnitOrder::CastAbility {
            ability_index: index,
            target_pos: None,
            target_entity: None,
        },
        queue: false,
    }
}

/// A move order of player 0 for `unit` to (`x`, `y`).
fn move_to(unit: EntityId, x: f32, y: f32) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: sim_types::UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y)),
        },
        queue: false,
    }
}

/// The distance `unit` moved over one step of `world` with `commands`, world units.
fn stride(world: &mut SimWorld, unit: EntityId, commands: Vec<PlayerCommand>) -> f64 {
    let before = world.entities[&unit].position;
    step(world, commands);
    let after = world.entities[&unit].position;
    f64::from((after - before).length().to_f32())
}

#[test]
fn p11_an_instant_effect_runs_on_its_caster_and_doubles_its_speed() -> TestResult {
    let mut world = world_with_spells(7, &[sprinter()], &[], (SPRINT_STATUSES, SPRINT_EFFECTS))?;
    let unit = spawn(&mut world, "sprinter", 0, 4.0, 20.0);
    step(&mut world, vec![move_to(unit, 36.0, 20.0)]);
    for _ in 0..5 {
        let base = stride(&mut world, unit, Vec::new());
        assert!(
            (base - 0.2).abs() < 1e-4,
            "walking at its base speed: {base}"
        );
    }
    let orders = world.entities[&unit].order_queue.clone();
    let fast = stride(&mut world, unit, vec![cast_now(unit, 0)]);
    let entity = &world.entities[&unit];
    assert_eq!(entity.order_queue, orders, "the cast leaves the orders");
    assert_eq!(
        entity.status_modifiers().move_speed_factor,
        SimScalar::from_num(2),
        "the status is on the caster from the command's tick"
    );
    assert_eq!(
        entity.ability_cooldowns[0], 49,
        "the cooldown started on the command's tick and has counted that tick"
    );
    let mut strides = vec![fast];
    for _ in 0..14 {
        strides.push(stride(&mut world, unit, Vec::new()));
    }
    let doubled = strides.iter().filter(|s| (**s - 0.4).abs() < 1e-4).count();
    assert_eq!(
        doubled, 10,
        "twice the base speed for the status's 10 ticks: {strides:?}"
    );
    assert!(
        strides[..10].iter().all(|s| (s - 0.4).abs() < 1e-4)
            && strides[10..].iter().all(|s| (s - 0.2).abs() < 1e-4),
        "fast from the command's tick, then the base speed again: {strides:?}"
    );
    Ok(())
}

#[test]
fn p12_a_speed_factor_above_one_loads_a_negative_one_does_not_and_factors_multiply() -> TestResult {
    let negative = sim_fixtures::spells_with(
        r#"(statuses: [(name: "scratch_reverse", duration_ticks: 1.0, move_speed_factor: -1.0)])"#,
        "(effects: [])",
    );
    assert!(
        matches!(
            negative,
            Err(SimCoreError::SpellCatalog(
                sim_core::catalog::CatalogError::InvalidStatus { .. }
            ))
        ),
        "a negative factor is refused: {negative:?}"
    );
    let mut world = world_with_spells(7, &[sprinter()], &[], (SPRINT_STATUSES, SPRINT_EFFECTS))?;
    let unit = spawn(&mut world, "sprinter", 0, 4.0, 20.0);
    assert!(world.execute_ability(unit, 1, None, None), "the mire");
    assert!(world.execute_ability(unit, 0, None, None), "the sprint");
    assert_eq!(
        world.entities[&unit].status_modifiers().move_speed_factor,
        SimScalar::HALF,
        "0.25 × 2"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Locks and the shipped catalog's inert researches (P-13, P-14).
// ---------------------------------------------------------------------------------------------

/// The shipped catalogs, loaded through the runtime path the binaries use.
fn runtime_catalogs() -> sim_core::catalog::RuntimeCatalogs {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
    sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)
        .expect("the shipped catalogs load")
}

/// The shipped researches that may still have no effect, each with the register row or plan
/// that keeps it (plan `2026-11-05-sc2-deviation-fixes` Amendment 31, A31.10). A research that
/// gains an effect leaves this list; a new inert research fails P-14 until it is listed here.
const DEFERRED_INERT: [(&str, &str); 3] = [
    (
        "smart_servos",
        "B-68: WP-S, after the Viking analogue's Assault Mode",
    ),
    (
        "tunneling_claws",
        "B-68 and B-38: no Zerg burrow but the Lurker's",
    ),
    (
        "advanced_ballistics",
        "plan 2026-12-08-liberator-defender-viking-landing F-1",
    ),
];

#[test]
fn p14_no_shipped_research_is_inert_unless_a_morph_requires_it_or_it_is_deferred() {
    let catalogs = runtime_catalogs();
    let morph_required: Vec<&str> = catalogs
        .units
        .archetypes()
        .flat_map(|archetype| &archetype.capabilities.morphs)
        .flat_map(|morph| &morph.requires_upgrades)
        .map(String::as_str)
        .collect();
    // A derived faction's upgrades are their sources' (`coven_catalog_tests.rs`), so a deferred
    // research is listed once, by its authored slug.
    let factions = catalogs.units.factions();
    let inert: Vec<&str> = catalogs
        .upgrades
        .upgrades()
        .filter(|upgrade| !factions.is_derived(upgrade.faction))
        .filter(|upgrade| upgrade.effects.is_empty())
        .map(|upgrade| upgrade.slug.as_str())
        .filter(|slug| !morph_required.contains(slug))
        .collect();
    let mut deferred: Vec<&str> = DEFERRED_INERT.iter().map(|(slug, _)| *slug).collect();
    deferred.sort_unstable();
    let mut found = inert.clone();
    found.sort_unstable();
    assert_eq!(
        found, deferred,
        "the inert researches are exactly the deferred ones"
    );
    assert!(
        !morph_required.is_empty(),
        "a morph requires a research (Warp Gate)"
    );
}

#[test]
fn p14_the_dropped_research_is_gone_from_every_list() {
    let catalogs = runtime_catalogs();
    let dropped = "microbial_shroud";
    assert!(catalogs.upgrades.get_by_slug(dropped).is_none());
    assert!(catalogs.units.archetypes().all(|archetype| !archetype
        .researches_upgrades
        .iter()
        .any(|slug| slug == dropped)));
}

#[test]
fn p13_every_unlocked_ability_is_refused_and_shown_locked_until_researched() -> TestResult {
    let catalogs = runtime_catalogs();
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut checked = 0;
    for upgrade in catalogs.upgrades.upgrades() {
        for effect in &upgrade.effects {
            let sim_types::UpgradeEffect::UnlockAbility {
                target_slug,
                ability_slug,
            } = effect
            else {
                continue;
            };
            let mut world = SimWorld::with_catalogs(
                map.clone(),
                3,
                catalogs.units.clone(),
                catalogs.upgrades.clone(),
            )?;
            let archetype = world
                .catalog
                .get_by_slug(target_slug)
                .ok_or("an unlock names a shipped archetype")?;
            let Some(index) = archetype
                .abilities
                .iter()
                .position(|ability| ability.name == *ability_slug)
            else {
                continue; // a capability unlock (overclock, attack dash), not an ability
            };
            // A mode is ordered by its directional switch (plan
            // `2026-12-08-liberator-defender-viking-landing` D-1).
            let switch = matches!(
                archetype.abilities[index].effect,
                sim_types::AbilityEffectSpec::SwitchMode { .. }
            );
            // A unit-targeted cast (Neural Parasite, plan `2026-12-08-control-spells` WP3) names
            // an enemy of the same archetype beside its caster; any other cast names a point.
            let unit_target = archetype.abilities[index].target_kind
                == sim_types::AbilityTargetKind::TargetEntity;
            let index = u8::try_from(index)?;
            let kind = archetype.unit_type_id;
            let max_energy = archetype.max_energy;
            let at = |x: i32| SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(32));
            let early = world.spawn_unit(kind, PlayerId(0), at(20))?;
            world.entities.get_mut(&early).ok_or("spawned")?.energy = max_energy;
            let point = (!unit_target).then(|| at(24));
            let enemy = |world: &mut SimWorld,
                         x: i32|
             -> Result<Option<EntityId>, Box<dyn std::error::Error>> {
                if !unit_target {
                    return Ok(None);
                }
                let id = world.spawn_unit(kind, PlayerId(1), at(x))?;
                world.update_vision();
                Ok(Some(id))
            };
            let early_target = enemy(&mut world, 24)?;
            let lock = sim_types::AbilityLockView {
                unit_type: kind,
                ability_index: index,
            };
            let mut view = sim_types::PlayerView::default();
            world.write_player_view(PlayerId(0), &mut view);
            assert!(
                view.ability_locks.contains(&lock),
                "{ability_slug} of {target_slug} is shown locked"
            );
            let accepts = |world: &SimWorld, unit: EntityId, target: Option<EntityId>| {
                if switch {
                    world.switch_order_admission(
                        unit,
                        index,
                        sim_types::ModeDirection::Enter,
                        None,
                        false,
                    ) == Ok(true)
                } else {
                    world.would_accept_cast_order(unit, index, point, target)
                }
            };
            assert!(
                !accepts(&world, early, early_target),
                "{ability_slug} of {target_slug} is refused before {}",
                upgrade.slug
            );
            world.research_upgrade(PlayerId(0), &upgrade.slug)?;
            let late = world.spawn_unit(kind, PlayerId(0), at(40))?;
            world.entities.get_mut(&late).ok_or("spawned")?.energy = max_energy;
            let late_target = enemy(&mut world, 44)?;
            world.write_player_view(PlayerId(0), &mut view);
            assert!(
                !view.ability_locks.contains(&lock),
                "{ability_slug} shown unlocked"
            );
            for (unit, target) in [(early, early_target), (late, late_target)] {
                assert!(
                    accepts(&world, unit, target),
                    "{ability_slug} of {target_slug} is admitted after {}",
                    upgrade.slug
                );
            }
            checked += 1;
        }
    }
    // Psionic Storm's, and Amendment 31's two cloaks, Blink, Shadow Stride and Lunge.
    assert!(
        checked >= 6,
        "the shipped ability unlocks were checked: {checked}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// M2: a transient cloak mode (P-4 to P-7).
// ---------------------------------------------------------------------------------------------

/// A scratch rifle: 10 damage every 20 ticks, up to 5 world units, in every direction.
const RIFLE: &str = r#"Some((
    name: "Scratch Rifle",
    visual_kind: Hitscan,
    target_flags: (bits: 255),
    min_range: 0.0,
    max_range: 5.0,
    firing_arc_deg: 360.0,
    acquire_arc_deg: 360.0,
    has_turret: false,
    turret_turn_rate_deg_per_tick: 0.0,
    turret_idle: Hold,
    base_damage: 10.0,
    attribute_bonuses: [],
    attacks_count: 1,
    strike_interval_ticks: 0,
    period_ticks: 20,
    damage_point_ticks: 0,
    backswing_ticks: 0,
    random_delay_ticks: (0.0, 0.0),
    splash: None,
    projectile_speed: None,
))"#;

/// The RON of the scratch cloak mode `veiled` and its transient toggle "Veil" (ability 0, 25
/// energy on, 2.0 energy per 25 ticks while on), with `mode_fields` added to the mode.
fn veil_extra(mode_fields: &str, ability_fields: &str) -> String {
    format!(
        r#"modes: [(
            mode_name: "veiled",
            cast_ticks: 0,
            leave_cast_ticks: 0,
            cast_random_delay_max_ticks: 0.0,
            leave_random_delay_max_ticks: 0.0,
            is_cloaked: true,
            energy_cost_per_second: 2.0,
            orders: (stop: true, hold_position: true, attack: Attack),
            {mode_fields}
        )],
        abilities: [(
            name: "Veil",
            target_kind: ToggleMode,
            energy_cost: 25.0,
            cooldown_ticks: 0,
            cast_range: 0.0,
            effect: SwitchMode(mode_name: "veiled"),
            leave_name: Some("Unveil"),
            transient: true,
            {ability_fields}
        )],"#
    )
}

/// The scratch cloaker (id 903): an armed ground unit of speed 0.2 with 100 energy regenerating
/// 0.0315 a tick, and the veil of [`veil_extra`].
fn cloaker(mode_fields: &str, ability_fields: &str) -> String {
    Scratch {
        slug: "cloaker",
        id: 903,
        max_speed: 0.2,
        max_energy: 100.0,
        energy_regen: 0.0315,
        weapon: RIFLE,
        extra: &veil_extra(mode_fields, ability_fields),
    }
    .ron()
}

/// The scratch watcher (id 904): a stationary armed unit without detection.
fn watcher() -> String {
    Scratch {
        slug: "watcher",
        id: 904,
        max_speed: 0.0,
        max_energy: 0.0,
        energy_regen: 0.0,
        weapon: RIFLE,
        extra: "",
    }
    .ron()
}

/// The scratch seer (id 905): a stationary unarmed detector of radius 11.
fn seer() -> String {
    Scratch {
        slug: "seer",
        id: 905,
        max_speed: 0.0,
        max_energy: 0.0,
        energy_regen: 0.0,
        weapon: "None",
        extra: "detection_radius: Some(11.0),",
    }
    .ron()
}

/// A world with the cloaker, the watcher and the seer.
fn cloak_world() -> Result<SimWorld, Box<dyn std::error::Error>> {
    world_with(9, &[cloaker("", ""), watcher(), seer()], &[])
}

/// A non-queued switch of `unit` into its veil or out of it (plan
/// `2026-12-08-liberator-defender-viking-landing` D-1).
fn veil(unit: EntityId, direction: sim_types::ModeDirection) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: sim_types::UnitOrder::SwitchMode {
            ability_index: 0,
            direction,
            target: None,
        },
        queue: false,
    }
}

/// What a transient switch must leave as it was.
#[derive(Debug, PartialEq)]
struct Kept {
    orders: Vec<sim_types::UnitOrder>,
    target: Option<EntityId>,
    holding: bool,
}

fn kept(world: &SimWorld, unit: EntityId) -> Kept {
    let entity = &world.entities[&unit];
    Kept {
        orders: entity.order_queue.iter().cloned().collect(),
        target: entity.current_target,
        holding: entity.is_holding_position,
    }
}

/// The cloaker's loaded energy regeneration and its veil's drain, per tick, as upkeep reads them.
fn regen_and_drain(world: &SimWorld) -> (SimScalar, SimScalar) {
    let arch = world
        .catalog
        .get_by_slug("cloaker")
        .expect("the scratch cloaker");
    let mode = arch.get_mode("veiled").expect("the veil");
    (
        arch.energy_regen_per_tick,
        mode.energy_cost_per_second / SimScalar::from_i32(i32::from(sim_types::TICKS_PER_SECOND)),
    )
}

#[test]
fn p4_a_transient_cloak_leaves_a_walking_units_orders_and_speed() -> TestResult {
    let mut world = cloak_world()?;
    let unit = spawn(&mut world, "cloaker", 0, 4.0, 20.0);
    step(&mut world, vec![move_to(unit, 36.0, 20.0)]);
    run(&mut world, 3);
    let before = kept(&world, unit);
    let energy = world.entities[&unit].energy;
    let walked = stride(
        &mut world,
        unit,
        vec![veil(unit, sim_types::ModeDirection::Enter)],
    );
    assert!(
        (walked - 0.2).abs() < 1e-4,
        "it walks on at full speed: {walked}"
    );
    let entity = &world.entities[&unit];
    assert!(entity.is_cloaked, "cloaked");
    assert_eq!(kept(&world, unit), before, "orders and target kept");
    let (regen, drain) = regen_and_drain(&world);
    assert_eq!(
        entity.energy,
        energy - SimScalar::from_num(25) + regen - drain,
        "25 on entering, then one tick of regeneration less drain"
    );
    let energy = entity.energy;
    let walked = stride(
        &mut world,
        unit,
        vec![veil(unit, sim_types::ModeDirection::Leave)],
    );
    assert!(
        (walked - 0.2).abs() < 1e-4,
        "leaving stops nothing: {walked}"
    );
    let entity = &world.entities[&unit];
    assert!(!entity.is_cloaked, "decloaked");
    assert_eq!(entity.energy, energy + regen, "leaving is free");
    assert_eq!(kept(&world, unit), before);
    Ok(())
}

#[test]
fn p4_a_transient_cloak_leaves_an_attack_and_hold_position() -> TestResult {
    let mut world = cloak_world()?;
    let unit = spawn(&mut world, "cloaker", 0, 10.0, 20.0);
    let enemy = spawn(&mut world, "watcher", 1, 13.0, 20.0);
    world.entities.get_mut(&enemy).ok_or("enemy")?.hp = SimScalar::from_num(1000);
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![unit],
            order: sim_types::UnitOrder::attack(enemy),
            queue: false,
        }],
    );
    run(&mut world, 5);
    let before = kept(&world, unit);
    assert_eq!(before.target, Some(enemy), "attacking");
    step(
        &mut world,
        vec![veil(unit, sim_types::ModeDirection::Enter)],
    );
    assert!(world.entities[&unit].is_cloaked);
    assert_eq!(kept(&world, unit), before, "the attack is kept");

    step(
        &mut world,
        vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![unit],
            order: sim_types::UnitOrder::HoldPosition,
            queue: false,
        }],
    );
    let holding = kept(&world, unit);
    assert!(holding.holding, "holding position");
    let at = world.entities[&unit].position;
    step(
        &mut world,
        vec![veil(unit, sim_types::ModeDirection::Leave)],
    );
    assert!(!world.entities[&unit].is_cloaked);
    assert_eq!(kept(&world, unit), holding, "Hold Position is kept");
    assert_eq!(
        world.entities[&unit].position, at,
        "and the unit does not move"
    );
    Ok(())
}

#[test]
fn p5_cloaked_energy_falls_by_regeneration_less_drain_and_runs_out_into_view() -> TestResult {
    let mut world = cloak_world()?;
    let unit = spawn(&mut world, "cloaker", 0, 10.0, 20.0);
    let watcher = spawn(&mut world, "watcher", 1, 20.0, 20.0);
    let _ = watcher;
    step(
        &mut world,
        vec![veil(unit, sim_types::ModeDirection::Enter)],
    );
    let (regen, drain) = regen_and_drain(&world);
    let mut energy = world.entities[&unit].energy;
    for _ in 0..10 {
        run(&mut world, 1);
        let now = world.entities[&unit].energy;
        assert_eq!(
            now,
            energy + regen - drain,
            "regeneration less drain each tick"
        );
        energy = now;
    }
    // Just enough for one more tick: after its regeneration the energy is the drain and a
    // little; the tick after, the little plus one regeneration is less than the drain.
    let left = drain - regen + SimScalar::from_num(0.001);
    world.entities.get_mut(&unit).ok_or("unit")?.energy = left;
    run(&mut world, 1);
    assert!(world.entities[&unit].is_cloaked, "one tick paid");
    run(&mut world, 1);
    let entity = &world.entities[&unit];
    assert!(
        !entity.is_cloaked,
        "the next tick cannot pay: the mode ends"
    );
    assert_eq!(entity.active_mode, None);
    assert_eq!(entity.energy, SimScalar::ZERO, "with no energy left");
    assert!(
        !entity.is_concealed(),
        "seen by enemies without detection from that tick"
    );
    Ok(())
}

#[test]
fn p6_an_enemy_without_detection_neither_sees_nor_targets_the_cloaked_unit() -> TestResult {
    let mut world = cloak_world()?;
    let unit = spawn(&mut world, "cloaker", 0, 10.0, 20.0);
    let full = world.entities[&unit].hp;
    step(
        &mut world,
        vec![veil(unit, sim_types::ModeDirection::Enter)],
    );
    let watcher = spawn(&mut world, "watcher", 1, 13.0, 20.0);
    run(&mut world, 30);
    assert_eq!(
        world.entities[&watcher].current_target, None,
        "not targeted"
    );
    let mut view = sim_types::PlayerView::default();
    world.write_player_view(PlayerId(1), &mut view);
    assert!(!view.revealed.contains(&unit), "not revealed to the enemy");
    assert_eq!(world.entities[&unit].hp, full, "never struck");

    let _seer = spawn(&mut world, "seer", 1, 14.0, 22.0);
    run(&mut world, 5);
    world.write_player_view(PlayerId(1), &mut view);
    assert!(view.revealed.contains(&unit), "detected, it is revealed");
    assert_eq!(
        world.entities[&watcher].current_target,
        Some(unit),
        "and targeted"
    );
    Ok(())
}

/// Asserts that loading a cloaker with `mode_fields` and `ability_fields` added is refused
/// naming a field that ends with `field`.
fn assert_transient_refused(mode_fields: &str, ability_fields: &str, field: &str) {
    let refusal = parse_units(&[cloaker(mode_fields, ability_fields)]).err();
    let named = refusal.as_ref().and_then(|error| match error {
        SimCoreError::CatalogInvalidValue {
            definition, field, ..
        } => Some((definition.as_str(), field.as_str())),
        _ => None,
    });
    assert!(
        named.is_some_and(|(definition, named)| definition == "cloaker" && named.ends_with(field)),
        "refused naming {field}, got {refusal:?}"
    );
}

#[test]
fn p7_transient_is_refused_off_a_toggle_and_on_a_mode_that_changes_the_stance() {
    assert!(
        parse_units(&[cloaker("", "")]).is_ok(),
        "the plain veil loads"
    );
    let stance_changes = [
        (
            "ground_weapon_override: Some(None),",
            "ground_weapon_override",
        ),
        ("air_weapon_override: Some(None),", "air_weapon_override"),
        ("is_immobile: true,", "is_immobile"),
        ("unpushable: true,", "unpushable"),
        ("burrowed: true,", "burrowed"),
        ("collision_class: Some(\"tall_walker\"),", "collision_class"),
        ("mover_type_override: Some(Air),", "mover_type_override"),
    ];
    for (fields, field) in stance_changes {
        assert_transient_refused(fields, "", field);
    }
    // Fields that the base veil authors are replaced by editing the RON.
    for (from, to, field) in [
        (
            "cast_ticks: 0,\n            leave",
            "cast_ticks: 3,\n            leave",
            "cast_ticks",
        ),
        (
            "leave_cast_ticks: 0,",
            "leave_cast_ticks: 3,",
            "leave_cast_ticks",
        ),
        (
            "            cast_random_delay_max_ticks: 0.0,",
            "            cast_random_delay_max_ticks: 1.0,",
            "cast_random_delay_max_ticks",
        ),
        (
            "leave_random_delay_max_ticks: 0.0,",
            "leave_random_delay_max_ticks: 1.0,",
            "leave_random_delay_max_ticks",
        ),
        (
            "orders: (stop: true, hold_position: true, attack: Attack),",
            "orders: (stop: true, hold_position: false, attack: Attack),",
            "orders",
        ),
    ] {
        let edited = cloaker("", "").replacen(from, to, 1);
        assert_ne!(edited, cloaker("", ""), "{field}: the edit applies");
        let refusal = parse_units(&[edited]).err();
        assert!(
            matches!(&refusal, Some(SimCoreError::CatalogInvalidValue { field: named, .. })
                if named.ends_with(field)),
            "{field}: refused, got {refusal:?}"
        );
    }
    // Not a toggle: a transient teleport.
    let blink = cloaker("", "")
        .replacen(
            "target_kind: ToggleMode,",
            "target_kind: TargetPosition,",
            1,
        )
        .replacen(
            "effect: SwitchMode(mode_name: \"veiled\"),\n            leave_name: Some(\"Unveil\"),",
            "effect: BlinkTeleport(max_range: 8.0, cooldown_ticks: 0),",
            1,
        );
    let refusal = parse_units(&[blink]).err();
    assert!(
        matches!(&refusal, Some(SimCoreError::CatalogInvalidValue { field, .. })
            if field.ends_with("transient")),
        "a transient teleport is refused, got {refusal:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// M3 and M4: a teleport places within its range and runs an effect; a status suppresses
// attacks (P-8 to P-10).
// ---------------------------------------------------------------------------------------------

/// The scratch statuses of M3 and M4: a daze that suppresses attacks for 10 ticks and a rot that
/// forbids teleports.
const HOP_STATUSES: &str = r#"(statuses: [
    (name: "scratch_daze", duration_ticks: 10.0, suppress_attack: true),
    (name: "scratch_rot", duration_ticks: 50.0, suppress_blink: true),
])"#;

/// The scratch effects of M3 and M4: each applies one of [`HOP_STATUSES`] to its target unit.
const HOP_EFFECTS: &str = r#"(effects: [
    (name: "scratch_daze", node: ApplyStatus((status: "scratch_daze"))),
    (name: "scratch_rot", node: ApplyStatus((status: "scratch_rot"))),
])"#;

/// The scratch hopper (id 906): an armed ground unit of speed 0.2 with 100 energy. Ability 0,
/// "Hop", teleports up to 8 exactly or within a placement range of 8 for 10 energy (cooldown
/// 30) and dazes the hopper where it lands; ability 1, "Rot", rots the hopper; ability 2, "Daze",
/// dazes it.
fn hopper() -> String {
    Scratch {
        slug: "hopper",
        id: 906,
        max_speed: 0.2,
        max_energy: 100.0,
        energy_regen: 0.0,
        weapon: RIFLE,
        extra: r#"abilities: [
            (name: "Hop", target_kind: TargetPosition, energy_cost: 10.0, cooldown_ticks: 30,
             cast_range: 0.0,
             effect: BlinkTeleport(max_range: 8.0, cooldown_ticks: 30, placement_range: 8.0,
                                   after_effect: Some("scratch_daze"))),
            (name: "Rot", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 0,
             cast_range: 0.0, effect: Effect("scratch_rot")),
            (name: "Daze", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 0,
             cast_range: 0.0, effect: Effect("scratch_daze")),
        ],"#,
    }
    .ron()
}

/// A world of `map` with the hopper and the watcher, and the hop statuses and effects.
fn hop_world(map: GameMap) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let mut world = world_on(map, 13, &[hopper(), watcher()], &[])?;
    world
        .catalog
        .set_spell_catalog(sim_fixtures::spells_with(HOP_STATUSES, HOP_EFFECTS)?)?;
    Ok(world)
}

/// The point (`x`, `y`), world units.
fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Whether `unit` carries the status called `name`.
fn carries(world: &SimWorld, unit: EntityId, name: &str) -> usize {
    let id = world.catalog.spells().status_id(name);
    world
        .effects()
        .statuses_of(unit)
        .iter()
        .filter(|active| Some(active.status) == id)
        .count()
}

/// A flat 40 × 40 map.
fn flat() -> Result<GameMap, Box<dyn std::error::Error>> {
    Ok(GameMap::new(
        40,
        40,
        MapCell::default_ground(CliffLevel(0)),
    )?)
}

#[test]
fn p8_a_point_in_range_is_landed_on_and_one_beyond_is_reached_by_placement() -> TestResult {
    let mut world = hop_world(flat()?)?;
    let unit = spawn(&mut world, "hopper", 0, 10.0, 20.0);
    step(&mut world, vec![move_to(unit, 10.0, 36.0)]);
    let queued = world.entities[&unit].order_queue.clone();
    let from = world.entities[&unit].position;
    let aim = from + SimVec2::new(SimScalar::from_num(4), SimScalar::from_num(3));
    assert!(
        world.execute_ability(unit, 0, Some(aim), None),
        "a point 5 away"
    );
    let entity = &world.entities[&unit];
    assert_eq!(entity.position, aim, "lands on the point");
    assert_eq!(entity.order_queue, queued, "the queued orders survive");
    assert_eq!(entity.energy, SimScalar::from_num(90), "paid");

    world
        .entities
        .get_mut(&unit)
        .ok_or("unit")?
        .ability_cooldowns[0] = 0;
    let from = world.entities[&unit].position;
    let far = from + SimVec2::new(SimScalar::from_num(20), SimScalar::ZERO);
    assert!(
        world.execute_ability(unit, 0, Some(far), None),
        "a point 20 away"
    );
    let landed = world.entities[&unit].position;
    let expected = from + SimVec2::new(SimScalar::from_num(8), SimScalar::ZERO);
    assert!(
        (landed - expected).length() < SimScalar::from_num(0.0001),
        "8 towards the point, on the line: {landed:?}"
    );
    Ok(())
}

#[test]
fn p8_with_no_point_that_fits_the_hop_is_refused_unpaid() -> TestResult {
    // Only a 2 × 2 cell patch around (10, 20) is walkable.
    let (width, height) = (40_u32, 40_u32);
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            if !(9..11).contains(&x) || !(19..21).contains(&y) {
                let cell = &mut cells[(y * width + x) as usize];
                cell.flags.insert(CellFlags::UNPASSABLE_CLIFF);
                cell.flags.remove(CellFlags::GROUND_PATHABLE);
            }
        }
    }
    let map = GameMap::from_cells(width, height, cells, Vec::new(), Vec::new())?;
    let mut world = hop_world(map)?;
    let unit = spawn(&mut world, "hopper", 0, 10.0, 20.0);
    step(&mut world, vec![move_to(unit, 10.5, 20.5)]);
    let before = world.entities[&unit].clone();
    // 20 degrees off the axis: no ray of the placement search passes near the patch.
    let aim = point(10.0 + 7.5 * 0.9397, 20.0 + 7.5 * 0.3420);
    assert!(!world.would_admit_cast(unit, 0, Some(aim), None));
    assert!(!world.execute_ability(unit, 0, Some(aim), None), "refused");
    let entity = &world.entities[&unit];
    assert_eq!(entity.position, before.position, "not moved");
    assert_eq!(entity.energy, before.energy, "no energy spent");
    assert_eq!(
        entity.ability_cooldowns, before.ability_cooldowns,
        "no cooldown"
    );
    assert_eq!(entity.order_queue, before.order_queue, "orders kept");
    assert_eq!(carries(&world, unit, "scratch_daze"), 0, "no effect ran");
    Ok(())
}

#[test]
fn p9_the_after_effect_runs_once_on_the_landed_caster_and_rot_still_refuses() -> TestResult {
    let mut world = hop_world(flat()?)?;
    let unit = spawn(&mut world, "hopper", 0, 10.0, 20.0);
    assert!(world.execute_ability(unit, 0, Some(point(15.0, 20.0)), None));
    assert_eq!(
        carries(&world, unit, "scratch_daze"),
        1,
        "dazed once, where it landed"
    );
    run(&mut world, 30);
    assert_eq!(carries(&world, unit, "scratch_daze"), 0, "the daze ran out");

    assert!(world.execute_ability(unit, 1, None, None), "rotted");
    let before = world.entities[&unit].position;
    assert!(
        !world.execute_ability(unit, 0, Some(point(18.0, 20.0)), None),
        "a rotted unit cannot hop"
    );
    assert_eq!(world.entities[&unit].position, before);
    assert_eq!(
        carries(&world, unit, "scratch_daze"),
        0,
        "a refused hop runs nothing"
    );
    Ok(())
}

/// The ticks on which `target` lost life over `ticks` steps of `world`, the first step with
/// `first_commands`.
fn hits(
    world: &mut SimWorld,
    target: EntityId,
    ticks: u32,
    mut first_commands: Vec<PlayerCommand>,
) -> Vec<u32> {
    let mut found = Vec::new();
    for _ in 0..ticks {
        let before = world.entities[&target].hp;
        let tick = world.current_tick;
        step(world, std::mem::take(&mut first_commands));
        if world.entities[&target].hp < before {
            found.push(tick);
        }
    }
    found
}

/// A hopper of player 0 at (10, 20) and an unarmed target of player 1 at (13, 20) with 90 life.
fn duel() -> Result<(SimWorld, EntityId, EntityId), Box<dyn std::error::Error>> {
    let mut world = hop_world(flat()?)?;
    let unit = spawn(&mut world, "hopper", 0, 10.0, 20.0);
    let target = spawn(&mut world, "watcher", 1, 13.0, 20.0);
    let kind = world.entities[&target].unit_type_id;
    world.catalog.get_mut(kind)?.weapon = None;
    world.entities.get_mut(&target).ok_or("target")?.hp = SimScalar::from_num(90);
    Ok((world, unit, target))
}

#[test]
fn p10_a_dazed_unit_starts_no_swing_for_the_status_then_fires_when_ready() -> TestResult {
    // Undazed: the scratch rifle (period 20, damage point 0) fires on a steady cadence.
    let (mut world, _, target) = duel()?;
    let plain = hits(&mut world, target, 45, Vec::new());
    assert!(plain.len() >= 2, "it fires: {plain:?}");
    let (first, period) = (plain[0], plain[1] - plain[0]);
    assert_eq!(period, 20);

    let (mut world, unit, target) = duel()?;
    assert_eq!(
        hits(&mut world, target, first + 1, Vec::new()),
        [first],
        "as before"
    );
    // Dazed by a command ten ticks before its next shot is ready, for ten ticks: the cooldown
    // runs meanwhile, and the shot is on time.
    run(&mut world, period - 11);
    let on_time = hits(&mut world, target, 12, vec![cast_now(unit, 2)]);
    assert_eq!(
        on_time,
        [first + period],
        "the cooldown ran while dazed: on time"
    );
    // Dazed by a command on the tick it would fire: no swing starts for the daze's ten ticks,
    // and it fires on the first tick after, while it still moves and keeps its target.
    let next = first + 2 * period;
    let wait = next - world.current_tick;
    run(&mut world, wait);
    let late = hits(&mut world, target, 15, vec![cast_now(unit, 2)]);
    assert_eq!(
        late,
        [next + 10],
        "no swing for the daze's 10 ticks: {late:?}"
    );
    assert_eq!(
        world.entities[&unit].current_target,
        Some(target),
        "it kept its target"
    );
    Ok(())
}

#[test]
fn p10_a_dazed_unit_still_moves_acquires_and_casts() -> TestResult {
    let (mut world, unit, target) = duel()?;
    step(&mut world, vec![cast_now(unit, 2)]);
    assert_eq!(carries(&world, unit, "scratch_daze"), 1);
    run(&mut world, 2);
    assert_eq!(
        world.entities[&unit].current_target,
        Some(target),
        "it acquires while dazed"
    );
    let walked = stride(&mut world, unit, vec![move_to(unit, 10.0, 36.0)]);
    assert!(walked > 0.1, "it moves while dazed: {walked}");
    assert!(
        world.execute_ability(unit, 1, None, None),
        "it casts while dazed"
    );
    Ok(())
}
