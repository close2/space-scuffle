//! # Integration Test: burrowed motion (plan `2026-12-08-zerg-burrow` WP2)
//!
//! `StarCraft` II 5.0.14 lets two burrowed unit types move under ground: the burrowed Infestor
//! always, the burrowed Roach once Tunneling Claws is researched (its `Speed`, `Acceleration`
//! and `Collide` change with the research, `voidmulti` UpgradeData:552–559). Under ground they
//! collide only with their own kind (`RoachBurrow`), not with ground crowds and not with
//! stationary burrowed units (`Burrow`). This codebase models a burrowed stance as a mode with
//! a ground locomotion of its own and a collision class (plan D-4, D-5), and these tests prove
//! the mechanism on scratch archetypes, since no shipped row uses it yet (WP2 is latent):
//!
//! - P-5 (WP2's rows): each new catalog refusal is a typed `CatalogInvalidValue` naming its
//!   field.
//! - P-6: a ground unit crosses a stationary burrowed unit as on an empty map, and so does a
//!   burrowed mover; two burrowed movers meet as two ground walkers of the same motion meet,
//!   under `Horizon` and `Solver`.
//! - P-7: rule M: a burrowed stance at speed zero takes no Move, Scan Move, follow or Stop, takes
//!   Hold Position, is not displaced by a burrowed ally of its class, and moves at the
//!   researched speed on the tick after the research completes.
//! - P-8: `ModifyModeMotion` changes speed, acceleration and class in its mode only;
//!   `ModifyUnitStat` speed acts on the default stance only; creep multiplies the stance speed.
//! - P-9: forty ground walkers in a lane move byte-identically with and without eight burrowed
//!   movers crossing it; every mover arrives within 1.5 × its straight-line time and never
//!   stands while it has a move.
//! - P-21: P-9's world gives one checksum under movement order rotations 0, 1 and 7.
//!
//! - P-10: a burrowed unit emerging under an allied or an enemy crowd is placed clear of it by
//!   the landing search (plan Amendment 3), so no overlap remains and no enemy is moved.
//! - P-11: a unit burrowing onto a stationary burrowed body is placed beside it.
//! - P-11b: a burrow with no free point within its search range is refused at its start
//!   (`NoLandingSite`), and the unit stays unburrowed where it stood.
//!
//! P-10 and P-11 stopped WP2 under stop rule S-4 (Amendment 2 A2.2 records the measurement);
//! Amendment 3 decided the rule they now test: both burrow transitions place the switching unit
//! with `SimWorld::landing_site`, within the mode's `LandingSpec::search_range`.
//!
//! # How it fits
//! The scratch archetypes and upgrades are inserted into a copy of the shipped `units.ron` and
//! `upgrades.ron` and loaded exactly as the game loads its catalogs
//! (`RuntimeCatalogs::load_from_directory`), since a collision class exists only when
//! `units.ron` authors it. The research site is the first structure of `structures.ron`; the
//! creep source is found by property. `ContactRules::pipeline` is switched in the catalog, as
//! `collision_class_tests.rs` does. Ticks are simulation ticks; distances world units.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::doc_markdown,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use sim_core::catalog::{CatalogLoadError, ContactRules, MovementPipeline, RuntimeCatalogs};
use sim_core::checksum::compute_simulation_checksum;
use sim_core::economy::GameCommandError;
use sim_core::world::mode_switch::ModeRejection;
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FollowKind, ModeDirection, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2,
    Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// A ground walker without modes, moving as [`MOVER`] moves under ground.
const WALKER: &str = "burrowed_motion_test_walker";
/// A unit whose burrowed stance may move but has speed 0 until [`CLAWS`] (the Roach analogue).
const DIGGER: &str = "burrowed_motion_test_digger";
/// A unit whose burrowed stance moves in the authored class [`MOVER_CLASS`] (the Infestor
/// analogue).
const MOVER: &str = "burrowed_motion_test_mover";
/// A unit whose burrowed stance moves in the built-in burrowed class (no class authored).
const CRAWLER: &str = "burrowed_motion_test_crawler";
/// A unit whose burrowed stance is anchored (the Lurker's shape: immobile, unpushable), placed
/// by the landing search within [`SITTER_SEARCH`] in both directions.
const SITTER: &str = "burrowed_motion_test_sitter";
/// The sitter's shape with the search range the shipped rows author (plan Amendment 3 A3.2:
/// the footprint radius plus one ring, [`RADIUS`] + 0.5).
const NESTER: &str = "burrowed_motion_test_nester";
/// The sitter's search range, world units: wide enough to clear P-10's 3 × 3 crowd (scratch
/// archetypes author it directly, A3.2).
const SITTER_SEARCH: f64 = 3.0;
/// The class burrowed movers collide in (5.0.14 `RoachBurrow`).
const MOVER_CLASS: &str = "burrowed_motion_test_mover_class";
/// The digger's research: speed +0.1, acceleration +3.0 and class [`MOVER_CLASS`] in `dug`.
const CLAWS: &str = "burrowed_motion_test_claws";
/// A `ModifyUnitStat` speed research of the digger: +0.05.
const LEGS: &str = "burrowed_motion_test_legs";

/// The scratch mode's name, its channels (no random extra) and the switch's ability index.
const DUG: &str = "dug";
const ENTER: u32 = 5;
const LEAVE: u32 = 4;
const BURROW: u8 = 0;

