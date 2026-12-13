//! A second batch of `StarCraft` II 5.0.14 gaps in orders, abilities and weapons, end to end (plan
//! `2026-12-13-sc2-ability-mode-and-slop-gaps`, §7).
//!
//! # Responsibility
//! Proves on the shipped catalog, loaded as the game loads it, the properties of the batch's
//! latent work packages:
//! - P-1 (WP1): the removed `CloakToggle` variant is refused by the loader.
//! - P-2, P-3 (WP2): Smart Servos re-times the Viking analogue's switches and its landing glide,
//!   and the loader refuses a glide re-timing that could leave the channel or the mode's landing.
//! - P-6, P-7 (WP3): Neural Parasite from burrow, and Graviton Beam's re-execution.
//! - P-10, P-11 (WP4): the Drone analogue brakes to rest before it burrows.
//! - P-12 (WP5): the Warp Gate analogue's back morph holds the Gateway's automatic morph off.
//!
//! P-4 (the published nominal length) is in `player_view_tests.rs`.
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `PlayerCommand` and the public entity state.
//! Rows are named by slug, as tests may (charter §3.3 binds production code).
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - Positions are world units; an update is one tick (25 per second).

#![allow(clippy::expect_used)]

use sim_core::catalog::{CatalogLoadError, CatalogTexts, RuntimeCatalogs, UnitCatalog};
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, EntityId, ModeDirection, PlayerId, RenderSnapshot, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const BLUE: PlayerId = PlayerId(0);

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

/// Steps one tick with `commands` and returns its snapshot; panics on a diagnostic.
fn step_with(world: &mut SimWorld, commands: Vec<sim_types::PlayerCommand>) -> RenderSnapshot {
    let snapshot = world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    snapshot
}

/// Steps one tick with no command.
fn step(world: &mut SimWorld) {
    step_with(world, Vec::new());
}

/// The nominal length `snapshot` publishes for `unit`'s mode switch.
fn nominal_ticks(snapshot: &RenderSnapshot, unit: EntityId) -> Option<u16> {
    snapshot
        .bubbles
        .iter()
        .find(|bubble| bubble.entity_id == unit)
        .and_then(|bubble| bubble.stance.transition)
        .map(|transition| transition.nominal_ticks)
}

/// A command of `player` to `unit`, queued when `queue`.
fn command(
    player: PlayerId,
    unit: EntityId,
    order: UnitOrder,
    queue: bool,
) -> sim_types::PlayerCommand {
    sim_types::PlayerCommand {
        player_id: player,
        entities: vec![unit],
        queue,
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

/// The index of `unit`'s ability that switches `mode`.
fn switch_index(world: &SimWorld, unit: EntityId, mode: &str) -> u8 {
    let arch = world
        .catalog
        .get(world.entities[&unit].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| {
            matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name } if mode_name == mode)
        })
        .expect("the unit switches the mode");
    u8::try_from(index).expect("invariant: few abilities")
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

/// P-1 (WP1, B-316): the variant that toggled a cloak is gone, so a units catalog that still
/// authors one fails to load with the deserialization error naming it.
#[test]
fn a_row_authoring_a_cloak_toggle_is_refused() {
    let units = sim_fixtures::UNITS_RON;
    assert!(
        units.contains("effect: SwitchMode("),
        "the shipped catalog has a switch"
    );
    let edited = units.replacen("effect: SwitchMode(", "effect: CloakToggle(", 1);
    let result = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &edited);
    assert!(
        matches!(&result, Err(SimCoreError::RonDeserializationError(message)) if message.contains("CloakToggle")),
        "{result:?}"
    );
}

/// The Viking analogue and its landing mode.
const VIKING: &str = "vector_interceptor";
const ASSAULT: &str = "assault_mode";

/// What one landing of the Viking analogue showed: the length of the channel drawn, the ticks
/// on which it glided (0 is the command's, whose upkeep runs the channel's tick 1), and the
/// length of its take-off channel.
struct Landing {
    channel: u16,
    glided: Vec<u32>,
    take_off: u32,
}

/// Lands blue's Viking analogue, with a held ground unit under it so its site lies beside it,
/// with or without Smart Servos, its random extras zeroed so lengths read exactly; then lifts it
/// off again. Returns what the landing showed.
fn land(seed: u64, servos: bool) -> Landing {
    let mut world = world(seed);
    if servos {
        world
            .research_upgrade(BLUE, "smart_servos")
            .expect("the research completes");
    }
    let viking = kind(&world, VIKING);
    let arch = world.catalog.get_mut(viking).expect("registered");
    let mode = arch
        .modes
        .iter_mut()
        .find(|mode| mode.mode_name == ASSAULT)
        .expect("the landing mode");
    mode.cast_random_delay_max_ticks = SimScalar::ZERO;
    mode.leave_random_delay_max_ticks = SimScalar::ZERO;
    let unit = world
        .spawn_unit(viking, BLUE, at(20.5, 20.5))
        .expect("spawned");
    let walker = kind(&world, "pulse_bot");
    let blocker = world
        .spawn_unit(walker, BLUE, at(20.5, 20.5))
        .expect("spawned");
    hold(&mut world, blocker);
    let index = switch_index(&world, unit, ASSAULT);
    let order = UnitOrder::SwitchMode {
        ability_index: index,
        direction: ModeDirection::Enter,
        target: None,
    };
    let start = world.entities[&unit].position;
    step_with(&mut world, vec![command(BLUE, unit, order, false)]);
    // The command tick's upkeep has already counted the channel's first tick (channel tick 1).
    let channel = world.entities[&unit].channeling_remaining_ticks + 1;
    let mut glided = Vec::new();
    if world.entities[&unit].position != start {
        glided.push(0);
    }
    for tick in 1..=60 {
        let before = world.entities[&unit].position;
        step(&mut world);
        if world.entities[&unit].position != before {
            glided.push(tick);
        }
        if world.entities[&unit].active_mode.is_some() {
            break;
        }
    }
    assert_eq!(
        world.entities[&unit].active_mode.as_deref(),
        Some(ASSAULT),
        "landed"
    );
    let order = UnitOrder::SwitchMode {
        ability_index: index,
        direction: ModeDirection::Leave,
        target: None,
    };
    step_with(&mut world, vec![command(BLUE, unit, order, false)]);
    let take_off = (1..=60)
        .find(|_| {
            step(&mut world);
            world.entities[&unit].active_mode.is_none()
        })
        .expect("it lifts off")
        // The command tick ran the channel's first tick.
        + 1;
    Landing {
        channel,
        glided,
        take_off,
    }
}