/// The walkers' and movers' speed, world units per tick (acceleration and deceleration alike).
const SPEED: f64 = 0.15;
/// Every scratch body's collision radius.
const RADIUS: f64 = 0.5;

/// The catalog files [`RuntimeCatalogs::load_from_directory`] reads.
const FILES: [&str; 11] = [
    "units.ron",
    "structures.ron",
    "upgrades.ron",
    "movement_rules.ron",
    "statuses.ron",
    "ability_effects.ron",
    "placement_rules.ron",
    "creep_rules.ron",
    "match_rules.ron",
    "factions.ron",
    "faction_derivations.ron",
];

fn catalog_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

/// The RON of a ground locomotion of `speed` (acceleration and deceleration `accel`).
fn locomotion(mover: &str, speed: f64, accel: f64) -> String {
    format!(
        "locomotion: Some((mover_type: {mover}, max_speed: {speed}, acceleration: {accel}, \
         deceleration: {accel}, turn_rate_deg_per_tick: 180.0)),"
    )
}

/// The burrowed mode `dug` in RON: entered in [`ENTER`] ticks, left in [`LEAVE`]; `extra` holds
/// its locomotion, class and anchoring fields.
fn dug_mode(extra: &str) -> String {
    format!(
        r#"modes: [(
            mode_name: "{DUG}",
            cast_ticks: {ENTER},
            leave_cast_ticks: {LEAVE},
            cast_random_delay_max_ticks: 0.0,
            leave_random_delay_max_ticks: 0.0,
            burrowed: true,
            orders: (stop: true, hold_position: true, attack: ScanMove),
            {extra}
        )],
        abilities: [(
            name: "Burrow",
            target_kind: ToggleMode,
            energy_cost: 0.0,
            cooldown_ticks: 0,
            cast_range: 0.0,
            effect: SwitchMode(mode_name: "{DUG}"),
            leave_name: Some("Unburrow"),
        )],"#
    )
}

/// One unarmed scratch body in the catalog's RON form: radius [`RADIUS`], speed [`SPEED`],
/// creep multiplier 1.3, ground, with `extra` fields (modes and abilities) after its weapon.
fn scratch_body(slug: &str, id: u16, mover: &str, extra: &str) -> String {
    format!(
        r#"(
            slug: "{slug}",
            unit_type_id: {id},
            faction: "automaton_directorate",
            display_name: "{slug}",
            lore: "Scratch archetype of burrowed_motion_tests.rs.",
            sc2_analogue: "None",
            showcase_hero: false,
            showcase_order: None,
            shape: UnitSphere,
            silhouette: LightProngs,
            mover_type: {mover},
            attributes: (bits: 1),
            max_hp: 10000.0,
            max_shields: 0.0,
            max_energy: 0.0,
            start_energy: 0.0,
            life_armor: 0.0,
            shield_armor: 0.0,
            hp_regen_per_tick: 0.0,
            shield_regen_per_tick: 0.0,
            energy_regen_per_tick: 0.0,
            max_speed: {SPEED},
            acceleration: {SPEED},
            deceleration: {SPEED},
            turn_rate_deg_per_tick: 180.0,
            collision_radius: {RADIUS},
            separation_radius: {RADIUS},
            push_priority: 10,
            sight_radius: 8.0,
            scan_range: 8.0,
            attack_target_priority: 20,
            primary_weapon: Either,
            acquire_tie_break: Closest,
            creep_speed_multiplier: 1.3,
            mineral_cost: 50,
            gas_cost: 0,
            supply_cost: 1,
            supply_provided: 0,
            cargo_size: 1,
            build_time_ticks: 100,
            weapon: None,
            {extra}
        )"#
    )
}

/// The anchored burrowed stance's fields in RON, placed within `search` world units; its glide
/// runs over the first [`LEAVE`] − 1 ticks of either channel, so it ends before the shorter
/// channel's last tick (the tick the stance applies).
fn anchored(search: f64) -> String {
    format!(
        "is_immobile: true, unpushable: true, \
         landing: Some((search_range: {search:?}, glide_from_ticks: 0.0, \
         glide_until_ticks: {}.0)),",
        LEAVE - 1
    )
}

/// The six scratch archetypes of the module documentation, comma-terminated.
fn scratch_units() -> String {
    let moving = locomotion("Ground", SPEED, SPEED);
    [
        scratch_body(WALKER, 240, "Ground", ""),
        scratch_body(
            DIGGER,
            241,
            "Ground",
            &dug_mode(&locomotion("Ground", 0.0, 0.0)),
        ),
        scratch_body(
            MOVER,
            242,
            "Ground",
            &dug_mode(&format!(
                "{moving} collision_class: Some(\"{MOVER_CLASS}\"),"
            )),
        ),
        scratch_body(CRAWLER, 243, "Ground", &dug_mode(&moving)),
        scratch_body(SITTER, 244, "Ground", &dug_mode(&anchored(SITTER_SEARCH))),
        scratch_body(NESTER, 245, "Ground", &dug_mode(&anchored(RADIUS + 0.5))),
    ]
    .map(|unit| format!("{unit},\n"))
    .concat()
}

/// A scratch upgrade `slug` (id `id`) with `effects` (RON), researched at `site`.
fn scratch_upgrade(id: u32, slug: &str, site: &str, effects: &str) -> String {
    format!(
        r#"(upgrade_id: {id}, slug: "{slug}", name: "{slug}", display_name: "{slug}",
            faction: "automaton_directorate", level: 1, mineral_cost: 0, gas_cost: 0,
            research_ticks: 1, researched_at: "{site}", effects: [{effects}]),"#
    )
}

/// The shipped upgrades' research site for the scratch ones: the first structure slug of
/// `structures.ron`.
fn research_site() -> Result<String, Box<dyn Error>> {
    let text = std::fs::read_to_string(catalog_directory().join("structures.ron"))?;
    let start = text.find("slug: \"").ok_or("a structure slug")? + "slug: \"".len();
    let end = text[start..].find('"').ok_or("a closed slug")? + start;
    Ok(text[start..end].to_owned())
}

/// The scratch upgrades [`CLAWS`] and [`LEGS`], comma-terminated.
fn scratch_upgrades() -> Result<String, Box<dyn Error>> {
    let site = research_site()?;
    Ok(format!(
        "{}\n{}\n",
        scratch_upgrade(
            90_001,
            CLAWS,
            &site,
            &format!(
                r#"ModifyModeMotion(target_slug: "{DIGGER}", mode_name: "{DUG}",
                   max_speed_delta: 0.1, acceleration_delta: 3.0,
                   collision_class: Some("{MOVER_CLASS}"))"#
            ),
        ),
        scratch_upgrade(
            90_002,
            LEGS,
            &site,
            &format!(r#"ModifyUnitStat(target_slug: "{DIGGER}", move_speed_delta: 0.05)"#),
        ),
    ))
}

/// The shipped catalogs with `units` and `upgrades` (comma-terminated RON) placed first in
/// `units.ron` and `upgrades.ron`, loaded from a copy in a fresh directory named by `label`.
fn catalogs_with(
    label: &str,
    units: &str,
    upgrades: &str,
) -> Result<Result<RuntimeCatalogs, CatalogLoadError>, Box<dyn Error>> {
    // Tests run in parallel and may share a label: each load takes a directory of its own.
    static LOADS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let load = LOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "space-scuffle-burrowed-motion-{}-{label}-{load}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory)?;
    for file in FILES {
        std::fs::copy(catalog_directory().join(file), directory.join(file))?;
    }
    for (file, list, inserted) in [
        ("units.ron", "    units: [\n", units),
        ("upgrades.ron", "    upgrades: [\n", upgrades),
    ] {
        let text = std::fs::read_to_string(directory.join(file))?;
        let edited = text.replacen(list, &format!("{list}{inserted}\n"), 1);
        if edited == text {
            return Err(format!("{file} has no `{}` line", list.trim()).into());
        }
        std::fs::write(directory.join(file), edited)?;
    }
    let loaded = RuntimeCatalogs::load_from_directory(&directory);
    std::fs::remove_dir_all(&directory)?;
    Ok(loaded)
}

/// A flat 64 × 64 world on the shipped catalogs plus the scratch archetypes and upgrades,
/// under `pipeline`.
fn world(label: &str, pipeline: MovementPipeline) -> Result<SimWorld, Box<dyn Error>> {
    let catalogs = catalogs_with(label, &scratch_units(), &scratch_upgrades()?)??;
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 0x00B0_2203, catalogs.units, catalogs.upgrades)?;
    let rules = world.catalog.movement_rules();
    world
        .catalog
        .set_movement_rules(rules.with_contact(ContactRules {
            pipeline,
            ..rules.contact()
        })?);
    Ok(world)
}

fn kind(world: &SimWorld, slug: &str) -> UnitTypeId {
    world.catalog.id_by_slug(slug).expect("a scratch archetype")
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn spawn(world: &mut SimWorld, slug: &str, owner: PlayerId, p: (f64, f64)) -> EntityId {
    let ty = kind(world, slug);
    world
        .spawn_unit(ty, owner, at(p.0, p.1))
        .expect("invariant: the scene's points are inside the flat map")
}

fn order(world: &SimWorld, units: &[EntityId], order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: world.entities[&units[0]].owner,
        entities: units.to_vec(),
        order,
        queue: false,
    }
}

fn switch(world: &SimWorld, units: &[EntityId], direction: ModeDirection) -> PlayerCommand {
    order(
        world,
        units,
        UnitOrder::SwitchMode {
            ability_index: BURROW,
            direction,
            target: None,
        },
    )
}

fn move_to(world: &SimWorld, unit: EntityId, p: (f64, f64)) -> PlayerCommand {
    order(
        world,
        &[unit],
        UnitOrder::Move {
            target: at(p.0, p.1),
        },
    )
}

/// Steps one tick with `commands`; fails on any diagnostic.
fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) -> TestResult {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
    if world.diagnostics().is_empty() {
        Ok(())
    } else {
        Err(format!("tick {tick}: {:?}", world.diagnostics()).into())
    }
}

fn run(world: &mut SimWorld, ticks: u32) -> TestResult {
    for _ in 0..ticks {
        step(world, Vec::new())?;
    }
    Ok(())
}

/// Burrows `units` and steps until the channel has ended.
fn burrow(world: &mut SimWorld, units: &[EntityId]) -> TestResult {
    let command = switch(world, units, ModeDirection::Enter);
    step(world, vec![command])?;
    run(world, ENTER)?;
    for id in units {
        if world.entities[id].active_mode.as_deref() != Some(DUG) {
            return Err(format!("unit {id:?} did not burrow").into());
        }
    }
    Ok(())
}