/// P-2 (WP2, B-68): with Smart Servos the Viking analogue's landing channel lasts 18 ticks and
/// glides on every one of them (0 to 17.857, whole channel ticks 0 to 18: it moves from the
/// channel's tick 1, and its tick 18 puts it on its site), and its take-off lasts 18; without
/// the research, 42, gliding from channel tick 10 to 31 (9.518 to 30.946), and 42.
#[test]
fn smart_servos_viking() {
    for seed in [3, 11] {
        let researched = land(seed, true);
        assert_eq!(researched.channel, 18, "seed {seed}");
        assert_eq!(
            researched.glided,
            (0..18).collect::<Vec<_>>(),
            "seed {seed}"
        );
        assert_eq!(researched.take_off, 18, "seed {seed}");
        let plain = land(seed, false);
        assert_eq!(plain.channel, 42, "seed {seed}");
        assert_eq!(plain.glided, (9..31).collect::<Vec<_>>(), "seed {seed}");
        assert_eq!(plain.take_off, 42, "seed {seed}");
    }
}

/// The shipped `upgrades.ron` with its first `from` replaced by `to`.
fn upgrades_with(from: &str, to: &str) -> String {
    let upgrades = sim_fixtures::UPGRADES_RON;
    assert!(upgrades.contains(from), "the shipped text has {from}");
    upgrades.replacen(from, to, 1)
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

/// P-3 (WP2): the loader refuses a glide re-timing on a mode without a landing, one that could
/// start the glide before tick 0, and one that could end it beyond the re-timed channel; the
/// shipped re-timing loads.
#[test]
fn a_landing_retiming_outside_its_channel_is_refused() -> TestResult {
    load_with_upgrades(sim_fixtures::UPGRADES_RON)?;
    let cases = [
        (
            upgrades_with(
                "mode_name: \"high_impact\",",
                "mode_name: \"high_impact\", glide_from_ticks_delta: -1.0,",
            ),
            "ModifyModeTiming.glide_from_ticks_delta",
        ),
        (
            upgrades_with(
                "glide_from_ticks_delta: -9.5179996490478515625",
                "glide_from_ticks_delta: -9.6",
            ),
            "ModifyModeTiming.glide_from_ticks_delta",
        ),
        (
            upgrades_with(
                "glide_until_ticks_delta: -13.0889991455078125",
                "glide_until_ticks_delta: -12.0",
            ),
            "ModifyModeTiming.glide_until_ticks_delta",
        ),
        (
            upgrades_with(
                "glide_until_ticks_delta: -13.0889991455078125",
                "glide_until_ticks_delta: -31.0",
            ),
            "ModifyModeTiming.glide_until_ticks_delta",
        ),
    ];
    for (index, (upgrades, field)) in cases.iter().enumerate() {
        let result = load_with_upgrades(upgrades);
        assert_eq!(
            refused_field(&result),
            Some(*field),
            "case {index}: {result:?}"
        );
    }
    Ok(())
}

/// The nominal length published for `slug`'s first switch into `mode`, entered by blue, with
/// `research` completed first when given.
fn published_nominal(slug: &str, mode: &str, research: Option<&str>) -> Option<u16> {
    let mut world = world(5);
    if let Some(upgrade) = research {
        world
            .research_upgrade(BLUE, upgrade)
            .expect("the research completes");
    }
    let unit = world
        .spawn_unit(kind(&world, slug), BLUE, at(20.5, 20.5))
        .expect("spawned");
    let order = UnitOrder::SwitchMode {
        ability_index: switch_index(&world, unit, mode),
        direction: ModeDirection::Enter,
        target: None,
    };
    let snapshot = step_with(&mut world, vec![command(BLUE, unit, order, false)]);
    nominal_ticks(&snapshot, unit)
}

/// P-4 (WP2, B-320): the published nominal length of a switch is its researched fixed length:
/// the Lurker analogue's burrow with Adaptive Talons 21, not 33; the Viking analogue's landing
/// with Smart Servos 18, not 42.
#[test]
fn the_nominal_length_is_the_researched_one() {
    let lurker = ("burrow_scorpion", "burrowed");
    assert_eq!(published_nominal(lurker.0, lurker.1, None), Some(33));
    assert_eq!(
        published_nominal(lurker.0, lurker.1, Some("adaptive_talons")),
        Some(21)
    );
    assert_eq!(published_nominal(VIKING, ASSAULT, None), Some(42));
    assert_eq!(
        published_nominal(VIKING, ASSAULT, Some("smart_servos")),
        Some(18)
    );
}