/// Steps `ticks` ticks, `commands` on the first, and returns each tick's positions of
/// `watched`.
fn trajectories(
    world: &mut SimWorld,
    commands: Vec<PlayerCommand>,
    watched: &[EntityId],
    ticks: u32,
) -> Result<Vec<Vec<SimVec2>>, Box<dyn Error>> {
    let mut out = Vec::new();
    let mut commands = Some(commands);
    for _ in 0..ticks {
        step(world, commands.take().unwrap_or_default())?;
        out.push(
            watched
                .iter()
                .map(|id| world.entities[id].position)
                .collect(),
        );
    }
    Ok(out)
}

fn distance(a: SimVec2, b: SimVec2) -> f64 {
    f64::from((a - b).length().to_f32())
}

/// P-9's world, its walkers, and its movers with their goals.
type Lane = (SimWorld, Vec<EntityId>, Vec<(EntityId, (f64, f64))>);

const PIPELINES: [MovementPipeline; 2] = [MovementPipeline::Horizon, MovementPipeline::Solver];

// ---------------------------------------------------------------------------------------------
// P-5: the catalog refusals of WP2.
// ---------------------------------------------------------------------------------------------

/// The field of the `CatalogInvalidValue` that `loaded` failed with.
fn refused_field(loaded: Result<RuntimeCatalogs, CatalogLoadError>) -> Result<String, String> {
    match loaded {
        Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field, .. },
            ..
        }) => Ok(field),
        Err(other) => Err(format!("refused, but not as an invalid value: {other}")),
        Ok(_) => Err("loaded".to_owned()),
    }
}

/// P-5: a non-burrowed mode on its own plane, a burrowed mode on another plane, a
/// `ModifyModeMotion` on a mode without a locomotion, two class overrides of one stance, a
/// negative delta and an unknown class are each refused, naming the field.
#[test]
fn p5_each_new_refusal_is_a_typed_catalog_error() -> TestResult {
    let site = research_site()?;
    let units = scratch_units();
    let same_plane = scratch_body(
        "burrowed_motion_test_same_plane",
        245,
        "Ground",
        &dug_mode(&locomotion("Ground", SPEED, SPEED)).replace("burrowed: true,", ""),
    );
    assert_eq!(
        refused_field(catalogs_with("p5a", &format!("{units}{same_plane},"), "")?),
        Ok(format!("modes.{DUG}.locomotion")),
        "a mode that is not burrowed moves only on another plane"
    );
    let flying = scratch_body(
        "burrowed_motion_test_flying",
        245,
        "Ground",
        &dug_mode(&locomotion("Air", SPEED, SPEED)),
    );
    assert_eq!(
        refused_field(catalogs_with("p5b", &format!("{units}{flying},"), "")?),
        Ok(format!("modes.{DUG}.locomotion")),
        "a burrowed stance moves on the ground"
    );
    let motion = |target: &str, delta: &str, class: &str| {
        format!(
            r#"ModifyModeMotion(target_slug: "{target}", mode_name: "{DUG}",
               max_speed_delta: {delta}, collision_class: {class})"#
        )
    };
    let cases = [
        (
            "p5c",
            scratch_upgrade(90_010, "bm_bad", &site, &motion(SITTER, "0.1", "None")),
            "ModifyModeMotion.mode_name",
        ),
        (
            "p5d",
            scratch_upgrade(90_010, "bm_bad", &site, &{
                let one = motion(MOVER, "0.1", &format!("Some(\"{MOVER_CLASS}\")"));
                format!("{one}, {one}")
            }),
            "ModifyModeMotion.collision_class",
        ),
        (
            "p5e",
            scratch_upgrade(90_010, "bm_bad", &site, &motion(MOVER, "-0.1", "None")),
            "ModifyModeMotion.max_speed_delta",
        ),
        (
            "p5f",
            scratch_upgrade(
                90_010,
                "bm_bad",
                &site,
                &motion(MOVER, "0.1", "Some(\"no_such_class\")"),
            ),
            "ModifyModeMotion.collision_class",
        ),
    ];
    for (label, upgrade, field) in cases {
        assert_eq!(
            refused_field(catalogs_with(label, &units, &upgrade)?),
            Ok(field.to_owned()),
            "{label}"
        );
    }
    // Two upgrades may each change the speed, so long as one alone sets the class.
    let two = format!(
        "{}{}",
        scratch_upgrade(90_010, "bm_a", &site, &motion(MOVER, "0.1", "None")),
        scratch_upgrade(
            90_011,
            "bm_b",
            &site,
            &motion(MOVER, "0.1", &format!("Some(\"{MOVER_CLASS}\")"))
        ),
    );
    assert!(catalogs_with("p5g", &units, &two)?.is_ok());
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-6: who crosses whom.
// ---------------------------------------------------------------------------------------------

/// The trajectory of a `subject` unit burrowed (when `burrowed`) and walking from (20, 32) to
/// (44, 32), with a burrowed [`SITTER`] at (32, 32) when `with_sitter`.
fn crossing(
    pipeline: MovementPipeline,
    subject: &str,
    burrowed: bool,
    with_sitter: bool,
) -> Result<Vec<Vec<SimVec2>>, Box<dyn Error>> {
    let mut world = world("p6", pipeline)?;
    let unit = spawn(&mut world, subject, BLUE, (20.0, 32.0));
    let mut burrowing = Vec::new();
    if burrowed {
        burrowing.push(unit);
    }
    if with_sitter {
        burrowing.push(spawn(&mut world, SITTER, RED, (32.0, 32.0)));
    }
    if burrowing.is_empty() {
        run(&mut world, ENTER + 1)?;
    } else {
        // The red sitter and the blue unit burrow by their own players' commands.
        let commands = burrowing
            .iter()
            .map(|id| switch(&world, &[*id], ModeDirection::Enter))
            .collect();
        step(&mut world, commands)?;
        run(&mut world, ENTER)?;
    }
    let command = move_to(&world, unit, (44.0, 32.0));
    trajectories(&mut world, vec![command], &[unit], 220)
}

/// P-6: a ground walker and a burrowed mover each cross a stationary burrowed unit's cell on the
/// path and ticks they take on an empty map, under both pipelines.
#[test]
fn p6_ground_units_and_burrowed_movers_cross_a_stationary_burrowed_unit() -> TestResult {
    for pipeline in PIPELINES {
        for (subject, burrowed) in [(WALKER, false), (MOVER, true)] {
            let alone = crossing(pipeline, subject, burrowed, false)?;
            let over = crossing(pipeline, subject, burrowed, true)?;
            assert_eq!(over, alone, "{pipeline:?}: {subject} is not steered");
            let end = alone.last().ok_or("ticks")?[0];
            assert!(distance(end, at(44.0, 32.0)) < 0.01, "{subject} arrives");
        }
    }
    Ok(())
}

/// P-6: two burrowed movers walking head-on meet exactly as two ground walkers of the same
/// motion meet (bit for bit), so they steer round and push each other by the ground rules.
#[test]
fn p6_two_burrowed_movers_steer_round_each_other_as_walkers_do() -> TestResult {
    for pipeline in PIPELINES {
        let meet = |slug: &str, burrowed: bool| -> Result<Vec<Vec<SimVec2>>, Box<dyn Error>> {
            let mut world = world("p6m", pipeline)?;
            let a = spawn(&mut world, slug, BLUE, (26.0, 32.0));
            let b = spawn(&mut world, slug, BLUE, (38.0, 32.1));
            if burrowed {
                burrow(&mut world, &[a, b])?;
            } else {
                run(&mut world, ENTER + 1)?;
            }
            let commands = vec![
                move_to(&world, a, (38.0, 32.0)),
                move_to(&world, b, (26.0, 32.1)),
            ];
            trajectories(&mut world, commands, &[a, b], 200)
        };
        let movers = meet(MOVER, true)?;
        let walkers = meet(WALKER, false)?;
        assert_eq!(movers, walkers, "{pipeline:?}");
        let straight: Vec<f64> = movers
            .iter()
            .map(|row| f64::from(row[0].y.to_f32()))
            .collect();
        assert!(
            straight.iter().any(|y| (y - 32.0).abs() > 0.05),
            "{pipeline:?}: the movers steer round each other"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-7: rule M.
// ---------------------------------------------------------------------------------------------

/// P-7: a burrowed digger at speed zero takes no Move, Scan Move, follow or Stop, takes Hold
/// Position, and a burrowed ally of its class walking through its cell does not displace it.
#[test]
fn p7_a_stance_at_speed_zero_is_anchored() -> TestResult {
    let mut world = world("p7", MovementPipeline::Horizon)?;
    let digger = spawn(&mut world, DIGGER, BLUE, (32.0, 32.0));
    let crawler = spawn(&mut world, CRAWLER, BLUE, (26.0, 32.0));
    burrow(&mut world, &[digger, crawler])?;
    assert!(world.stance_cannot_move(
        &world.entities[&digger],
        world.catalog.get(kind(&world, DIGGER))?
    ));
    assert!(world.entities[&digger].unpushable, "rule M anchors it");
    let start = world.entities[&digger].position;
    let refused = [
        UnitOrder::Move {
            target: at(40.0, 32.0),
        },
        UnitOrder::AttackMove {
            target: at(40.0, 32.0),
        },
        UnitOrder::Follow {
            target: crawler,
            kind: FollowKind::Move,
        },
    ];
    for refused in refused {
        let command = order(&world, &[digger], refused.clone());
        step(&mut world, vec![command])?;
        assert!(
            world.entities[&digger].order_queue.is_empty(),
            "{refused:?} is not taken"
        );
    }
    let hold = order(&world, &[digger], UnitOrder::HoldPosition);
    step(&mut world, vec![hold])?;
    assert!(world.entities[&digger].is_holding_position, "Hold is taken");
    let stop = order(&world, &[digger], UnitOrder::Stop);
    step(&mut world, vec![stop])?;
    assert!(
        world.entities[&digger].is_holding_position,
        "Stop is not taken"
    );
    // The crawler shares the burrowed class and walks through the digger's cell.
    let walk = move_to(&world, crawler, (38.0, 32.0));
    let rows = trajectories(&mut world, vec![walk], &[digger, crawler], 120)?;
    assert!(rows.iter().all(|row| row[0] == start), "never displaced");
    assert!(distance(rows.last().ok_or("ticks")?[1], at(38.0, 32.0)) < 0.01);
    Ok(())
}

/// P-7: when the owner completes the research while the digger is settled, it moves at the
/// researched speed on the next tick, in the researched class, and takes Stop.
#[test]
fn p7_research_lets_a_settled_stance_move_on_the_next_tick() -> TestResult {
    let mut world = world("p7r", MovementPipeline::Horizon)?;
    let digger = spawn(&mut world, DIGGER, BLUE, (32.0, 32.0));
    burrow(&mut world, &[digger])?;
    let burrowed_class = world.collision_class(digger);
    world.research_upgrade(BLUE, CLAWS)?;
    assert!(!world.entities[&digger].unpushable, "no longer anchored");
    let class = world.collision_class(digger);
    assert_ne!(class, burrowed_class);
    assert_eq!(
        class.map(|class| world.catalog.collision_classes()[usize::from(class.0) - 3].clone()),
        Some(MOVER_CLASS.to_owned())
    );
    let start = world.entities[&digger].position;
    let walk = move_to(&world, digger, (40.0, 32.0));
    let rows = trajectories(&mut world, vec![walk], &[digger], 1)?;
    let first = distance(rows[0][0], start);
    assert!((first - 0.1).abs() < 1e-6, "one tick at 0.1, moved {first}");
    let stop = order(&world, &[digger], UnitOrder::Stop);
    step(&mut world, vec![stop])?;
    assert!(
        !matches!(
            world.entities[&digger].order_queue.front(),
            Some(UnitOrder::Move { .. })
        ),
        "Stop is taken"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-8: what a stance motion research changes.
// ---------------------------------------------------------------------------------------------

/// P-8: `ModifyModeMotion` changes speed, acceleration, deceleration and class in its mode
/// only; `ModifyUnitStat` speed changes the default stance only.
#[test]
fn p8_mode_motion_acts_in_its_mode_and_unit_stat_speed_in_the_default_stance() -> TestResult {
    let mut world = world("p8", MovementPipeline::Horizon)?;
    let walking = spawn(&mut world, DIGGER, BLUE, (20.0, 32.0));
    let digger = spawn(&mut world, DIGGER, BLUE, (32.0, 32.0));
    burrow(&mut world, &[digger])?;
    let motion = |world: &SimWorld, id| world.stance_motion(&world.entities[&id]).unwrap();
    let digger_arch = world.catalog.get(kind(&world, DIGGER))?;
    let speed = digger_arch.default_locomotion().max_speed;
    let claws = world
        .upgrade_catalog
        .mode_motions(DIGGER)
        .first()
        .cloned()
        .ok_or("the claws' stance motion")?;
    assert_eq!(motion(&world, digger).max_speed, SimScalar::ZERO);
    assert_eq!(motion(&world, digger).collision_class, None);
    assert_eq!(motion(&world, walking).max_speed, speed);
    world.research_upgrade(BLUE, CLAWS)?;
    let dug = motion(&world, digger);
    assert_eq!(dug.max_speed, claws.max_speed_delta, "0 plus the delta");
    assert_eq!(dug.acceleration, claws.acceleration_delta);
    assert_eq!(dug.deceleration, claws.acceleration_delta);
    assert_eq!(
        dug.collision_class,
        world.catalog.collision_class_named(MOVER_CLASS)
    );
    assert_eq!(
        motion(&world, walking).max_speed,
        speed,
        "default unchanged"
    );
    assert_eq!(motion(&world, walking).collision_class, None);
    world.research_upgrade(BLUE, LEGS)?;
    let legs = world
        .player_upgrade_state(BLUE)
        .and_then(|state| state.unit_stat_modifiers.get(DIGGER))
        .ok_or("the legs' delta")?
        .move_speed_delta;
    assert!(legs > SimScalar::ZERO);
    assert_eq!(motion(&world, walking).max_speed, speed + legs);
    assert_eq!(
        motion(&world, digger).max_speed,
        claws.max_speed_delta,
        "ModifyUnitStat leaves the moving stance"
    );
    // Red has researched nothing.
    let red = spawn(&mut world, DIGGER, RED, (44.0, 32.0));
    burrow(&mut world, &[red])?;
    assert_eq!(motion(&world, red).max_speed, SimScalar::ZERO);
    Ok(())
}

/// P-8: on creep a researched burrowed stance moves at its speed times the archetype's creep
/// multiplier (1.3).
#[test]
fn p8_creep_multiplies_the_stance_speed() -> TestResult {
    let mut world = world("p8c", MovementPipeline::Horizon)?;
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.creep_source.is_some()
                && matches!(arch.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("a shipped creep source")?
        .unit_type_id;
    world.spawn_structure(hall, BLUE, 20, 32)?;
    let creep = world.creep();
    let point = (0..40)
        .map(|step| (20.0 + 0.25 * f64::from(step), 40.0))
        .find(|p| creep.field().has_creep_at(at(p.0, p.1)))
        .ok_or("creep near the source")?;
    let digger = spawn(&mut world, DIGGER, BLUE, point);
    burrow(&mut world, &[digger])?;
    world.research_upgrade(BLUE, CLAWS)?;
    let start = world.entities[&digger].position;
    let walk = move_to(&world, digger, (point.0, point.1 - 6.0));
    let rows = trajectories(&mut world, vec![walk], &[digger], 1)?;
    let first = distance(rows[0][0], start);
    assert!(
        (first - 0.13).abs() < 1e-6,
        "0.1 × 1.3 on creep, moved {first}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-9 and P-21: separation as identity.
// ---------------------------------------------------------------------------------------------

/// The lane of P-9: forty walkers (ten columns of four from x = 4, y = 30 to 33) walk to
/// (58, 31.5); with `movers`, eight burrowed movers cross the lane, four from y = 8 at
/// x = 20, 26, 32, 38 to y = 56 and four from y = 56 at x = 23, 29, 35, 41 to y = 8. Returns the
/// world, the walkers and the movers with their goals.
fn lane(pipeline: MovementPipeline, movers: bool, rotation: u32) -> Result<Lane, Box<dyn Error>> {
    let mut world = world("p9", pipeline)?;
    world.set_movement_order_rotation(rotation);
    let walkers: Vec<EntityId> = (0..40)
        .map(|index| {
            let (column, row) = (f64::from(index / 4), f64::from(index % 4));
            spawn(&mut world, WALKER, BLUE, (4.0 + column, 30.0 + row))
        })
        .collect();
    let mut crossing = Vec::new();
    if movers {
        for index in 0..4 {
            let x = 20.0 + 6.0 * f64::from(index);
            let north = spawn(&mut world, MOVER, BLUE, (x, 8.0));
            let south = spawn(&mut world, MOVER, BLUE, (x + 3.0, 56.0));
            crossing.push((north, (x, 56.0)));
            crossing.push((south, (x + 3.0, 8.0)));
        }
    }
    let group = order(
        &world,
        &walkers,
        UnitOrder::Move {
            target: at(58.0, 31.5),
        },
    );
    let mut first = vec![group];
    if movers {
        let ids: Vec<EntityId> = crossing.iter().map(|(id, _)| *id).collect();
        first.push(switch(&world, &ids, ModeDirection::Enter));
    }
    step(&mut world, first)?;
    Ok((world, walkers, crossing))
}

/// P-9: forty ground walkers move byte-identically with and without eight burrowed movers
/// crossing their lane; each mover arrives within 1.5 × its straight-line time and never stands
/// while it still has its move. Under both pipelines.
#[test]
fn p9_ground_crowd_is_identical_with_burrowed_movers_crossing() -> TestResult {
    const TICKS: u32 = 520;
    for pipeline in PIPELINES {
        let (mut plain, walkers, _) = lane(pipeline, false, 0)?;
        let (mut crossed, crossed_walkers, movers) = lane(pipeline, true, 0)?;
        assert_eq!(
            walkers, crossed_walkers,
            "the walkers spawn first in both worlds"
        );
        let mut arrived = vec![None; movers.len()];
        let mut previous: Vec<SimVec2> = movers
            .iter()
            .map(|(id, _)| crossed.entities[id].position)
            .collect();
        for tick in 1..TICKS {
            let mut commands = Vec::new();
            if tick == ENTER + 1 {
                for (id, goal) in &movers {
                    commands.push(move_to(&crossed, *id, *goal));
                }
            }
            step(&mut plain, Vec::new())?;
            step(&mut crossed, commands)?;
            for id in &walkers {
                assert_eq!(
                    plain.entities[id].position, crossed.entities[id].position,
                    "{pipeline:?} tick {tick}: walker {id:?} moved differently"
                );
            }
            if tick <= ENTER + 1 {
                continue;
            }
            for (index, (id, goal)) in movers.iter().enumerate() {
                let entity = &crossed.entities[id];
                let moving = matches!(entity.order_queue.front(), Some(UnitOrder::Move { .. }));
                if moving && entity.position == previous[index] {
                    return Err(format!("{pipeline:?} tick {tick}: mover {id:?} stalls").into());
                }
                if arrived[index].is_none() && distance(entity.position, at(goal.0, goal.1)) < 0.01
                {
                    arrived[index] = Some(tick - (ENTER + 1));
                }
                previous[index] = entity.position;
            }
        }
        let straight = 48.0 / SPEED;
        for (index, ticks) in arrived.iter().enumerate() {
            let ticks = ticks.ok_or(format!("{pipeline:?}: mover {index} never arrives"))?;
            assert!(
                f64::from(ticks) <= 1.5 * straight,
                "{pipeline:?}: mover {index} took {ticks} ticks"
            );
        }
    }
    Ok(())
}

/// P-21: P-9's world (with its movers) ends on one checksum under movement order rotations 0,
/// 1 and 7.
#[test]
fn p21_order_rotation_leaves_the_crossing_world_unchanged() -> TestResult {
    let checksums = [0, 1, 7]
        .into_iter()
        .map(|rotation| -> Result<u64, Box<dyn Error>> {
            let (mut world, _, movers) = lane(MovementPipeline::Horizon, true, rotation)?;
            run(&mut world, ENTER)?;
            let commands = movers
                .iter()
                .map(|(id, goal)| move_to(&world, *id, *goal))
                .collect();
            step(&mut world, commands)?;
            run(&mut world, 400)?;
            Ok(compute_simulation_checksum(&world))
        })
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(checksums[0], checksums[1]);
    assert_eq!(checksums[0], checksums[2]);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// P-10 and P-11: emerging and burrowing onto a body.
// ---------------------------------------------------------------------------------------------

/// A 3 × 3 crowd of `owner`'s idle walkers, spacing 1, centred on (32, 32).
fn crowd(world: &mut SimWorld, owner: PlayerId) -> Vec<EntityId> {
    (0..9)
        .map(|index| {
            let (dx, dy) = (f64::from(index % 3) - 1.0, f64::from(index / 3) - 1.0);
            spawn(world, WALKER, owner, (32.0 + dx, 32.0 + dy))
        })
        .collect()
}

/// P-10: a burrowed unit emerging under an allied crowd and under an enemy crowd leaves no
/// overlap 25 ticks after its channel ends, and no enemy body is moved (owner rule).
#[test]
fn p10_emerging_under_a_crowd_leaves_no_overlap_and_moves_no_enemy() -> TestResult {
    for pipeline in PIPELINES {
        for owner in [BLUE, RED] {
            let mut world = world("p10", pipeline)?;
            let sitter = spawn(&mut world, SITTER, BLUE, (32.0, 32.0));
            burrow(&mut world, &[sitter])?;
            let crowd = crowd(&mut world, owner);
            run(&mut world, 2)?;
            let before: Vec<SimVec2> = crowd.iter().map(|id| world.entities[id].position).collect();
            let up = switch(&world, &[sitter], ModeDirection::Leave);
            step(&mut world, vec![up])?;
            run(&mut world, LEAVE + 25)?;
            assert_eq!(world.entities[&sitter].active_mode, None, "unburrowed");
            let mut bodies = crowd.clone();
            bodies.push(sitter);
            let overlap = deepest_overlap(&world, &bodies);
            assert!(
                overlap <= OVERLAP_BOUND,
                "{pipeline:?} {owner:?}: overlap {overlap}"
            );
            if owner == RED {
                let after: Vec<SimVec2> =
                    crowd.iter().map(|id| world.entities[id].position).collect();
                assert_eq!(after, before, "{pipeline:?}: no enemy is moved");
            }
        }
    }
    Ok(())
}

/// P-11: a unit burrowing onto a stationary burrowed body leaves no overlap 25 ticks after its
/// channel ends, and neither body moves farther than the sum of their radii.
#[test]
fn p11_burrowing_onto_a_burrowed_body_leaves_no_overlap() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = world("p11", pipeline)?;
        let under = spawn(&mut world, SITTER, BLUE, (32.0, 32.0));
        burrow(&mut world, &[under])?;
        let onto = spawn(&mut world, SITTER, BLUE, (32.3, 32.0));
        let starts = [
            world.entities[&under].position,
            world.entities[&onto].position,
        ];
        burrow(&mut world, &[onto])?;
        run(&mut world, 25)?;
        let overlap = deepest_overlap(&world, &[under, onto]);
        assert!(overlap <= OVERLAP_BOUND, "{pipeline:?}: overlap {overlap}");
        for (id, start) in [under, onto].iter().zip(starts) {
            let moved = distance(world.entities[id].position, start);
            assert!(moved <= 2.0 * RADIUS, "{pipeline:?}: {id:?} moved {moved}");
        }
    }
    Ok(())
}

/// The overlap a contact check of `sim_fixtures` tolerates between two bodies
/// (`ENEMY_OVERLAP_BOUND`, T7), world units.
const OVERLAP_BOUND: f64 = 0.005;

/// The deepest overlap among the live bodies `ids`, world units (0 when none overlaps).
fn deepest_overlap(world: &SimWorld, ids: &[EntityId]) -> f64 {
    let mut deepest = 0.0_f64;
    for (index, a) in ids.iter().enumerate() {
        for b in &ids[index + 1..] {
            let gap = distance(world.entities[a].position, world.entities[b].position);
            deepest = deepest.max(2.0 * RADIUS - gap);
        }
    }
    deepest
}

/// P-11b: a burrow whose rings hold no free point within its search range is refused at its
/// start with `NoLandingSite`, and the unit stays unburrowed where it stood (plan Amendment 3
/// A3.2): a nester (search range [`RADIUS`] + 0.5) standing over the middle of a burrowed 3 × 3
/// block of sitters at spacing 1.
#[test]
fn p11b_a_burrow_without_a_free_point_in_range_is_refused() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = world("p11b", pipeline)?;
        let block: Vec<EntityId> = (0..9)
            .map(|index| {
                let (dx, dy) = (f64::from(index % 3) - 1.0, f64::from(index / 3) - 1.0);
                spawn(&mut world, SITTER, BLUE, (32.0 + dx, 32.0 + dy))
            })
            .collect();
        burrow(&mut world, &block)?;
        let nester = spawn(&mut world, NESTER, BLUE, (32.0, 32.0));
        run(&mut world, 1)?;
        let start = world.entities[&nester].position;
        let down = switch(&world, &[nester], ModeDirection::Enter);
        step(&mut world, vec![down])?;
        let refusals: Vec<_> = world
            .game_command_outcomes()
            .iter()
            .filter(|outcome| {
                matches!(
                    outcome.result,
                    Err(GameCommandError::ModeSwitch(ModeRejection::NoLandingSite))
                )
            })
            .collect();
        assert_eq!(
            refusals.len(),
            1,
            "{pipeline:?}: refused for want of ground"
        );
        assert_eq!(world.entities[&nester].channeling_remaining_ticks, 0);
        run(&mut world, ENTER + 25)?;
        assert_eq!(world.entities[&nester].active_mode, None, "{pipeline:?}");
        assert_eq!(world.entities[&nester].position, start, "{pipeline:?}");
    }
    Ok(())
}
